//! Notification-area icon: theme- and state-aware glyph, a now-playing
//! tooltip, and a menu with playback, shuffle, and sleep-timer controls.
//!
//! Everything here is event-driven: the state bridge calls [`update`] when
//! the engine publishes a new snapshot, and only differences are pushed to
//! the shell. Nothing polls or animates while OxyTune runs windowless.

use std::sync::Mutex;

use oxytune_core::engine::{EngineHandle, PlayerState, SleepTimerStatus};
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Wry,
};

pub const TRAY_SIZES: [u32; 8] = [16, 20, 24, 28, 32, 36, 40, 48];
const TRAY_ID: &str = "main";
/// Windows truncates notification-area tooltips at 127 UTF-16 units.
const TOOLTIP_LIMIT: usize = 120;
const TOOLTIP_UTF16_LIMIT: usize = 127;
const MENU_LABEL_LIMIT: usize = 52;

/// What the tray currently shows; updates are applied only when it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct TrayView {
    now_playing: String,
    has_track: bool,
    playing: bool,
    paused_icon: bool,
    shuffle: bool,
    sleep_active: bool,
    tooltip: String,
}

struct TrayHandles {
    now_playing: MenuItem<Wry>,
    play_pause: MenuItem<Wry>,
    next: MenuItem<Wry>,
    previous: MenuItem<Wry>,
    shuffle: CheckMenuItem<Wry>,
    sleep: Submenu<Wry>,
    sleep_off: MenuItem<Wry>,
    view: Mutex<TrayView>,
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let now_playing = MenuItem::with_id(app, "now_playing", "OxyTune", false, None::<&str>)?;
    let play_pause = MenuItem::with_id(app, "play_pause", "Play", true, None::<&str>)?;
    let next = MenuItem::with_id(app, "next", "Next Track", true, None::<&str>)?;
    let previous = MenuItem::with_id(app, "previous", "Previous Track", true, None::<&str>)?;
    let shuffle = CheckMenuItem::with_id(app, "shuffle", "Shuffle", true, true, None::<&str>)?;
    let sleep_off = MenuItem::with_id(app, "sleep_off", "Turn Off", false, None::<&str>)?;
    let sleep = Submenu::with_id_and_items(
        app,
        "sleep",
        "Sleep Timer",
        true,
        &[
            &MenuItem::with_id(app, "sleep_15", "15 Minutes", true, None::<&str>)?,
            &MenuItem::with_id(app, "sleep_30", "30 Minutes", true, None::<&str>)?,
            &MenuItem::with_id(app, "sleep_45", "45 Minutes", true, None::<&str>)?,
            &MenuItem::with_id(app, "sleep_60", "1 Hour", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "sleep_track", "After This Track", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &sleep_off,
        ],
    )?;
    let open = MenuItem::with_id(app, "open", "Open OxyTune", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit OxyTune", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &now_playing,
            &PredefinedMenuItem::separator(app)?,
            &play_pause,
            &next,
            &previous,
            &PredefinedMenuItem::separator(app)?,
            &shuffle,
            &sleep,
            &PredefinedMenuItem::separator(app)?,
            &open,
            &quit,
        ],
    )?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tray_icon(app, false))
        .tooltip("OxyTune")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::show_window(tray.app_handle());
            }
        })
        .build(app)?;

    app.manage(TrayHandles {
        now_playing,
        play_pause,
        next,
        previous,
        shuffle,
        sleep,
        sleep_off,
        view: Mutex::new(TrayView::default()),
    });
    Ok(())
}

fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        "open" => crate::show_window(app),
        "quit" => {
            let app = app.clone();
            let engine = app.state::<EngineHandle>().inner().clone();
            tauri::async_runtime::spawn(async move {
                let _ = engine.shutdown().await;
                app.exit(0);
            });
        }
        "shuffle" => crate::toggle_shuffle(app),
        action => {
            let engine = app.state::<EngineHandle>().inner().clone();
            let action = action.to_owned();
            tauri::async_runtime::spawn(async move {
                let result = match action.as_str() {
                    "play_pause" => engine.play_pause().await,
                    "next" => engine.next().await,
                    "previous" => engine.previous().await,
                    "sleep_15" => engine.set_sleep_timer_duration(15).await,
                    "sleep_30" => engine.set_sleep_timer_duration(30).await,
                    "sleep_45" => engine.set_sleep_timer_duration(45).await,
                    "sleep_60" => engine.set_sleep_timer_duration(60).await,
                    "sleep_track" => engine.set_sleep_timer_tracks(1).await,
                    "sleep_off" => engine.clear_sleep_timer().await,
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    tracing::warn!(%error, action = %action, "Tray menu action failed");
                }
            });
        }
    }
}

