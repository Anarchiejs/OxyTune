//! Desktop application settings: environment overrides and `<config>/settings.json`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::RwLock,
    time::Duration,
};

use oxytune_core::{
    auth::{default_config_dir, AuthConfig, Authenticator, DEFAULT_REDIRECT_URI},
    engine::EngineInit,
    soloist::SoloistConfig,
    sync::DEFAULT_SYNC_INTERVAL,
};
use serde::{Deserialize, Serialize};

const SETTINGS_FILE: &str = "settings.json";
/// Filename of the small last-playback/volume session in the config directory.
pub const PLAYBACK_STATE_FILE: &str = "playback-state.json";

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
}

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
        self
    }

    /// Checks the connection fields needed before a playlist is chosen.
    pub fn validate_connection(&self) -> Result<(), String> {
        if self.client_id.trim().is_empty() {
            return Err("A Spotify Client ID is required.".to_owned());
        }
        if self.redirect_uri.trim().is_empty() {
            return Err("An OAuth redirect URI is required.".to_owned());
        }
        Ok(())
    }

    /// Checks the fields needed to run the configured engine.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_connection()?;
        if self.playlist.trim().is_empty() {
            return Err("A playlist ID, URI, or URL is required.".to_owned());
        }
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
        let mut settings = if path.is_file() {
            let text = fs::read_to_string(&path)
                .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
            serde_json::from_str::<AppSettings>(&text)
                .map_err(|error| format!("Invalid {}: {error}", path.display()))?
        } else {
            AppSettings::default()
        };
        settings = settings.normalized();
        apply_environment_overrides(&mut settings);
        Ok(Self {
            path,
            config_dir,
            current: RwLock::new(settings.normalized()),
        })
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
        self.save(next).map(|_| ())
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

/// Builds an `EngineInit` from settings; also used at startup before the
/// `SettingsState` has been managed as Tauri state.
pub fn engine_init(
    settings: &AppSettings,
    config_dir: &Path,
    resume_playback: bool,
) -> Result<EngineInit, String> {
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
    let soloist = SoloistConfig::new(
        soloist_bin,
        config_dir.join("soloist-data"),
        config_dir.join("soloist-cache"),
    );
    Ok(EngineInit {
        authenticator,
        soloist,
        playlist: settings.playlist.clone(),
        poll_interval: Duration::from_secs(settings.poll_interval_secs.clamp(1, 3600)),
        resume_on_launch: resume_playback && settings.resume_on_launch,
        remember_volume: settings.remember_volume,
        state_path: config_dir.join(PLAYBACK_STATE_FILE),
        shuffle_enabled: settings.shuffle_enabled,
    })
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
        PathBuf::from("soloist.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("soloist")
    }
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
        assert_eq!(settings.poll_interval_secs, 90);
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
}
