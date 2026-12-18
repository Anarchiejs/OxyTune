//! OxyTune desktop entry point: tray-resident background playback and an
//! on-demand, destroyable webview window.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod covers;
mod media;
mod settings;

use std::sync::Arc;

use covers::CoverCache;
use oxytune_core::{
    engine::{EngineHandle, NowPlaying, PlayerState},
    playlist::{list_user_playlists as fetch_user_playlists, UserPlaylist},
};
use settings::{AppSettings, SettingsState};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tracing_subscriber::EnvFilter;

const GLOBAL_SHORTCUTS: [(&str, &str); 4] = [
    ("CmdOrCtrl+Alt+Shift+Space", "play_pause"),
    ("CmdOrCtrl+Alt+Left", "previous"),
    ("CmdOrCtrl+Alt+Right", "next"),
    ("CmdOrCtrl+Alt+Shift+S", "shuffle"),
];

#[tauri::command]
fn get_state(engine: State<'_, EngineHandle>) -> PlayerState {
    engine.snapshot()
}

#[tauri::command]
async fn play_pause(engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.play_pause().await
}

#[tauri::command]
async fn next(engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.next().await
}

#[tauri::command]
async fn previous(engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.previous().await
}

#[tauri::command]
async fn set_volume(volume: u8, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.set_volume(volume).await
}

#[tauri::command]
async fn seek(position_ms: u64, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.seek(position_ms).await
}

#[tauri::command]
async fn retry_playback(engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.retry().await
}

#[tauri::command]
async fn get_cover(url: String, cache: State<'_, Arc<CoverCache>>) -> Result<String, String> {
    cache.data_url(&url).await
}

#[tauri::command]
fn get_settings(settings: State<'_, SettingsState>) -> AppSettings {
    settings.current()
}