/// Applies a new engine snapshot to the tray. Cheap when nothing visible
/// changed (a few string comparisons), so it can run on every snapshot.
pub fn update(app: &AppHandle, state: &PlayerState) {
    let Some(handles) = app.try_state::<TrayHandles>() else {
        return;
    };
    let next = view_for(state);
    let previous = {
        let mut view = handles
            .view
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *view == next {
            return;
        }
        std::mem::replace(&mut *view, next.clone())
    };

    if previous.now_playing != next.now_playing {
        let _ = handles.now_playing.set_text(menu_text(&next.now_playing));
    }
    if previous.playing != next.playing || previous == TrayView::default() {
        let _ = handles
            .play_pause
            .set_text(if next.playing { "Pause" } else { "Play" });
    }
    if previous.has_track != next.has_track || previous == TrayView::default() {
        let _ = handles.play_pause.set_enabled(next.has_track);
        let _ = handles.next.set_enabled(next.has_track);
        let _ = handles.previous.set_enabled(next.has_track);
    }
    if previous.shuffle != next.shuffle || previous == TrayView::default() {
        let _ = handles.shuffle.set_checked(next.shuffle);
    }
    if previous.sleep_active != next.sleep_active || previous == TrayView::default() {
        let _ = handles.sleep.set_text(if next.sleep_active {
            "Sleep Timer (On)"
        } else {
            "Sleep Timer"
        });
        let _ = handles.sleep_off.set_enabled(next.sleep_active);
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if previous.tooltip != next.tooltip {
            let _ = tray.set_tooltip(Some(next.tooltip.as_str()));
        }
        if previous.paused_icon != next.paused_icon {
            if let Err(error) = tray.set_icon(Some(tray_icon(app, next.paused_icon))) {
                tracing::debug!(%error, "Could not update the tray icon state");
            }
        }
    }
}

fn view_for(state: &PlayerState) -> TrayView {
    let playing = matches!(state.status.as_str(), "playing" | "buffering");
    let (now_playing, tooltip) = match &state.track {
        Some(track) => {
            let artists = track.artists.join(", ");
            let line = if artists.is_empty() {
                track.title.clone()
            } else {
                format!("{} \u{2014} {artists}", track.title)
            };
            let status = match state.status.as_str() {
                "playing" | "buffering" => "",
                "error" => "\nPlayback unavailable",
                _ => "\nPaused",
            };
            let tooltip = truncate_tooltip(&format!("OxyTune\n{line}{status}"));
            (line, tooltip)
        }
        None => {
            let line = match state.status.as_str() {
                "setup" => "Choose a playlist to begin".to_owned(),
                "choosing" => "Choose Spotify or local files".to_owned(),
                "error" => "Playback unavailable".to_owned(),
                _ => "Starting\u{2026}".to_owned(),
            };
            ("OxyTune".to_owned(), format!("OxyTune\n{line}"))
        }
    };
    TrayView {
        now_playing,
        has_track: state.track.is_some(),
        playing,
        paused_icon: state.track.is_some() && state.status == "paused",
        shuffle: state.shuffle_enabled,
        sleep_active: matches!(
            state.sleep_timer,
            Some(SleepTimerStatus::Duration { .. } | SleepTimerStatus::Tracks { .. })
        ),
        tooltip,
    }
}

/// Shortens text to `limit` characters with an ellipsis.
fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut shortened: String = text.chars().take(limit.saturating_sub(1)).collect();
    shortened.push('\u{2026}');
    shortened
}

fn truncate_tooltip(text: &str) -> String {
    let shortened = truncate(text, TOOLTIP_LIMIT);
    if shortened.encode_utf16().count() <= TOOLTIP_UTF16_LIMIT {
        return shortened;
    }
    let mut utf16_units = 0_usize;
    let mut kept = String::new();
    for character in shortened.chars() {
        let width = character.len_utf16();
        if utf16_units + width + 1 > TOOLTIP_UTF16_LIMIT {
            break;
        }
        kept.push(character);
        utf16_units += width;
    }
    kept.push('\u{2026}');
    kept
}

