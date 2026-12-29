//! OxyTune desktop entry point: tray-resident background playback and an
//! on-demand, destroyable webview window.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod covers;
mod media;
mod settings;
mod taskbar;
mod tray;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

use covers::CoverCache;
use oxytune_core::{
    engine::{EngineHandle, EngineInit, LibraryRescan, NowPlaying, PlayerState},
    playlist::{list_user_playlists as fetch_user_playlists, UserPlaylist},
};
use settings::{AppSettings, SettingsState};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tracing_subscriber::EnvFilter;

const DESKTOP_LOG_FILTER: &str =
    "warn,oxytune_core=info,oxytune_app=info,OxyTune=info,oxytune=info";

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

/// The warning for the last days of the running Soloist build, if any.
#[tauri::command]
fn get_soloist_warning(engine: State<'_, EngineHandle>) -> Option<String> {
    engine.snapshot().soloist_expiry_warning()
}

#[tauri::command]
async fn get_cover(
    url: String,
    cache: State<'_, Arc<CoverCache>>,
    settings: State<'_, SettingsState>,
) -> Result<String, String> {
    if !covers::is_local_cover(&url) {
        return cache.data_url(&url).await;
    }
    let cache = Arc::clone(&cache);
    let folder = PathBuf::from(settings.current().local_folder);
    tauri::async_runtime::spawn_blocking(move || cache.local_data_url(&url, &folder))
        .await
        .map_err(|error| error.to_string())?
}

/// The cached image of a local file's embedded cover. Blocking.
pub(crate) fn local_cover_file(app: &AppHandle, reference: &str) -> Result<PathBuf, String> {
    let folder = PathBuf::from(app.state::<SettingsState>().current().local_folder);
    app.state::<Arc<CoverCache>>()
        .local_file(reference, &folder)
}

/// Starts the source chosen when OxyTune asks at launch.
#[tauri::command]
async fn choose_source(
    source: String,
    folder: Option<String>,
    remember: bool,
    settings: State<'_, SettingsState>,
    engine: State<'_, EngineHandle>,
) -> Result<AppSettings, String> {
    let saved = settings.choose_source(&source, folder, remember)?;
    let init = settings.engine_init(&saved, true)?;
    engine.reconfigure(init).await?;
    Ok(saved)
}