#[tauri::command]
async fn list_user_playlists(
    settings: State<'_, SettingsState>,
) -> Result<Vec<UserPlaylist>, String> {
    let current = settings.current();
    let authenticator = settings.authenticator(&current)?;
    fetch_user_playlists(&authenticator)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn set_shuffle(
    enabled: bool,
    engine: State<'_, EngineHandle>,
    settings: State<'_, SettingsState>,
) -> Result<bool, String> {
    engine.set_shuffle(enabled).await?;
    if let Err(error) = settings.set_shuffle(enabled) {
        let _ = engine.set_shuffle(!enabled).await;
        return Err(error);
    }
    Ok(enabled)
}

#[tauri::command]
async fn get_up_next(engine: State<'_, EngineHandle>) -> Result<Vec<NowPlaying>, String> {
    engine.up_next().await
}

#[tauri::command]
async fn get_playlist_tracks(engine: State<'_, EngineHandle>) -> Result<Vec<NowPlaying>, String> {
    engine.playlist_tracks().await
}

#[tauri::command]
async fn move_upcoming(
    from: usize,
    to: usize,
    engine: State<'_, EngineHandle>,
) -> Result<Vec<NowPlaying>, String> {
    engine.move_upcoming(from, to).await
}

#[tauri::command]
async fn play_upcoming(
    index: usize,
    engine: State<'_, EngineHandle>,
) -> Result<Vec<NowPlaying>, String> {
    engine.play_upcoming(index).await
}

#[tauri::command]
async fn make_upcoming_next(
    uri: String,
    engine: State<'_, EngineHandle>,
) -> Result<Vec<NowPlaying>, String> {
    engine.make_upcoming_next(&uri).await
}

#[tauri::command]
async fn play_playlist_track(uri: String, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.play_playlist_track(&uri).await
}

#[tauri::command]
async fn set_sleep_timer_duration(
    minutes: u32,
    engine: State<'_, EngineHandle>,
) -> Result<(), String> {
    engine.set_sleep_timer_duration(minutes).await
}

#[tauri::command]
async fn set_sleep_timer_tracks(
    tracks: u32,
    engine: State<'_, EngineHandle>,
) -> Result<(), String> {
    engine.set_sleep_timer_tracks(tracks).await
}

#[tauri::command]
async fn clear_sleep_timer(engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.clear_sleep_timer().await
}

#[tauri::command]
async fn save_settings(
    settings: AppSettings,
    app: AppHandle,
    state: State<'_, SettingsState>,
    engine: State<'_, EngineHandle>,
) -> Result<AppSettings, String> {
    let previous = state.current();
    let next = settings.normalized();
    next.validate()?;

    let shortcuts_changed = previous.global_shortcuts_enabled != next.global_shortcuts_enabled;
    if shortcuts_changed {
        if let Err(error) = set_global_shortcuts(&app, next.global_shortcuts_enabled) {
            // A failed switch unregisters the partial new set; restore the
            // previous working registration before reporting the error.
            let _ = set_global_shortcuts(&app, previous.global_shortcuts_enabled);
            return Err(error);
        }
    }
    let autostart_changed = previous.launch_at_login != next.launch_at_login;
    if autostart_changed {
        if let Err(error) = apply_autostart(&app, next.launch_at_login) {
            if shortcuts_changed {
                let _ = set_global_shortcuts(&app, previous.global_shortcuts_enabled);
            }
            return Err(error);
        }
    }
    let saved = match state.save(next) {
        Ok(saved) => saved,
        Err(error) => {
            if shortcuts_changed {
                let _ = set_global_shortcuts(&app, previous.global_shortcuts_enabled);
            }
            if autostart_changed {
                let _ = apply_autostart(&app, previous.launch_at_login);
            }
            return Err(error);
        }
    };

    let engine_changed = previous.client_id != saved.client_id
        || previous.redirect_uri != saved.redirect_uri
        || previous.playlist != saved.playlist
        || previous.soloist_bin != saved.soloist_bin
        || previous.poll_interval_secs != saved.poll_interval_secs
        || previous.resume_on_launch != saved.resume_on_launch
        || previous.remember_volume != saved.remember_volume;
    if engine_changed {
        let init = state.engine_init(&saved, false)?;
        if let Err(error) = engine.reconfigure(init).await {
            return Err(format!(
                "Settings were saved, but the playback engine could not reload: {error}"
            ));
        }
    } else if previous.shuffle_enabled != saved.shuffle_enabled {
        // Shuffle is normally saved immediately by the header toggle; if a
        // settings form ever changes it, apply it live without reloading.
        engine.set_shuffle(saved.shuffle_enabled).await?;
    }
    Ok(saved)
}

fn main() {
    let startup = std::time::Instant::now();
    init_logging();

    let cli_show_window = std::env::args().any(|argument| argument == "--show-window");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_single_instance::init(
            |app, _arguments, _cwd| {
                // Launching OxyTune again while the tray-resident process is
                // running focuses/creates the existing app's window.
                show_window(app);
            },
        ))
        .invoke_handler(tauri::generate_handler![
            get_state,
            play_pause,
            next,
            previous,
            set_volume,
            seek,
            retry_playback,
            get_cover,
            get_settings,
            save_settings,
            list_user_playlists,
            set_shuffle,
            get_up_next,
            get_playlist_tracks,
            move_upcoming,
            play_upcoming,
            make_upcoming_next,
            play_playlist_track,
            set_sleep_timer_duration,
            set_sleep_timer_tracks,
            clear_sleep_timer
        ])
        .on_page_load(move |_webview, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                tracing::info!(
                    page_load_ms = startup.elapsed().as_millis() as u64,
                    path = %payload.url().path(),
                    "Desktop page load finished"
                );
            }
        })
        .setup(move |app| {
            let setup_started = std::time::Instant::now();
            let settings_state = SettingsState::load()?;
            let current = settings_state.current();
            let show_on_start = cli_show_window || current.open_window_on_launch;
            let init = settings_state.engine_init(&current, true)?;
            let covers = Arc::new(CoverCache::new(settings_state.config_dir())?);
            app.manage(covers);
            app.manage(settings_state);

            // Tauri's setup hook runs on the main thread, outside a Tokio
            // reactor context. Spawn the core engine from Tauri's async
            // runtime, then install the returned handle as managed state.
            let (engine_sender, engine_receiver) = std::sync::mpsc::channel();
            tauri::async_runtime::spawn(async move {
                let _ = engine_sender.send(EngineHandle::spawn(init));
            });
            let engine = engine_receiver
                .recv()
                .map_err(|_| "Could not start the OxyTune playback engine.".to_owned())?;
            app.manage(engine.clone());
            let engine_handle_ms = setup_started.elapsed().as_millis() as u64;
            let mut shortcuts_ms = 0_u64;
            if current.global_shortcuts_enabled {
                let started = std::time::Instant::now();
                if let Err(error) = set_global_shortcuts(app.handle(), true) {
                    tracing::warn!(%error, "Could not register global shortcuts");
                }
                shortcuts_ms = started.elapsed().as_millis() as u64;
            }
            let media_started = std::time::Instant::now();
            media::init(app.handle());
            let media_ms = media_started.elapsed().as_millis() as u64;
            spawn_state_bridge(app.handle().clone(), engine);
            let tray_started = std::time::Instant::now();
            build_tray(app.handle())?;
            let tray_ms = tray_started.elapsed().as_millis() as u64;

            let mut window_ms = 0_u64;
            if show_on_start {
                let started = std::time::Instant::now();
                show_window(app.handle());
                window_ms = started.elapsed().as_millis() as u64;
            }
            if !show_on_start {
                // Windowless startup is the normal tray mode. Once the
                // engine has settled, release pages used only during boot to
                // reduce the resident host's working set; opening the window
                // in the meantime cancels the trim.
                schedule_working_set_trim(app.handle(), std::time::Duration::from_secs(3));
            }
            tracing::info!(
                setup_ms = setup_started.elapsed().as_millis() as u64,
                engine_handle_ms,
                shortcuts_ms,
                media_ms,
                tray_ms,
                window_ms,
                bootstrap_ms = startup.elapsed().as_millis() as u64,
                "Desktop bootstrap complete"
            );
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build the OxyTune desktop application");

    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { api, code, .. } = &event {
            if code.is_none() {
                // Closing the last window destroys its webview. The tray and
                // background playback engine must stay alive.
                api.prevent_exit();
            }
        }
        if let tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Destroyed,
            ..
        } = &event
        {
            if label == "main" {
                schedule_working_set_trim(app, std::time::Duration::from_millis(800));
            }
        }
        let _ = app;
    });
}