/// Menu labels treat `&` as a mnemonic marker on Windows; keep it literal.
fn menu_text(text: &str) -> String {
    truncate(text, MENU_LABEL_LIMIT).replace('&', "&&")
}

/// Re-renders the icon after a taskbar theme or display-scale change.
pub fn refresh_theme(app: &AppHandle) {
    let paused = app
        .try_state::<TrayHandles>()
        .map(|handles| {
            handles
                .view
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .paused_icon
        })
        .unwrap_or(false);
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    if let Err(error) = tray.set_icon(Some(tray_icon(app, paused))) {
        tracing::debug!(%error, "Could not refresh the tray icon");
    }
}

pub fn schedule_theme_refresh(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        refresh_theme(&app);
    });
}

fn tray_icon(app: &AppHandle, paused: bool) -> Image<'static> {
    let scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1.0);
    let size = target_size(scale);
    let on_light_taskbar = taskbar_uses_light_theme();
    Image::new(tray_rgba(on_light_taskbar, paused, size), size, size)
}

pub fn target_size(scale: f64) -> u32 {
    let desired = (16.0 * scale).round() as i32;
    TRAY_SIZES
        .iter()
        .copied()
        .min_by_key(|size| ((*size as i32) - desired).abs())
        .unwrap_or(32)
}

macro_rules! tray_bitmap {
    ($name:literal, $size:literal) => {
        &include_bytes!(concat!("../icons/tray/raw/", $name, "-", $size, ".rgba"))[..]
    };
}

pub fn tray_rgba(on_light_taskbar: bool, paused: bool, size: u32) -> &'static [u8] {
    match (on_light_taskbar, paused, size) {
        (false, false, 16) => tray_bitmap!("tray-on-dark", "16"),
        (false, false, 20) => tray_bitmap!("tray-on-dark", "20"),
        (false, false, 24) => tray_bitmap!("tray-on-dark", "24"),
        (false, false, 28) => tray_bitmap!("tray-on-dark", "28"),
        (false, false, 32) => tray_bitmap!("tray-on-dark", "32"),
        (false, false, 36) => tray_bitmap!("tray-on-dark", "36"),
        (false, false, 40) => tray_bitmap!("tray-on-dark", "40"),
        (false, false, 48) => tray_bitmap!("tray-on-dark", "48"),
        (true, false, 16) => tray_bitmap!("tray-on-light", "16"),
        (true, false, 20) => tray_bitmap!("tray-on-light", "20"),
        (true, false, 24) => tray_bitmap!("tray-on-light", "24"),
        (true, false, 28) => tray_bitmap!("tray-on-light", "28"),
        (true, false, 32) => tray_bitmap!("tray-on-light", "32"),
        (true, false, 36) => tray_bitmap!("tray-on-light", "36"),
        (true, false, 40) => tray_bitmap!("tray-on-light", "40"),
        (true, false, 48) => tray_bitmap!("tray-on-light", "48"),
        (false, true, 16) => tray_bitmap!("tray-on-dark-paused", "16"),
        (false, true, 20) => tray_bitmap!("tray-on-dark-paused", "20"),
        (false, true, 24) => tray_bitmap!("tray-on-dark-paused", "24"),
        (false, true, 28) => tray_bitmap!("tray-on-dark-paused", "28"),
        (false, true, 32) => tray_bitmap!("tray-on-dark-paused", "32"),
        (false, true, 36) => tray_bitmap!("tray-on-dark-paused", "36"),
        (false, true, 40) => tray_bitmap!("tray-on-dark-paused", "40"),
        (false, true, 48) => tray_bitmap!("tray-on-dark-paused", "48"),
        (true, true, 16) => tray_bitmap!("tray-on-light-paused", "16"),
        (true, true, 20) => tray_bitmap!("tray-on-light-paused", "20"),
        (true, true, 24) => tray_bitmap!("tray-on-light-paused", "24"),
        (true, true, 28) => tray_bitmap!("tray-on-light-paused", "28"),
        (true, true, 32) => tray_bitmap!("tray-on-light-paused", "32"),
        (true, true, 36) => tray_bitmap!("tray-on-light-paused", "36"),
        (true, true, 40) => tray_bitmap!("tray-on-light-paused", "40"),
        (true, true, 48) => tray_bitmap!("tray-on-light-paused", "48"),
        _ => tray_bitmap!("tray-on-dark", "32"),
    }
}