/// Opens the system's folder picker; `None` when it is cancelled.
#[tauri::command]
async fn pick_local_folder(
    current: Option<String>,
    window: tauri::WebviewWindow,
) -> Result<Option<String>, String> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("Choose your music folder")
        .set_parent(&window);
    if let Some(folder) = current.map(PathBuf::from).filter(|folder| folder.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    // Native dialogs must be created on the main thread.
    let (sender, receiver) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _ = sender.send(dialog.pick_folder());
        })
        .map_err(|error| error.to_string())?;
    let picked = receiver
        .await
        .map_err(|_| "The folder picker could not be opened.".to_owned())?
        .await;
    let Some(folder) = picked else {
        return Ok(None);
    };
    let path = folder.path().to_owned();
    path.into_os_string()
        .into_string()
        .map(Some)
        .map_err(|_| "This folder name contains characters OxyTune cannot store.".to_owned())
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
async fn rescan_library(engine: State<'_, EngineHandle>) -> Result<LibraryRescan, String> {
    engine.rescan_library().await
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

/// Taskbar-button progress, sent by the open window about once a second.
#[tauri::command]
fn set_taskbar_progress(mode: String, position_ms: u64, duration_ms: u64, app: AppHandle) {
    taskbar::set_progress(
        &app,
        taskbar::ProgressMode::parse(&mode),
        position_ms,
        duration_ms,
    );
}

#[tauri::command]
async fn save_settings(
    settings: AppSettings,
    app: AppHandle,
    state: State<'_, SettingsState>,
    engine: State<'_, EngineHandle>,
) -> Result<AppSettings, String> {
    let previous = state.current();
    let mut next = settings.normalized();
    // Shuffle is a live mode persisted by the header, tray, and shortcut.
    // A Settings save must not rewrite a stale form snapshot.
    next.shuffle_enabled = previous.shuffle_enabled;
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
    let material_changed = previous.window_material != next.window_material;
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

    // Only the music source and what it plays need a reload: the folder for
    // local files; the playlist, the Web API connection, the Soloist binary,
    // and the streaming quality (read when Soloist starts) for Spotify.
    // "Resume on launch" is read at startup only, and the sync interval and
    // remembered volume are applied live without interrupting playback.
    let source_changed = previous.music_source != saved.music_source;
    let engine_changed = source_changed
        || if saved.plays_local_files() {
            previous.local_folder != saved.local_folder
        } else {
            previous.client_id != saved.client_id
                || previous.redirect_uri != saved.redirect_uri
                || previous.playlist != saved.playlist
                || previous.soloist_bin != saved.soloist_bin
                || previous.audio_quality != saved.audio_quality
        };
    // While OxyTune still asks for the source, the answer starts the engine.
    let choosing = engine.snapshot().status == "choosing";
    let preferences_changed = previous.poll_interval_secs != saved.poll_interval_secs
        || previous.remember_volume != saved.remember_volume;
    if engine_changed && !choosing {
        // The other source continues where it was left.
        let init = state.engine_init(&saved, source_changed)?;
        if let Err(error) = engine.reconfigure(init).await {
            return Err(format!(
                "Settings were saved, but the playback engine could not reload: {error}"
            ));
        }
    } else if preferences_changed && !choosing {
        engine
            .update_preferences(
                saved.remember_volume,
                std::time::Duration::from_secs(saved.poll_interval_secs),
            )
            .await?;
    }
    if material_changed {
        if let Some(window) = app.get_webview_window("main") {
            apply_window_material(&window, &saved.window_material);
        }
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
            get_soloist_warning,
            get_cover,
            choose_source,
            pick_local_folder,
            get_settings,
            complete_onboarding,
            save_settings,
            list_user_playlists,
            set_shuffle,
            get_up_next,
            get_playlist_tracks,
            rescan_library,
            move_upcoming,
            play_upcoming,
            make_upcoming_next,
            play_playlist_track,
            set_sleep_timer_duration,
            set_sleep_timer_tracks,
            clear_sleep_timer,
            minimize_window,
            start_window_drag,
            close_window,
            set_taskbar_progress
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
            let init = settings_state.startup_init();
            // A question or the guided first run needs the window.
            let show_on_start = cli_show_window
                || current.open_window_on_launch
                || matches!(init, EngineInit::ChooseSource)
                || (!current.plays_local_files() && current.playlist.trim().is_empty());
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
            let tray_started = std::time::Instant::now();
            tray::build(app.handle())?;
            spawn_state_bridge(app.handle().clone(), engine);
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
        .unwrap_or_else(|error| {
            tracing::error!(%error, "failed to build the OxyTune desktop application");
            std::process::exit(1);
        });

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
                } else if matches!(
                    event,
                    tauri::WindowEvent::ThemeChanged(_)
                        | tauri::WindowEvent::ScaleFactorChanged { .. }
                ) {
                    tray::refresh_theme(app);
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
            // SAFETY: trims only this process; called after the main window is gone.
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
    let filter = EnvFilter::new(DESKTOP_LOG_FILTER);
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
        let mut thumb_playing: Option<bool> = None;
        let mut expiry_notified = false;
        // Apply the initial snapshot too, so the tray is right before the
        // first change arrives.
        let mut first = true;
        loop {
            if !first && state.changed().await.is_err() {
                break;
            }
            first = false;
            let snapshot = state.borrow_and_update().clone();
            media::update(&app, &snapshot);
            tray::update(&app, &snapshot);
            let playing = matches!(snapshot.status.as_str(), "playing" | "buffering");
            if thumb_playing != Some(playing) {
                thumb_playing = Some(playing);
                taskbar::set_playing(&app, playing);
            }

            // Once per run, for the usual case of OxyTune playing from the tray.
            // An open window shows the same warning itself.
            if !expiry_notified {
                if let Some(warning) = snapshot.soloist_expiry_warning() {
                    expiry_notified = true;
                    tracing::warn!("{warning}");
                    if app.state::<SettingsState>().current().notifications_enabled {
                        if let Err(error) = app
                            .notification()
                            .builder()
                            .title("Renew Spotify Soloist")
                            .body(warning)
                            .show()
                        {
                            tracing::warn!(%error, "Could not show the Soloist expiry notification");
                        }
                    }
                }
            }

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
                        toggle_shuffle(&app_for_task);
                        Ok(())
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

/// Flips shuffle in the engine and persists it, exactly like the header
/// toggle. Used by the global shortcut and the tray menu.
pub(crate) fn toggle_shuffle(app: &AppHandle) {
    let app = app.clone();
    let engine = app.state::<EngineHandle>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let enabled = !engine.snapshot().shuffle_enabled;
        match engine.set_shuffle(enabled).await {
            Ok(()) => {
                if let Err(error) = app.state::<SettingsState>().set_shuffle(enabled) {
                    let _ = engine.set_shuffle(!enabled).await;
                    tracing::warn!(%error, "Could not persist the shuffle setting");
                }
            }
            Err(error) => tracing::warn!(%error, "Could not toggle shuffle"),
        }
    });
}

fn window_effects(material: &str) -> Option<tauri::utils::config::WindowEffectsConfig> {
    use tauri::window::{Effect, EffectsBuilder};
    match material {
        "mica" => Some(EffectsBuilder::new().effect(Effect::MicaDark).build()),
        "acrylic" => Some(EffectsBuilder::new().effect(Effect::Acrylic).build()),
        _ => None,
    }
}

/// Applies a material to the open window. Mica/Acrylic need the window to have
/// been created transparent; switching from Solid shows on the next opening.
fn apply_window_material(window: &tauri::WebviewWindow, material: &str) {
    if let Err(error) = window.set_effects(window_effects(material)) {
        tracing::debug!(%error, material, "Could not apply the window material");
    }
}

pub(crate) fn show_window(app: &AppHandle) {
    *WINDOW_SHOW_REQUESTED
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::time::Instant::now());
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        tray::schedule_theme_refresh(app);
        return;
    }
    let (width, height) = preferred_window_size(app);
    let material = app
        .try_state::<SettingsState>()
        .map(|settings| settings.current().window_material)
        .unwrap_or_else(|| "solid".to_owned());
    let effects = window_effects(&material);
    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("OxyTune")
        .inner_size(width, height)
        .min_inner_size(360.0, 480.0)
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .shadow(true)
        .center();
    builder = match effects {
        // A material needs a transparent window so DWM can paint behind the page.
        Some(effects) => builder
            .transparent(true)
            .background_color(tauri::window::Color(0, 0, 0, 0))
            .effects(effects),
        None => builder.background_color(tauri::window::Color(7, 16, 15, 255)),
    };
    match builder.build() {
        Ok(window) => {
            apply_rounded_corners(&window);
            // Thumbnail buttons and the tray refresh are queued after the build,
            // so they never delay the window's first paint.
            taskbar::attach(app);
            tray::schedule_theme_refresh(app);
        }
        Err(error) => tracing::error!(%error, "Could not create the OxyTune window"),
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
        // SAFETY: `hwnd` belongs to the live main window; the preference value
        // is a stack DWORD whose size matches DWMWA_WINDOW_CORNER_PREFERENCE.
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

const DEFAULT_WINDOW_WIDTH: f64 = 448.0;
const DEFAULT_WINDOW_HEIGHT: f64 = 736.0;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_log_filter_keeps_third_party_crates_at_warn() {
        let directives: Vec<&str> = DESKTOP_LOG_FILTER.split(',').collect();
        assert_eq!(directives[0], "warn");
        assert!(DESKTOP_LOG_FILTER.contains("OxyTune=info"));
        assert!(!DESKTOP_LOG_FILTER.contains("rspotify"));
        for directive in directives {
            let Some((target, level)) = directive.split_once('=') else {
                assert_eq!(directive, "warn");
                continue;
            };
            assert!(
                matches!(
                    target,
                    "oxytune_core" | "oxytune_app" | "OxyTune" | "oxytune"
                ),
                "unexpected target {target}"
            );
            assert_eq!(level, "info");
        }
    }

    #[test]
    fn solid_material_has_no_window_effect() {
        assert!(window_effects("solid").is_none());
        assert!(window_effects("mica").is_some());
        assert!(window_effects("acrylic").is_some());
    }
}
