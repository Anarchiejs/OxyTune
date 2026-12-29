//! Desktop application settings: environment overrides and `<config>/settings.json`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::RwLock,
    time::Duration,
};

use oxytune_core::{
    auth::{
        default_config_dir, validate_redirect_uri, AuthConfig, Authenticator, DEFAULT_REDIRECT_URI,
    },
    engine::{EngineInit, LocalInit, SpotifyInit},
    quality::AudioQuality,
    soloist::SoloistConfig,
    sync::DEFAULT_SYNC_INTERVAL,
};
use serde::{Deserialize, Serialize};

const SETTINGS_FILE: &str = "settings.json";
/// Filename of the small last-playback/volume session in the config directory.
pub const PLAYBACK_STATE_FILE: &str = "playback-state.json";
/// The same for local files, so that each source resumes where it was.
pub const LOCAL_PLAYBACK_STATE_FILE: &str = "playback-state-local.json";

/// Full desktop configuration. It contains no tokens and no Soloist API key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    /// Spotify Developer Dashboard Client ID.
    pub client_id: String,
    /// Registered loopback OAuth redirect URI.
    pub redirect_uri: String,
    /// One playlist ID, URI, or URL.
    pub playlist: String,
    /// Official Soloist executable path.
    pub soloist_bin: String,
    /// Snapshot polling interval in seconds (1-3600).
    pub poll_interval_secs: u64,
    /// Resume the last playing track and position when the app launches.
    pub resume_on_launch: bool,
    /// Remember the output volume across launches.
    pub remember_volume: bool,
    /// Shuffle upcoming playback (false keeps playlist order).
    pub shuffle_enabled: bool,
    /// Register the fixed OxyTune global shortcuts.
    pub global_shortcuts_enabled: bool,
    /// Show a discreet Windows notification when a new track starts playing.
    pub notifications_enabled: bool,
    /// Start OxyTune when the current Windows user signs in.
    pub launch_at_login: bool,
    /// Show the player window immediately on a normal launch.
    pub open_window_on_launch: bool,
    /// The first-run welcome tour has been completed or skipped.
    pub onboarding_completed: bool,
    /// Window backdrop: `solid` (default), `mica`, or `acrylic`. Only the
    /// visible window uses it; the windowless background process is unaffected.
    pub window_material: String,
    /// Streaming quality: `auto` (default), `normal`, `high`, `very-high`, or
    /// `lossless`. Experimental: see `oxytune_core::quality`.
    pub audio_quality: String,
    /// Where music comes from: `spotify` (default) or `local`.
    pub music_source: String,
    /// Ask for the music source at every launch; nothing starts before the
    /// answer.
    pub ask_source_on_launch: bool,
    /// Folder whose audio files are played by the `local` source.
    pub local_folder: String,
}

/// Accepted values for [`AppSettings::window_material`].
pub const WINDOW_MATERIALS: [&str; 3] = ["solid", "mica", "acrylic"];

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            redirect_uri: DEFAULT_REDIRECT_URI.to_owned(),
            playlist: String::new(),
            soloist_bin: default_soloist_binary().to_string_lossy().into_owned(),
            poll_interval_secs: DEFAULT_SYNC_INTERVAL.as_secs(),
            resume_on_launch: true,
            remember_volume: true,
            shuffle_enabled: true,
            global_shortcuts_enabled: true,
            notifications_enabled: true,
            launch_at_login: false,
            open_window_on_launch: false,
            onboarding_completed: false,
            window_material: "solid".to_owned(),
            audio_quality: "auto".to_owned(),
            music_source: "spotify".to_owned(),
            ask_source_on_launch: true,
            local_folder: String::new(),
        }
    }
}

