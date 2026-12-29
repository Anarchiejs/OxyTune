//! OS media-key / system-media-controls integration via `souvlaki`.
//!
//! On Windows the System Media Transport Controls require an HWND. OxyTune has
//! no visible window at startup, so this module creates one tiny hidden
//! top-level window for the lifetime of the process. The controls keep working
//! when the webview window is destroyed.

use std::{
    ffi::c_void,
    sync::{Mutex, OnceLock},
    time::Duration,
};

use oxytune_core::engine::{EngineHandle, NowPlaying, PlayerState};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use tauri::{AppHandle, Manager};

struct MediaState {
    controls: Mutex<Option<MediaControls>>,
    last_track_uri: Mutex<Option<String>>,
}

static MEDIA_APP: OnceLock<AppHandle> = OnceLock::new();

/// Installs OS media controls. Failure is logged, never fatal to playback.
pub fn init(app: &AppHandle) {
    let _ = MEDIA_APP.set(app.clone());
    let mut controls = None;
    match create_controls(app) {
        Ok(created) => controls = Some(created),
        Err(error) => tracing::warn!(%error, "OS media controls are unavailable"),
    }
    app.manage(MediaState {
        controls: Mutex::new(controls),
        last_track_uri: Mutex::new(None),
    });
}

/// Pushes the current track, play state, and timeline to the OS media overlay.
pub fn update(app: &AppHandle, state: &PlayerState) {
    let Some(media_state) = app.try_state::<MediaState>() else {
        return;
    };
    let Some(track) = &state.track else {
        return;
    };
    // Metadata of a track started from another Spotify app can arrive after
    // its URI, so the title and duration are part of the change check.
    let track_key = format!("{}|{}|{}", track.uri, track.title, track.duration_ms);
    let track_changed = {
        let mut previous = media_state
            .last_track_uri
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if previous.as_deref() == Some(track_key.as_str()) {
            false
        } else {
            *previous = Some(track_key);
            true
        }
    };
    let mut guard = media_state
        .controls
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(controls) = guard.as_mut() else {
        return;
    };

    if track_changed {
        let artists = track.artists.join(", ");
        let metadata = MediaMetadata {
            title: Some(track.title.as_str()),
            artist: (!artists.is_empty()).then_some(artists.as_str()),
            album: (!track.album.is_empty()).then_some(track.album.as_str()),
            cover_url: track
                .cover_url
                .as_deref()
                .filter(|url| crate::covers::allowed_cover_url_str(url)),
            duration: Some(Duration::from_millis(track.duration_ms)),
        };
        if let Err(error) = controls.set_metadata(metadata) {
            tracing::debug!(%error, "Could not update OS media metadata");
        }
        if track
            .cover_url
            .as_deref()
            .is_some_and(crate::covers::is_local_cover)
        {
            add_local_cover(app, track.clone());
        }
    }

    let progress = MediaPosition(Duration::from_millis(state.position_ms));
    let playback = match state.status.as_str() {
        "playing" | "buffering" => MediaPlayback::Playing {
            progress: Some(progress),
        },
        "paused" | "idle" => MediaPlayback::Paused {
            progress: Some(progress),
        },
        _ => MediaPlayback::Stopped,
    };
    if let Err(error) = controls.set_playback(playback) {
        tracing::debug!(%error, "Could not update OS media playback state");
    }
}

/// Extracting the art of a local file can wait for a slow disk, so the media
/// overlay gets it a moment after the text.
fn add_local_cover(app: &AppHandle, track: NowPlaying) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(url) = crate::local_cover_file(&app, track.cover_url.as_deref().unwrap_or(""))
            .ok()
            .and_then(|path| file_url(&path))
        else {
            return;
        };
        let still_current = app
            .state::<EngineHandle>()
            .snapshot()
            .track
            .is_some_and(|current| current.uri == track.uri);
        let media_state = app.state::<MediaState>();
        let mut guard = media_state
            .controls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(controls) = guard.as_mut().filter(|_| still_current) else {
            return;
        };
        let artists = track.artists.join(", ");
        let metadata = MediaMetadata {
            title: Some(track.title.as_str()),
            artist: (!artists.is_empty()).then_some(artists.as_str()),
            album: (!track.album.is_empty()).then_some(track.album.as_str()),
            cover_url: Some(&url),
            duration: Some(Duration::from_millis(track.duration_ms)),
        };
        if let Err(error) = controls.set_metadata(metadata) {
            tracing::debug!(%error, "Could not add the cover to the OS media overlay");
        }
    });
}

/// The form souvlaki expects: a plain Windows path after `file://`, a real
/// URL elsewhere.
fn file_url(path: &std::path::Path) -> Option<String> {
    if cfg!(windows) {
        Some(format!("file://{}", path.display()))
    } else {
        reqwest::Url::from_file_path(path).ok().map(String::from)
    }
}

fn create_controls(app: &AppHandle) -> Result<MediaControls, String> {
    let hwnd = platform_hwnd()?;
    let config = PlatformConfig {
        display_name: "OxyTune",
        dbus_name: "org.oxytune.OxyTune",
        hwnd,
    };
    let mut controls = MediaControls::new(config)
        .map_err(|error| format!("could not create OS media controls: {error:?}"))?;
    let event_app = app.clone();
    controls
        .attach(move |event| handle_event(&event_app, event))
        .map_err(|error| format!("could not attach OS media controls: {error:?}"))?;
    Ok(controls)
}