#[cfg(windows)]
fn taskbar_uses_light_theme() -> bool {
    use windows::{
        core::w,
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
    };

    let mut light_theme: u32 = 0;
    let mut data_size = std::mem::size_of::<u32>() as u32;
    // SAFETY: reads a DWORD from HKCU; `light_theme` and `data_size` are
    // valid stack buffers for the duration of the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light_theme as *mut u32 as *mut _),
            Some(&mut data_size),
        )
    };
    status.is_ok() && light_theme != 0
}

#[cfg(not(windows))]
fn taskbar_uses_light_theme() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxytune_core::engine::NowPlaying;

    fn state(status: &str, title: &str) -> PlayerState {
        let mut state: PlayerState = serde_json::from_value(serde_json::json!({
            "status": status,
            "error": null,
            "track": null,
            "positionMs": 0,
            "positionTimestampMs": 0,
            "speed": 0.0,
            "volume": 40,
            "isActive": true,
            "hasPrevious": false,
            "queueLen": 1,
            "cycle": 1,
            "cyclePosition": 1,
            "cycleLength": 1,
            "syncEnabled": true,
            "shuffleEnabled": true,
            "sleepTimer": null,
            "fromSpotify": false,
            "spotifyQueue": []
        }))
        .expect("synthetic player state");
        state.track = Some(NowPlaying {
            id: "t".to_owned(),
            uri: "spotify:track:t".to_owned(),
            title: title.to_owned(),
            artists: vec!["Synthetic Artist".to_owned()],
            album: "Synthetic Album".to_owned(),
            cover_url: None,
            duration_ms: 1000,
        });
        state
    }

    #[test]
    fn tray_icon_size_follows_display_scale() {
        assert_eq!(target_size(1.0), 16);
        assert_eq!(target_size(1.25), 20);
        assert_eq!(target_size(1.5), 24);
        assert_eq!(target_size(2.0), 32);
        assert_eq!(target_size(3.0), 48);
    }

    #[test]
    fn embedded_tray_icons_are_complete_rgba_bitmaps() {
        for on_light_taskbar in [false, true] {
            for paused in [false, true] {
                for size in TRAY_SIZES {
                    assert_eq!(
                        tray_rgba(on_light_taskbar, paused, size).len(),
                        (size * size * 4) as usize,
                        "tray bitmap {size}px (light taskbar: {on_light_taskbar}, paused: {paused})"
                    );
                }
            }
        }
    }

    #[test]
    fn paused_and_playing_icons_differ() {
        assert_ne!(tray_rgba(false, false, 32), tray_rgba(false, true, 32));
    }

    #[test]
    fn view_reflects_playback_state() {
        let playing = view_for(&state("playing", "Synthetic Song"));
        assert!(playing.playing);
        assert!(!playing.paused_icon);
        assert_eq!(
            playing.now_playing,
            "Synthetic Song \u{2014} Synthetic Artist"
        );
        assert_eq!(
            playing.tooltip,
            "OxyTune\nSynthetic Song \u{2014} Synthetic Artist"
        );

        let paused = view_for(&state("paused", "Synthetic Song"));
        assert!(!paused.playing);
        assert!(paused.paused_icon);
        assert!(paused.tooltip.ends_with("\nPaused"));
    }

    #[test]
    fn long_labels_are_truncated_and_ampersands_escaped() {
        let view = view_for(&state("playing", &"Very long title & more ".repeat(10)));
        assert!(view.tooltip.chars().count() <= TOOLTIP_LIMIT);
        assert!(view.tooltip.encode_utf16().count() <= TOOLTIP_UTF16_LIMIT);
        let label = menu_text(&view.now_playing);
        assert!(label.contains("&&"));
        assert!(label.ends_with('\u{2026}'));
    }

    #[test]
    fn setup_error_and_buffering_views_match_tray_rules() {
        let mut setup = state("setup", "Synthetic Song");
        setup.track = None;
        let setup_view = view_for(&setup);
        assert_eq!(setup_view.tooltip, "OxyTune\nChoose a playlist to begin");
        assert!(!setup_view.has_track);

        let error = view_for(&state("error", "Synthetic Song"));
        assert!(error.tooltip.ends_with("\nPlayback unavailable"));

        let buffering = view_for(&state("buffering", "Synthetic Song"));
        assert!(buffering.playing);
        assert!(!buffering.paused_icon);
    }
}