impl AppSettings {
    /// Trims text fields and clamps the polling interval.
    pub fn normalized(mut self) -> Self {
        self.client_id = self.client_id.trim().to_owned();
        self.redirect_uri = self.redirect_uri.trim().to_owned();
        if self.redirect_uri.is_empty() {
            self.redirect_uri = DEFAULT_REDIRECT_URI.to_owned();
        }
        self.playlist = self.playlist.trim().to_owned();
        self.soloist_bin = self.soloist_bin.trim().to_owned();
        if self.soloist_bin.is_empty() {
            self.soloist_bin = default_soloist_binary().to_string_lossy().into_owned();
        }
        self.poll_interval_secs = self.poll_interval_secs.clamp(1, 3600);
        let material = self.window_material.trim().to_ascii_lowercase();
        self.window_material = if WINDOW_MATERIALS.contains(&material.as_str()) {
            material
        } else {
            "solid".to_owned()
        };
        let quality = self.audio_quality.trim().to_ascii_lowercase();
        self.audio_quality = if AudioQuality::SETTINGS.contains(&quality.as_str()) {
            quality
        } else {
            "auto".to_owned()
        };
        self.music_source = if self.music_source.trim().eq_ignore_ascii_case("local") {
            "local".to_owned()
        } else {
            "spotify".to_owned()
        };
        self.local_folder = self.local_folder.trim().to_owned();
        self
    }

    /// Whether the user's own files are played instead of Spotify.
    pub fn plays_local_files(&self) -> bool {
        self.music_source == "local"
    }

    /// The settings after choosing a source, and optionally a folder, when
    /// OxyTune asks at launch.
    pub fn with_source(mut self, source: &str, folder: Option<String>, remember: bool) -> Self {
        self.music_source = source.to_owned();
        if let Some(folder) = folder {
            self.local_folder = folder;
        }
        self.ask_source_on_launch = !remember;
        self.normalized()
    }

    /// Checks the connection fields needed before a playlist is chosen.
    pub fn validate_connection(&self) -> Result<(), String> {
        if self.client_id.trim().is_empty() {
            return Err("A Spotify Client ID is required.".to_owned());
        }
        if self.redirect_uri.trim().is_empty() {
            return Err("An OAuth redirect URI is required.".to_owned());
        }
        validate_redirect_uri(&self.redirect_uri).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Checks the fields needed to run the configured engine.
    pub fn validate(&self) -> Result<(), String> {
        if self.plays_local_files() {
            // Local playback needs no Spotify setup at all.
            return validate_local_folder(&self.local_folder);
        }
        self.validate_connection()?;
        if self.playlist.trim().is_empty() {
            return Err("A playlist ID, URI, or URL is required.".to_owned());
        }
        validate_soloist_bin(&self.soloist_bin)?;
        Ok(())
    }
}

/// Managed Tauri state for the loaded settings file and its effective values.
pub struct SettingsState {
    path: PathBuf,
    config_dir: PathBuf,
    current: RwLock<AppSettings>,
}

impl SettingsState {
    /// Loads the file if present, applies environment overrides, and validates
    /// only the fields needed by the UI at this stage.
    pub fn load() -> Result<Self, String> {
        let config_dir = config_dir()?;
        let path = config_dir.join(SETTINGS_FILE);
        Ok(Self {
            current: RwLock::new(Self::read(&path)?),
            path,
            config_dir,
        })
    }

    fn read(path: &Path) -> Result<AppSettings, String> {
        let mut settings = if path.is_file() {
            let text = fs::read_to_string(path)
                .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            serde_json::from_str::<AppSettings>(text)
                .map_err(|error| format!("Invalid {}: {error}", path.display()))?
        } else {
            AppSettings::default()
        };
        settings = settings.normalized();
        apply_environment_overrides(&mut settings);
        Ok(settings.normalized())
    }

    /// A copy of the effective settings.
    pub fn current(&self) -> AppSettings {
        self.current
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// OxyTune per-user config directory (token/cache/Soloist state parent).
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// Validates, writes atomically, and publishes a new effective settings value.
    pub fn save(&self, next: AppSettings) -> Result<AppSettings, String> {
        let next = next.normalized();
        next.validate()?;
        self.persist(next)
    }

    fn persist(&self, next: AppSettings) -> Result<AppSettings, String> {
        let json = serde_json::to_vec_pretty(&next)
            .map_err(|error| format!("Could not serialize settings: {error}"))?;
        let temporary = self.path.with_extension("json.tmp");
        let write = (|| -> std::io::Result<()> {
            if let Some(parent) = self.path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&temporary, json)?;
            fs::rename(&temporary, &self.path)?;
            Ok(())
        })();
        if let Err(error) = write {
            let _ = fs::remove_file(&temporary);
            return Err(format!("Could not save {}: {error}", self.path.display()));
        }
        *self
            .current
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = next.clone();
        Ok(next)
    }

