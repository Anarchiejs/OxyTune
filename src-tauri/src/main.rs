//! OxyTune desktop entry point: tray-resident background playback and an
//! on-demand, destroyable webview window.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod covers;
mod media;
mod settings;

use std::sync::{Arc, Mutex, OnceLock};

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

static WINDOW_SHOW_REQUESTED: OnceLock<Mutex<Option<std::time::Instant>>> = OnceLock::new();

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
fn complete_onboarding(settings: State<'_, SettingsState>) -> Result<(), String> {
    settings.set_onboarding_completed()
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
fn minimize_window(window: tauri::WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|error| error.to_string())
}

#[tauri::command]
fn start_window_drag(window: tauri::WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|error| error.to_string())
}

#[tauri::command]
fn close_window(window: tauri::WebviewWindow) -> Result<(), String> {
    window.close().map_err(|error| error.to_string())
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

    // Only the playlist, the Web API connection, and the Soloist binary need
    // a reload. "Resume on launch" is read at startup only, and the sync
    // interval and remembered volume are applied live without interrupting
    // playback.
    let engine_changed = previous.client_id != saved.client_id
        || previous.redirect_uri != saved.redirect_uri
        || previous.playlist != saved.playlist
        || previous.soloist_bin != saved.soloist_bin;
    let preferences_changed = previous.poll_interval_secs != saved.poll_interval_secs
        || previous.remember_volume != saved.remember_volume;
    if engine_changed {
        let init = state.engine_init(&saved, false)?;
        if let Err(error) = engine.reconfigure(init).await {
            return Err(format!(
                "Settings were saved, but the playback engine could not reload: {error}"
            ));
        }
    } else if preferences_changed {
        let init = state.engine_init(&saved, false)?;
        engine
            .update_preferences(init.remember_volume, init.poll_interval)
            .await?;
    }
    if !engine_changed && previous.shuffle_enabled != saved.shuffle_enabled {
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
            complete_onboarding,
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
            clear_sleep_timer,
            minimize_window,
            start_window_drag,
            close_window
        ])
        .on_page_load(move |_webview, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                let window_ready_ms = WINDOW_SHOW_REQUESTED
                    .get()
                    .and_then(|requested| requested.lock().ok())
                    .and_then(|requested| *requested)
                    .map(|requested| requested.elapsed().as_millis() as u64)
                    .unwrap_or(0);
                tracing::info!(
                    page_load_ms = startup.elapsed().as_millis() as u64,
                    window_ready_ms,
                    path = %payload.url().path(),
                    "Desktop page load finished"
                );
            }
        })
        .setup(move |app| {
            let setup_started = std::time::Instant::now();
            let settings_state = SettingsState::load()?;
            let current = settings_state.current();
            let show_on_start = cli_show_window
                || current.open_window_on_launch
                || current.playlist.trim().is_empty();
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
        if let tauri::RunEvent::WindowEvent { label, event, .. } = &event {
            if label == "main" {
                if matches!(event, tauri::WindowEvent::Destroyed) {
                    schedule_working_set_trim(app, std::time::Duration::from_millis(800));
                } else if matches!(event, tauri::WindowEvent::ThemeChanged(_)) {
                    refresh_tray_theme(app);
                }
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
    *WINDOW_SHOW_REQUESTED
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::time::Instant::now());
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        schedule_tray_refresh(app);
        return;
    }
    let (width, height) = preferred_window_size(app);
    let result = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("OxyTune")
        .inner_size(width, height)
        .min_inner_size(360.0, 480.0)
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .shadow(true)
        .background_color(tauri::window::Color(7, 16, 15, 255))
        .center()
        .build();
    match result {
        Ok(window) => {
            apply_rounded_corners(&window);
            // Refresh the notification-area icon after the window build is queued,
            // so a theme change while windowless never slows down reopening.
            schedule_tray_refresh(app);
        }
        Err(error) => eprintln!("could not create the OxyTune window: {error}"),
    }
}

#[cfg(windows)]
fn apply_rounded_corners(window: &tauri::WebviewWindow) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };

    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let preference = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const _ as *const _,
            std::mem::size_of_val(&preference) as u32,
        );
    }
}

#[cfg(not(windows))]
fn apply_rounded_corners(_window: &tauri::WebviewWindow) {}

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

    TrayIconBuilder::with_id("main")
        .icon(tray_icon(app))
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

const DEFAULT_WINDOW_WIDTH: f64 = 448.0;
const DEFAULT_WINDOW_HEIGHT: f64 = 736.0;
const TRAY_SIZES: [u32; 8] = [16, 20, 24, 28, 32, 36, 40, 48];