/// Reclaims pages touched by the webview once its window is gone.
///
/// WebView2's child processes exit on close, but the host process keeps their
/// former pages in its working set. Trimming after a short idle delay reduces
/// memory use in the windowless state. If the window is reopened during the
/// delay, nothing is trimmed so the visible UI is not slowed.
fn schedule_working_set_trim(app: &AppHandle, delay: std::time::Duration) {
    #[cfg(windows)]
    {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            if app.get_webview_window("main").is_some() {
                return;
            }
            use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
            // Passing usize::MAX for both sizes asks Windows to trim as much
            // of the working set as possible.
            if let Err(error) =
                unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) }
            {
                tracing::debug!(%error, "Could not trim the idle working set");
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (app, delay);
    }
}

fn init_logging() {
    // The binary target is named OxyTune; keep the legacy lowercase target
    // directive as well so both names retain the same curated log level.
    let filter =
        EnvFilter::new("warn,oxytune_core=info,oxytune_app=info,OxyTune=info,oxytune=info");
    // A GUI-subsystem process has no terminal stdout/stderr. Keep a small
    // per-user log so startup/backend errors remain diagnosable.
    let log_file = settings::config_dir().ok().and_then(|config_dir| {
        let directory = config_dir.join("logs");
        std::fs::create_dir_all(&directory).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join("oxytune.log"))
            .ok()
    });
    if let Some(file) = log_file {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_target(false)
            .compact()
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_target(false)
            .compact()
            .try_init();
    }
}

fn spawn_state_bridge(app: AppHandle, engine: EngineHandle) {
    tauri::async_runtime::spawn(async move {
        let mut state = engine.subscribe();
        let mut previous_track_uri: Option<String> = None;
        let mut pending_notification_uri: Option<String> = None;
        loop {
            if state.changed().await.is_err() {
                break;
            }
            let snapshot = state.borrow_and_update().clone();
            media::update(&app, &snapshot);

            let current_track_uri = snapshot.track.as_ref().map(|track| track.uri.clone());
            if current_track_uri != previous_track_uri {
                if previous_track_uri.is_some() {
                    pending_notification_uri = current_track_uri.clone();
                }
                previous_track_uri = current_track_uri.clone();
            }
            if snapshot.status == "playing" {
                if let Some(pending) = pending_notification_uri.take() {
                    if current_track_uri.as_deref() == Some(pending.as_str()) {
                        let enabled = app.state::<SettingsState>().current().notifications_enabled;
                        if enabled {
                            if let Some(track) = &snapshot.track {
                                let artists = track.artists.join(", ");
                                let body = if track.album.is_empty() {
                                    artists
                                } else if artists.is_empty() {
                                    track.album.clone()
                                } else {
                                    format!("{artists}: {}", track.album)
                                };
                                if let Err(error) = app
                                    .notification()
                                    .builder()
                                    .title(track.title.clone())
                                    .body(body)
                                    .show()
                                {
                                    tracing::warn!(%error, "Could not show the track-change notification");
                                }
                            }
                        }
                    }
                }
            }
            if let Some(window) = app.get_webview_window("main") {
                // Events are only emitted when a live window exists. With the
                // window closed, the watch receiver updates no front end.
                let _ = window.emit("player-state", snapshot);
            }
        }
    });
}

fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|error| {
        if enabled {
            format!("Could not enable launch at login: {error}")
        } else {
            format!("Could not disable launch at login: {error}")
        }
    })
}

fn set_global_shortcuts(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.global_shortcut();
    // Make both initial registration and a settings toggle deterministic.
    let _ = manager.unregister_all();
    if !enabled {
        return Ok(());
    }
    for (accelerator, action) in GLOBAL_SHORTCUTS {
        let result = manager.on_shortcut(accelerator, move |app, _shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            let app_for_task = app.clone();
            let engine = app.state::<EngineHandle>().inner().clone();
            tauri::async_runtime::spawn(async move {
                let result = match action {
                    "play_pause" => engine.play_pause().await,
                    "previous" => engine.previous().await,
                    "next" => engine.next().await,
                    "shuffle" => {
                        let enabled = !engine.snapshot().shuffle_enabled;
                        match engine.set_shuffle(enabled).await {
                            Ok(()) => {
                                if let Err(error) =
                                    app_for_task.state::<SettingsState>().set_shuffle(enabled)
                                {
                                    tracing::warn!(
                                        %error,
                                        "Could not persist the shuffle shortcut setting"
                                    );
                                }
                                Ok(())
                            }
                            Err(error) => Err(error),
                        }
                    }
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    tracing::warn!(%error, action, "Global shortcut action failed");
                }
            });
        });
        if let Err(error) = result {
            let _ = manager.unregister_all();
            return Err(format!(
                "Could not register the global shortcut {accelerator}: {error}"
            ));
        }
    }
    Ok(())
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let result = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("OxyTune")
        .inner_size(420.0, 690.0)
        .min_inner_size(390.0, 620.0)
        .resizable(false)
        .maximizable(false)
        .center()
        .build();
    if let Err(error) = result {
        eprintln!("could not create the OxyTune window: {error}");
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open OxyTune", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "play_pause", "Play / Pause", true, None::<&str>)?;
    let next_item = MenuItem::with_id(app, "next", "Next Track", true, None::<&str>)?;
    let previous_item = MenuItem::with_id(app, "previous", "Previous Track", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit OxyTune", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &toggle,
            &next_item,
            &previous_item,
            &separator,
            &quit,
        ],
    )?;

    TrayIconBuilder::new()
        .icon(tray_icon())
        .tooltip("OxyTune")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_window(app),
            "play_pause" => {
                let engine = app.state::<EngineHandle>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = engine.play_pause().await {
                        tracing::warn!(%error, "tray play/pause failed");
                    }
                });
            }
            "next" => {
                let engine = app.state::<EngineHandle>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = engine.next().await {
                        tracing::warn!(%error, "tray next failed");
                    }
                });
            }
            "previous" => {
                let engine = app.state::<EngineHandle>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = engine.previous().await {
                        tracing::warn!(%error, "tray previous failed");
                    }
                });
            }
            "quit" => {
                let app = app.clone();
                let engine = app.state::<EngineHandle>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = engine.shutdown().await;
                    app.exit(0);
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn tray_icon() -> Image<'static> {
    const SIZE: u32 = 32;
    let mut pixels = vec![0_u8; (SIZE * SIZE * 4) as usize];
    let accent = [73_u8, 211, 170];
    let dark = [15_u8, 33, 29];
    let light = [246_u8, 250, 247];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let dx = px - 16.0;
            let dy = py - 16.0;
            let distance = (dx * dx + dy * dy).sqrt();
            let mut color = [0_u8, 0, 0, 0];
            if distance <= 15.2 {
                color = [dark[0], dark[1], dark[2], 255];
                if (9.8..=12.2).contains(&distance) {
                    color = [accent[0], accent[1], accent[2], 255];
                }
                // A right-pointing play triangle inside the ring.
                let in_triangle = (12.5..=22.5).contains(&px)
                    && (9.5..=22.5).contains(&py)
                    && (px - 12.5) <= 1.3 * (py - 9.5)
                    && (px - 12.5) <= 1.3 * (22.5 - py);
                if in_triangle {
                    color = [light[0], light[1], light[2], 255];
                }
            }
            let index = ((y * SIZE + x) * 4) as usize;
            pixels[index..index + 4].copy_from_slice(&color);
        }
    }
    Image::new_owned(pixels, SIZE, SIZE)
}