    /// Records that the first-run tour was completed or skipped. Playlist
    /// selection happens later, so this must work while the playlist is empty.
    pub fn set_onboarding_completed(&self) -> Result<(), String> {
        let mut next = self.current();
        if next.onboarding_completed {
            return Ok(());
        }
        next.onboarding_completed = true;
        self.persist(next.normalized()).map(|_| ())
    }

    /// Saves the source chosen when OxyTune asks for it.
    ///
    /// Spotify only needs its connection here: a missing playlist is chosen in
    /// the guided first run.
    pub fn choose_source(
        &self,
        source: &str,
        folder: Option<String>,
        remember: bool,
    ) -> Result<AppSettings, String> {
        let mut current = self.current();
        if source != "local" && current.client_id.is_empty() {
            // OxyTune Setup may have connected Spotify in the meantime.
            current = Self::read(&self.path)?;
            if current.client_id.is_empty() {
                return Err(
                    "Spotify is not connected yet. Run “OxyTune Setup” from your applications menu, then choose Spotify again."
                        .to_owned(),
                );
            }
        }
        let next = current.with_source(source, folder, remember);
        if next.plays_local_files() {
            validate_local_folder(&next.local_folder)?;
        } else {
            next.validate_connection()?;
        }
        self.persist(next)
    }

    /// What the engine does when the application starts.
    pub fn startup_init(&self) -> EngineInit {
        let current = self.current();
        if current.ask_source_on_launch {
            return EngineInit::ChooseSource;
        }
        self.engine_init(&current, true).unwrap_or_else(|error| {
            tracing::warn!(%error, "The saved music source is not usable; asking again");
            EngineInit::ChooseSource
        })
    }

    /// Builds the engine initializer for these settings.
    ///
    /// `resume_playback` is true for application startup (honouring the saved
    /// setting) and false for a live settings reconfigure, so reloading a new
    /// playlist does not unexpectedly auto-play.
    pub fn engine_init(
        &self,
        settings: &AppSettings,
        resume_playback: bool,
    ) -> Result<EngineInit, String> {
        engine_init(settings, &self.config_dir, resume_playback)
    }

    /// Updates only the shuffle preference, leaving every other effective
    /// setting untouched. Used by the small player-header toggle.
    pub fn set_shuffle(&self, enabled: bool) -> Result<(), String> {
        let mut next = self.current();
        if next.shuffle_enabled == enabled {
            return Ok(());
        }
        next.shuffle_enabled = enabled;
        self.persist(next.normalized()).map(|_| ())
    }