/// Keeps the compact player inside the primary monitor's work area, including
/// at larger Windows display scales, without delaying window creation.
fn preferred_window_size(app: &AppHandle) -> (f64, f64) {
    let Ok(Some(monitor)) = app.primary_monitor() else {
        return (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT);
    };
    let scale = monitor.scale_factor().max(0.5);
    let work_area = monitor.work_area();
    let available_width = f64::from(work_area.size.width) / scale;
    let available_height = f64::from(work_area.size.height) / scale;
    let width = DEFAULT_WINDOW_WIDTH.min((available_width - 24.0).max(380.0));
    let height = DEFAULT_WINDOW_HEIGHT.min((available_height - 24.0).max(480.0));
    (width, height)
}

fn tray_target_size(scale: f64) -> u32 {
    let desired = (16.0 * scale).round() as i32;
    TRAY_SIZES
        .iter()
        .copied()
        .min_by_key(|size| ((*size as i32) - desired).abs())
        .unwrap_or(32)
}

fn tray_rgba(on_light_taskbar: bool, size: u32) -> &'static [u8] {
    match (on_light_taskbar, size) {
        (false, 16) => &include_bytes!("../icons/tray/raw/tray-on-dark-16.rgba")[..],
        (false, 20) => &include_bytes!("../icons/tray/raw/tray-on-dark-20.rgba")[..],
        (false, 24) => &include_bytes!("../icons/tray/raw/tray-on-dark-24.rgba")[..],
        (false, 28) => &include_bytes!("../icons/tray/raw/tray-on-dark-28.rgba")[..],
        (false, 32) => &include_bytes!("../icons/tray/raw/tray-on-dark-32.rgba")[..],
        (false, 36) => &include_bytes!("../icons/tray/raw/tray-on-dark-36.rgba")[..],
        (false, 40) => &include_bytes!("../icons/tray/raw/tray-on-dark-40.rgba")[..],
        (false, 48) => &include_bytes!("../icons/tray/raw/tray-on-dark-48.rgba")[..],
        (true, 16) => &include_bytes!("../icons/tray/raw/tray-on-light-16.rgba")[..],
        (true, 20) => &include_bytes!("../icons/tray/raw/tray-on-light-20.rgba")[..],
        (true, 24) => &include_bytes!("../icons/tray/raw/tray-on-light-24.rgba")[..],
        (true, 28) => &include_bytes!("../icons/tray/raw/tray-on-light-28.rgba")[..],
        (true, 32) => &include_bytes!("../icons/tray/raw/tray-on-light-32.rgba")[..],
        (true, 36) => &include_bytes!("../icons/tray/raw/tray-on-light-36.rgba")[..],
        (true, 40) => &include_bytes!("../icons/tray/raw/tray-on-light-40.rgba")[..],
        (true, 48) => &include_bytes!("../icons/tray/raw/tray-on-light-48.rgba")[..],
        _ => &include_bytes!("../icons/tray/raw/tray-on-dark-32.rgba")[..],
    }
}

fn tray_icon(app: &AppHandle) -> Image<'static> {
    let scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1.0);
    let size = tray_target_size(scale);
    let on_light_taskbar = taskbar_uses_light_theme();
    Image::new(tray_rgba(on_light_taskbar, size), size, size)
}

fn refresh_tray_theme(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    if let Err(error) = tray.set_icon(Some(tray_icon(app))) {
        tracing::debug!(%error, "Could not refresh the tray icon");
    }
}

fn schedule_tray_refresh(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        refresh_tray_theme(&app);
    });
}

#[cfg(windows)]
fn taskbar_uses_light_theme() -> bool {
    use windows::{
        core::w,
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
    };

    let mut light_theme: u32 = 0;
    let mut data_size = std::mem::size_of::<u32>() as u32;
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

    #[test]
    fn tray_icon_size_follows_display_scale() {
        assert_eq!(tray_target_size(1.0), 16);
        assert_eq!(tray_target_size(1.25), 20);
        assert_eq!(tray_target_size(1.5), 24);
        assert_eq!(tray_target_size(2.0), 32);
        assert_eq!(tray_target_size(3.0), 48);
    }

    #[test]
    fn embedded_tray_icons_are_complete_rgba_bitmaps() {
        for on_light_taskbar in [false, true] {
            for size in TRAY_SIZES {
                assert_eq!(
                    tray_rgba(on_light_taskbar, size).len(),
                    (size * size * 4) as usize,
                    "tray bitmap {size}px (light taskbar: {on_light_taskbar})"
                );
            }
        }
    }
}