#[cfg(windows)]
fn platform_hwnd() -> Result<Option<*mut c_void>, String> {
    create_hidden_hwnd().map(Some)
}

#[cfg(not(windows))]
fn platform_hwnd() -> Result<Option<*mut c_void>, String> {
    Ok(None)
}

#[cfg(windows)]
fn create_hidden_hwnd() -> Result<*mut c_void, String> {
    use windows::{
        core::w,
        Win32::{
            Foundation::HWND,
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                CreateWindowExW, RegisterClassW, ShowWindow, WINDOW_EX_STYLE, WNDCLASSW,
                WS_OVERLAPPEDWINDOW,
            },
        },
    };

    unsafe {
        // SAFETY: creates the process-lifetime hidden SMTC window on the
        // calling thread; the class and title strings are static UTF-16.
        let module = GetModuleHandleW(None).map_err(|error| error.to_string())?;
        let instance = windows::Win32::Foundation::HINSTANCE(module.0);
        let class_name = w!("OxyTuneMediaControlsWindow");
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(media_window_proc),
            hInstance: instance,
            lpszClassName: class_name,
            ..Default::default()
        };
        // Ignore an already-registered class with this name (the atom is
        // process-local and registering twice only matters on a hot reload).
        let _ = RegisterClassW(&window_class);
        let hwnd: HWND = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("OxyTune media controls"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|error| format!("could not create the hidden media-controls window: {error}"))?;
        // This is a hidden top-level window, never shown; keep it for the
        // process lifetime because it anchors the System Media Transport
        // Controls registration even when the webview window is closed.
        let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
        Ok(hwnd.0)
    }
}

#[cfg(windows)]
unsafe extern "system" fn media_window_proc(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    const WM_SETTINGCHANGE: u32 = 0x001A;
    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_DPICHANGED: u32 = 0x02E0;
    const WM_THEMECHANGED: u32 = 0x031A;
    if matches!(
        message,
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_THEMECHANGED
    ) {
        if let Some(app) = MEDIA_APP.get() {
            crate::tray::refresh_theme(app);
        }
    }
    // SAFETY: default processing for the process-lifetime hidden window.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

fn handle_event(app: &AppHandle, event: MediaControlEvent) {
    match event {
        MediaControlEvent::Raise => crate::show_window(app),
        MediaControlEvent::Quit => {
            let app = app.clone();
            let engine = app.state::<EngineHandle>().inner().clone();
            tauri::async_runtime::spawn(async move {
                let _ = engine.shutdown().await;
                app.exit(0);
            });
        }
        event => {
            let engine = app.state::<EngineHandle>().inner().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = dispatch(engine, event).await {
                    tracing::warn!(%error, "Media-key action failed");
                }
            });
        }
    }
}

async fn dispatch(engine: EngineHandle, event: MediaControlEvent) -> Result<(), String> {
    match event {
        MediaControlEvent::Play => {
            if engine.snapshot().status != "playing" {
                engine.play_pause().await?;
            }
        }
        MediaControlEvent::Pause => {
            if matches!(engine.snapshot().status.as_str(), "playing" | "buffering") {
                engine.play_pause().await?;
            }
        }
        MediaControlEvent::Toggle => engine.play_pause().await?,
        MediaControlEvent::Next => engine.next().await?,
        MediaControlEvent::Previous => engine.previous().await?,
        MediaControlEvent::Stop => {
            if matches!(engine.snapshot().status.as_str(), "playing" | "buffering") {
                engine.play_pause().await?;
            }
        }
        MediaControlEvent::Seek(direction) => {
            seek_relative(&engine, direction, Duration::from_secs(15)).await?;
        }
        MediaControlEvent::SeekBy(direction, duration) => {
            seek_relative(&engine, direction, duration).await?;
        }
        MediaControlEvent::SetPosition(position) => {
            let target = u64::try_from(position.0.as_millis()).unwrap_or(u64::MAX);
            engine.seek(target).await?;
        }
        MediaControlEvent::SetVolume(volume) => {
            let volume = (volume * 100.0).round().clamp(0.0, 100.0) as u8;
            engine.set_volume(volume).await?;
        }
        _ => {}
    }
    Ok(())
}

async fn seek_relative(
    engine: &EngineHandle,
    direction: SeekDirection,
    amount: Duration,
) -> Result<(), String> {
    let state = engine.snapshot();
    let current = projected_position_ms(&state) as i128;
    let delta = amount.as_millis() as i128;
    let target = match direction {
        SeekDirection::Forward => current + delta,
        SeekDirection::Backward => current - delta,
    };
    let duration = state.track.map(|track| track.duration_ms).unwrap_or(0) as i128;
    let target = target.clamp(0, duration.max(0)) as u64;
    engine.seek(target).await
}

fn projected_position_ms(state: &PlayerState) -> u64 {
    let Some(track) = &state.track else {
        return state.position_ms;
    };
    let mut position = state.position_ms as f64;
    if state.speed > 0.0 && state.position_timestamp_ms > 0 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(state.position_timestamp_ms);
        let elapsed = now.saturating_sub(state.position_timestamp_ms) as f64;
        position += elapsed * state.speed;
    }
    if track.duration_ms > 0 {
        position = position.min(track.duration_ms as f64);
    }
    position.max(0.0).round() as u64
}