    /// Builds an Authenticator for on-demand Web API reads (playlist picker)
    /// from the current connection settings.
    pub fn authenticator(&self, settings: &AppSettings) -> Result<Authenticator, String> {
        settings.validate_connection()?;
        let auth_config = AuthConfig::new(
            settings.client_id.clone(),
            settings.redirect_uri.clone(),
            self.config_dir.join("token.json"),
        );
        Authenticator::new(auth_config)
            .map_err(|error| format!("Invalid Spotify authorization configuration: {error}"))
    }
}

/// Builds an `EngineInit` from settings.
fn engine_init(
    settings: &AppSettings,
    config_dir: &Path,
    resume_playback: bool,
) -> Result<EngineInit, String> {
    let poll_interval = Duration::from_secs(settings.poll_interval_secs.clamp(1, 3600));
    let resume_on_launch = resume_playback && settings.resume_on_launch;
    if settings.plays_local_files() {
        return Ok(EngineInit::Local(LocalInit {
            folder: PathBuf::from(&settings.local_folder),
            poll_interval,
            resume_on_launch,
            remember_volume: settings.remember_volume,
            state_path: config_dir.join(LOCAL_PLAYBACK_STATE_FILE),
            shuffle_enabled: settings.shuffle_enabled,
        }));
    }
    settings.validate_connection()?;
    let auth_config = AuthConfig::new(
        settings.client_id.clone(),
        settings.redirect_uri.clone(),
        config_dir.join("token.json"),
    );
    let authenticator = Authenticator::new(auth_config)
        .map_err(|error| format!("Invalid Spotify authorization configuration: {error}"))?;
    let soloist_bin = if settings.soloist_bin.trim().is_empty() {
        default_soloist_binary()
    } else {
        PathBuf::from(settings.soloist_bin.trim())
    };
    let mut soloist = SoloistConfig::new(
        soloist_bin,
        config_dir.join("soloist-data"),
        config_dir.join("soloist-cache"),
    );
    soloist.audio_quality = Some(AudioQuality::from_setting(&settings.audio_quality));
    Ok(EngineInit::Spotify(Box::new(SpotifyInit {
        authenticator,
        soloist,
        playlist: settings.playlist.clone(),
        poll_interval,
        resume_on_launch,
        remember_volume: settings.remember_volume,
        state_path: config_dir.join(PLAYBACK_STATE_FILE),
        shuffle_enabled: settings.shuffle_enabled,
    })))
}

/// Returns the OxyTune configuration directory used by both the CLI cache and
/// the desktop app (environment override, otherwise the per-user default).
pub fn config_dir() -> Result<PathBuf, String> {
    nonempty_env("OXYTUNE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| default_config_dir().ok())
        .ok_or_else(|| "Could not determine the OxyTune configuration directory.".to_owned())
}

fn nonempty_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn apply_environment_overrides(settings: &mut AppSettings) {
    if let Some(value) = nonempty_env("OXYTUNE_CLIENT_ID") {
        settings.client_id = value;
    }
    if let Some(value) = nonempty_env("OXYTUNE_REDIRECT_URI") {
        settings.redirect_uri = value;
    }
    if let Some(value) = nonempty_env("OXYTUNE_PLAYLIST") {
        settings.playlist = value;
    }
    if let Some(value) = nonempty_env("OXYTUNE_SOLOIST_BIN") {
        settings.soloist_bin = value;
    }
    if let Some(value) =
        nonempty_env("OXYTUNE_SYNC_INTERVAL").and_then(|value| value.parse::<u64>().ok())
    {
        settings.poll_interval_secs = value;
    }
}

fn default_soloist_binary() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = env::var("LOCALAPPDATA") {
            let candidate = PathBuf::from(local).join("OxyTune/soloist/soloist.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
        local_soloist_fallback()
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("soloist")
    }
}

fn local_soloist_fallback() -> PathBuf {
    env::var("LOCALAPPDATA")
        .ok()
        .map(|local| PathBuf::from(local).join("OxyTune/soloist/soloist.exe"))
        .unwrap_or_else(|| PathBuf::from("soloist.exe"))
}

fn validate_local_folder(folder: &str) -> Result<(), String> {
    if folder.trim().is_empty() {
        return Err("Choose the folder that contains your music.".to_owned());
    }
    let path = Path::new(folder.trim());
    if !path.is_absolute() {
        return Err("The music folder must be a full path.".to_owned());
    }
    if !path.is_dir() {
        return Err("The music folder was not found at that path.".to_owned());
    }
    Ok(())
}

fn validate_soloist_bin(path: &str) -> Result<(), String> {
    let path = PathBuf::from(path.trim());
    if !path.is_absolute() {
        return Err("The Soloist executable path must be an absolute path.".to_owned());
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name != "soloist.exe" && name != "soloist" {
        return Err("The Soloist executable must be named soloist.exe or soloist.".to_owned());
    }
    if !path.is_file() {
        return Err("The Soloist executable was not found at that path.".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_settings_files_keep_defaults() {
        let settings: AppSettings =
            serde_json::from_str(r#"{"clientId":"abc","playlist":"xyz","pollIntervalSecs":90}"#)
                .unwrap();
        assert_eq!(settings.client_id, "abc");
        assert_eq!(settings.playlist, "xyz");
        assert!(settings.resume_on_launch);
        assert!(settings.remember_volume);
        assert!(settings.shuffle_enabled);
        assert!(settings.global_shortcuts_enabled);
        assert!(settings.notifications_enabled);
        assert!(!settings.launch_at_login);
        assert!(!settings.open_window_on_launch);
        assert!(!settings.onboarding_completed);
        assert_eq!(settings.window_material, "solid");
        assert_eq!(settings.poll_interval_secs, 90);
    }

    #[test]
    fn unknown_window_materials_fall_back_to_solid() {
        for (input, expected) in [
            ("mica", "mica"),
            (" Acrylic ", "acrylic"),
            ("glass", "solid"),
            ("", "solid"),
        ] {
            let settings = AppSettings {
                window_material: input.to_owned(),
                ..AppSettings::default()
            }
            .normalized();
            assert_eq!(settings.window_material, expected, "input {input:?}");
        }
    }

    #[test]
    fn connection_validation_allows_an_unconfigured_playlist() {
        let settings = AppSettings {
            client_id: "client".to_owned(),
            playlist: String::new(),
            ..AppSettings::default()
        };
        assert!(settings.validate_connection().is_ok());
        assert!(settings.validate().is_err());
    }

    #[test]
    fn connection_validation_rejects_localhost_redirects() {
        let settings = AppSettings {
            client_id: "client".to_owned(),
            redirect_uri: "http://localhost:8888/callback".to_owned(),
            playlist: String::new(),
            ..AppSettings::default()
        };
        assert!(settings.validate_connection().is_err());
    }

    #[test]
    fn window_material_round_trips_through_json() {
        let settings = AppSettings {
            window_material: "mica".to_owned(),
            ..AppSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"windowMaterial\":\"mica\""));
        let loaded: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.window_material, "mica");
        let unknown = AppSettings {
            window_material: "glass".to_owned(),
            ..AppSettings::default()
        }
        .normalized();
        assert_eq!(unknown.window_material, "solid");
    }

    #[test]
    fn normalization_trims_fields_and_clamps_interval() {
        let settings = AppSettings {
            client_id: "  id  ".to_owned(),
            playlist: "  playlist  ".to_owned(),
            poll_interval_secs: 0,
            ..AppSettings::default()
        }
        .normalized();
        assert_eq!(settings.client_id, "id");
        assert_eq!(settings.playlist, "playlist");
        assert_eq!(settings.poll_interval_secs, 1);
    }

    #[test]
    fn older_settings_files_keep_spotify_and_ask_for_the_source() {
        let settings: AppSettings =
            serde_json::from_str(r#"{"clientId":"abc","playlist":"xyz"}"#).unwrap();
        assert!(!settings.plays_local_files());
        assert!(settings.ask_source_on_launch);
        assert!(settings.local_folder.is_empty());
    }

    #[test]
    fn local_playback_needs_a_folder_but_no_spotify_setup() {
        let folder = std::env::temp_dir();
        let settings = AppSettings::default().with_source(
            "local",
            Some(folder.to_string_lossy().into_owned()),
            true,
        );
        assert!(settings.client_id.is_empty());
        assert!(!settings.ask_source_on_launch);
        assert!(settings.validate().is_ok());
        let init = engine_init(&settings, Path::new("config"), true).unwrap();
        let EngineInit::Local(init) = init else {
            panic!("expected local playback");
        };
        assert_eq!(init.folder, folder);
        assert!(init.state_path.ends_with(LOCAL_PLAYBACK_STATE_FILE));

        for folder in ["", "relative/music", "/no/such/oxytune/folder"] {
            let settings =
                AppSettings::default().with_source("local", Some(folder.to_owned()), false);
            assert!(settings.validate().is_err(), "folder {folder:?}");
        }
    }

    #[test]
    fn unknown_sources_fall_back_to_spotify() {
        let settings = AppSettings::default().with_source("tape", None, false);
        assert!(!settings.plays_local_files());
        assert!(settings.ask_source_on_launch);
    }
}
