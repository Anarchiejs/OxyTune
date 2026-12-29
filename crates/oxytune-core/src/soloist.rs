//! Official Spotify Soloist playback backend.
//!
//! Spotify Soloist is a separately distributed headless player from Spotify.
//! OxyTune supervises it as a child process, talks to its loopback-only
//! WebSocket API, enforces OxyTune's shuffled order, and preloads the lookahead
//! track into Soloist's queue so tracks follow without Soloist autoplay.

use crate::quality::{self, AudioQuality, AudioQualityReport};
use std::{
    fs,
    io::Read,
    net::IpAddr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::{
    net::TcpStream,
    process::{Child, Command},
    time::{sleep, timeout, Instant},
};
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

use crate::{
    player::{PlaybackBackend, PlaybackOutcome, PlayerError, StartResult, SOLOIST_RENEWAL_STEP},
    playlist::PlaylistTrack,
};

type SoloistSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type AsyncResult<T> = std::result::Result<T, PlayerError>;

const DEFAULT_DEVICE_NAME: &str = "OxyTune";
const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_PAIRING_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound, in megabytes, for Soloist's audio cache (`--cache-size`).
/// Soloist's own default is unlimited, so the cache grew for as long as
/// music played; Spotify content is cached only as far as playback needs.
const SOLOIST_CACHE_SIZE_MB: u32 = 256;
/// Exit code of a Soloist build that is past its 90-day lifetime.
const EXPIRED_EXIT_CODE: i32 = 10;
const DAY_SECS: u64 = 24 * 60 * 60;
/// How long after its build date Soloist keeps working.
const BUILD_LIFETIME_SECS: u64 = 90 * DAY_SECS;
/// How long before the expiry OxyTune starts to warn.
const EXPIRY_WARNING_SECS: u64 = 7 * DAY_SECS;

/// Paths and limits for supervising the official Spotify Soloist daemon.
#[derive(Debug, Clone)]
pub struct SoloistConfig {
    /// The official Soloist executable (`soloist.exe` on Windows).
    pub executable: PathBuf,
    /// Soloist's persistent data directory (API key, paired session, identity).
    pub data_dir: PathBuf,
    /// Soloist's volatile playback cache directory.
    pub cache_dir: PathBuf,
    /// Name shown in Spotify's Connect device picker.
    pub device_name: String,
    /// How long to wait for Soloist to open its WebSocket API.
    pub startup_timeout: Duration,
    /// How long to wait for first-time Spotify Connect pairing.
    pub pairing_timeout: Duration,
    /// How long to wait for a requested track to start.
    pub start_timeout: Duration,
    /// Volume Soloist starts with (`--initial-volume`), when set.
    pub initial_volume: Option<u8>,
    /// Streaming quality stored in Soloist's settings before it starts;
    /// `None` leaves them untouched.
    pub audio_quality: Option<AudioQuality>,
}

impl SoloistConfig {
    /// Creates a configuration with a five-minute pairing window and OxyTune's defaults.
    pub fn new(
        executable: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            executable: executable.into(),
            data_dir: data_dir.into(),
            cache_dir: cache_dir.into(),
            device_name: DEFAULT_DEVICE_NAME.to_owned(),
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            pairing_timeout: DEFAULT_PAIRING_TIMEOUT,
            start_timeout: DEFAULT_START_TIMEOUT,
            initial_volume: None,
            audio_quality: None,
        }
    }

    /// Whether a running Soloist started with `self` serves `other` as well.
    ///
    /// Only the process identity (binary, directories, device name) and the
    /// streaming quality, read at startup, matter; the initial volume and
    /// timeouts do not require a restart.
    pub fn same_process(&self, other: &SoloistConfig) -> bool {
        self.executable == other.executable
            && self.data_dir == other.data_dir
            && self.cache_dir == other.cache_dir
            && self.device_name == other.device_name
            && self.audio_quality == other.audio_quality
    }
}

/// Display metadata Soloist attaches to a playable item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoloistItem {
    /// Canonical Spotify URI.
    pub uri: String,
    /// Track title.
    pub title: String,
    /// Artist names.
    pub artists: Vec<String>,
    /// Album name.
    pub album: String,
    /// Largest cover image URL.
    pub cover_url: Option<String>,
    /// Duration in milliseconds (0 when unknown).
    pub duration_ms: u64,
}

/// One upcoming entry of Spotify's play queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry {
    /// `queue` (added by a user or app), `context`, `autoplay`, ...
    pub source: String,
    /// The queued item.
    pub item: SoloistItem,
}

impl QueueEntry {
    /// Whether this entry was explicitly added to Spotify's queue.
    pub fn is_user_queued(&self) -> bool {
        self.source == "queue"
    }
}

/// Shuffle/repeat options reported with a playback snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaybackOptions {
    /// Context shuffle, when reported.
    pub shuffle: Option<bool>,
    /// `off`, `context`, or `track`, when reported.
    pub repeat: Option<String>,
}

impl PlaybackOptions {
    /// Whether Soloist follows only explicitly queued items (no shuffle/repeat).
    pub fn is_explicit(&self) -> bool {
        self.shuffle == Some(false) && self.repeat.as_deref() == Some("off")
    }
}

/// A playback position anchor reported by Spotify Soloist.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlaybackPosition {
    /// Position in milliseconds at `timestamp_ms`.
    pub position_ms: u64,
    /// Server wall-clock timestamp as Unix epoch milliseconds.
    pub timestamp_ms: u64,
    /// Position speed multiplier: 1 while playing, 0 while paused/idle.
    pub speed: f64,
}

/// A typed subset of the events from Soloist's WebSocket API used by the app.
#[derive(Debug, Clone, PartialEq)]
pub enum SoloistEvent {
    /// Authentication or active-device state changed.
    AuthState {
        /// Whether a Spotify Connect session is logged in.
        logged_in: bool,
        /// Whether Soloist is the active Connect device.
        is_active: bool,
        /// Device name, when supplied.
        device_name: Option<String>,
    },
    /// A full playback snapshot (on connect, on request, or after a broad change).
    PlaybackState {
        /// `idle`, `playing`, `paused`, or `buffering`.
        status: String,
        /// Current item URI, when available.
        uri: Option<String>,
        /// Current item metadata, when available.
        item: Option<SoloistItem>,
        /// Position anchor.
        position: PlaybackPosition,
        /// Volume percentage, when supplied.
        volume: Option<u8>,
        /// Streaming quality of the current item, when known.
        audio_quality: Option<AudioQualityReport>,
        /// Whether Soloist is the active Connect device.
        is_active: bool,
        /// Shuffle/repeat options.
        options: PlaybackOptions,
    },
    /// A granular playback status change.
    PlaybackChanged {
        /// New status string.
        status: String,
    },
    /// The current item changed.
    TrackChanged {
        /// URI of the new item, when available.
        uri: Option<String>,
        /// Metadata of the new item, when available.
        item: Option<SoloistItem>,
    },
    /// Spotify's upcoming play queue changed.
    QueueChanged {
        /// Upcoming entries in play order.
        upcoming: Vec<QueueEntry>,
    },
    /// A new position anchor (use it to interpolate locally between events).
    PositionSync(PlaybackPosition),
    /// The output volume changed.
    VolumeChanged {
        /// New volume percentage, when supplied.
        volume: Option<u8>,
    },
    /// Active-device status changed.
    DeviceChanged {
        /// New active-device state, when supplied.
        is_active: Option<bool>,
    },
    /// A control command was accepted. This does not guarantee state has changed.
    CommandResult {
        /// Echoed command name.
        command: String,
    },
    /// Soloist rejected a command or reported an error for this client.
    Error {
        /// Human-readable error message.
        message: String,
    },
    /// An event this application does not interpret.
    Other {
        /// Event type name.
        event_type: String,
    },
}

/// Parses one decoded Soloist WebSocket JSON message.
pub fn parse_event(event: &Value) -> SoloistEvent {
    let event_type = event_type(event).unwrap_or("");
    match event_type {
        "auth_state" => SoloistEvent::AuthState {
            logged_in: event_logged_in(event),
            is_active: event
                .get("is_active")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            device_name: event
                .get("device_name")
                .and_then(Value::as_str)
                .map(str::to_owned),
        },
        "playback_state" => SoloistEvent::PlaybackState {
            status: event_status(event).unwrap_or("").to_owned(),
            uri: entity_uri(event).map(str::to_owned),
            item: event.get("item").and_then(parse_item),
            position: parse_position(event),
            volume: event_volume(event),
            audio_quality: parse_audio_quality(event),
            is_active: event
                .get("is_active")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            options: parse_options(event),
        },
        "playback_changed" => SoloistEvent::PlaybackChanged {
            status: event_status(event).unwrap_or("").to_owned(),
        },
        "track_changed" => SoloistEvent::TrackChanged {
            uri: entity_uri(event).map(str::to_owned),
            item: event.get("item").and_then(parse_item),
        },
        "queue_changed" => SoloistEvent::QueueChanged {
            upcoming: event
                .get("upcoming")
                .and_then(Value::as_array)
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(|entry| {
                            Some(QueueEntry {
                                source: entry
                                    .get("source")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned(),
                                item: parse_item(entry.get("item")?)?,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
        },
        "position_sync" => SoloistEvent::PositionSync(parse_position(event)),
        "volume_changed" => SoloistEvent::VolumeChanged {
            volume: event_volume(event),
        },
        "device_changed" => SoloistEvent::DeviceChanged {
            is_active: event.get("is_active").and_then(Value::as_bool),
        },
        "command_result" => SoloistEvent::CommandResult {
            command: event_command(event).unwrap_or("").to_owned(),
        },
        "error" => SoloistEvent::Error {
            message: event_message(event),
        },
        other => SoloistEvent::Other {
            event_type: other.to_owned(),
        },
    }
}

fn parse_position(event: &Value) -> PlaybackPosition {
    let position = event.get("position").unwrap_or(&Value::Null);
    PlaybackPosition {
        position_ms: position
            .get("position_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        timestamp_ms: position
            .get("timestamp_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        speed: position.get("speed").and_then(Value::as_f64).unwrap_or(0.0),
    }
}

/// Reads Soloist's item JSON (`uri` plus `decorations`, `creators`, `parent`
/// and `playback`) into display metadata.
fn parse_item(item: &Value) -> Option<SoloistItem> {
    let uri = item
        .get("uri")
        .and_then(Value::as_str)
        .filter(|uri| !uri.is_empty())?
        .to_owned();
    let name_of = |entity: &Value| {
        entity
            .pointer("/decorations/identity/name")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let title = name_of(item).unwrap_or_default();
    let artists = item
        .get("creators")
        .and_then(Value::as_array)
        .map(|creators| {
            creators
                .iter()
                .filter_map(|creator| creator.get("entity").and_then(name_of))
                .collect()
        })
        .unwrap_or_default();
    let album = item
        .pointer("/parent/entity")
        .and_then(name_of)
        .unwrap_or_default();
    let covers = item
        .pointer("/decorations/visual_identity/cover")
        .and_then(Value::as_array);
    let cover_url = covers.and_then(|covers| {
        let url_for = |size: &str| {
            covers
                .iter()
                .find(|cover| cover.get("size").and_then(Value::as_str) == Some(size))
                .and_then(|cover| cover.get("url").and_then(Value::as_str))
        };
        url_for("xlarge")
            .or_else(|| url_for("large"))
            .or_else(|| url_for("default"))
            .or_else(|| {
                covers
                    .last()
                    .and_then(|cover| cover.get("url").and_then(Value::as_str))
            })
            .map(str::to_owned)
    });
    let duration_ms = item
        .pointer("/playback/duration_ms")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some(SoloistItem {
        uri,
        title,
        artists,
        album,
        cover_url,
        duration_ms,
    })
}

fn parse_options(event: &Value) -> PlaybackOptions {
    let options = event.get("options").unwrap_or(&Value::Null);
    PlaybackOptions {
        shuffle: options.get("shuffle").and_then(Value::as_bool),
        repeat: options
            .get("repeat")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

fn parse_audio_quality(event: &Value) -> Option<AudioQualityReport> {
    let quality = event.get("audio_quality")?;
    let tier = quality.get("tier").and_then(Value::as_str)?;
    (tier != "unknown").then(|| AudioQualityReport {
        tier: tier.to_owned(),
        bit_depth: quality
            .get("source_bit_depth")
            .and_then(Value::as_u64)
            .and_then(|depth| u8::try_from(depth).ok()),
    })
}

fn event_volume(event: &Value) -> Option<u8> {
    event
        .get("volume")
        .and_then(Value::as_u64)
        .map(|volume| volume.min(100) as u8)
}

/// A supervised Spotify Soloist process with an active loopback WebSocket API.
pub struct SoloistBackend {
    // Dropping the backend drops this child with kill_on_drop(true).
    _child: Child,
    socket: SoloistSocket,
    config: SoloistConfig,
    log_path: PathBuf,
    expires_at_unix_secs: Option<u64>,
    current_uri: Option<String>,
    expected_next_uri: Option<String>,
    next_ready: bool,
    needs_restart: bool,
    cli_prepared: bool,
}

impl SoloistBackend {
    /// Starts Soloist, waits for its WebSocket API, ensures login, and configures
    /// explicit queue control (random/repeat disabled).
    ///
    /// On first use, Soloist must be paired from a Spotify app. This method
    /// prints the pairing instruction via `tracing` and waits up to
    /// [`SoloistConfig::pairing_timeout`] for the Connect login event.
    pub async fn connect(config: SoloistConfig) -> AsyncResult<Self> {
        fs::create_dir_all(&config.data_dir).map_err(|error| {
            PlayerError::SoloistStart(format!(
                "could not create the Soloist data directory {}: {error}",
                config.data_dir.display()
            ))
        })?;
        fs::create_dir_all(&config.cache_dir).map_err(|error| {
            PlayerError::SoloistStart(format!(
                "could not create the Soloist cache directory {}: {error}",
                config.cache_dir.display()
            ))
        })?;

        // Never silently attach to, or delete files belonging to, a Soloist
        // daemon that is still listening. A clean shutdown removes these files.
        if let Some((old_addr, old_port)) = read_endpoint(&config.data_dir) {
            if endpoint_is_reachable(&old_addr, old_port).await {
                return Err(PlayerError::SoloistStart(format!(
                    "another Spotify Soloist instance is already using {}. Stop it first or use another config directory.",
                    config.data_dir.display()
                )));
            }
            let _ = fs::remove_file(config.data_dir.join("ws.addr"));
            let _ = fs::remove_file(config.data_dir.join("ws.port"));
        }

        // Only while no Soloist is running on this directory (checked above).
        if let Some(quality) = config.audio_quality {
            if let Err(error) = quality::apply(&config.data_dir, quality) {
                tracing::warn!("Could not set the streaming quality: {error}");
            }
        }

        let log_path = config.cache_dir.join("soloist.log");
        let log_file = fs::File::create(&log_path).map_err(|error| {
            PlayerError::SoloistStart(format!(
                "could not create the Soloist log file {}: {error}",
                log_path.display()
            ))
        })?;
        let log_file_for_stderr = log_file.try_clone().map_err(|error| {
            PlayerError::SoloistStart(format!(
                "could not prepare the Soloist log file {}: {error}",
                log_path.display()
            ))
        })?;

        let mut command = Command::new(&config.executable);
        command
            .arg("--device-name")
            .arg(&config.device_name)
            .arg("--data-dir")
            .arg(&config.data_dir)
            .arg("--cache-dir")
            .arg(&config.cache_dir)
            .arg("--cache-size")
            .arg(SOLOIST_CACHE_SIZE_MB.to_string())
            .arg("--ws")
            .arg("127.0.0.1:0");
        if let Some(volume) = config.initial_volume {
            command
                .arg("--initial-volume")
                .arg(volume.min(100).to_string());
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_file_for_stderr))
            .kill_on_drop(true);

        // Soloist is a console-subsystem executable. When OxyTune is launched
        // as a GUI application it has no console to inherit, so without this
        // flag Windows creates a new visible console window for Soloist and
        // its crashpad handler. DETACHED_PROCESS starts it without any console
        // at all (not even a hidden conhost), which saves roughly 10 MB while
        // the player UI is closed and keeps the daemon windowless like the UI.
        // Standard handles are explicitly redirected above to the Soloist log.
        #[cfg(windows)]
        {
            command.creation_flags(0x0000_0008); // DETACHED_PROCESS
        }

        let mut child = command.spawn().map_err(|error| {
            PlayerError::SoloistStart(format!(
                "could not launch {}: {error}. Set OXYTUNE_SOLOIST_BIN or --soloist-bin to the official Soloist executable.",
                config.executable.display()
            ))
        })?;

        // Tie Soloist's lifetime to this process: if OxyTune exits without
        // running its shutdown path (crash, abort, Task Manager), Windows
        // closes the job and kills Soloist instead of leaving an orphan that
        // keeps playing and holds the data-directory lock.
        #[cfg(windows)]
        process_job::assign(&child);

        let started = Instant::now();
        let (addr, port) = loop {
            if let Some(status) = child.try_wait().map_err(|error| {
                PlayerError::SoloistStart(format!("could not query Soloist status: {error}"))
            })? {
                if status.code() == Some(EXPIRED_EXIT_CODE) {
                    return Err(PlayerError::SoloistExpired);
                }
                return Err(PlayerError::SoloistStart(format!(
                    "Soloist exited with {status} before opening its WebSocket API. Check that its API key is stored with `soloist setup-api-key --data-dir {}`, that no other Soloist instance uses that directory, and inspect {}.",
                    config.data_dir.display(),
                    log_path.display()
                )));
            }
            if let Some(endpoint) = read_endpoint(&config.data_dir) {
                break endpoint;
            }
            if started.elapsed() >= config.startup_timeout {
                let _ = child.kill().await;
                return Err(PlayerError::SoloistStart(format!(
                    "timed out waiting for the Soloist WebSocket API. Inspect {}.",
                    log_path.display()
                )));
            }
            sleep(Duration::from_millis(100)).await;
        };

        let url = format!("ws://{addr}:{port}");
        let (socket, _) = match timeout(Duration::from_secs(5), connect_async(url.as_str())).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(error)) => {
                let _ = child.kill().await;
                return Err(PlayerError::SoloistApi(format!(
                    "could not connect to {url}: {error}. Inspect {}.",
                    log_path.display()
                )));
            }
            Err(_) => {
                let _ = child.kill().await;
                return Err(PlayerError::SoloistApi(format!(
                    "timed out connecting to {url}. Inspect {}.",
                    log_path.display()
                )));
            }
        };

        let mut backend = Self {
            _child: child,
            socket,
            config,
            log_path,
            expires_at_unix_secs: None,
            current_uri: None,
            expected_next_uri: None,
            next_ready: false,
            needs_restart: false,
            cli_prepared: false,
        };
        // Do not activate the device or change shuffle/repeat here: while
        // another Spotify device (a phone) is active, those commands would act
        // on that device's playback. Explicit playback activates Soloist first.
        if let Err(error) = backend.wait_for_auth().await {
            let error = backend.explain_exit(error).await;
            backend.shutdown().await;
            return Err(error);
        }
        backend.expires_at_unix_secs = read_build_expiry(&backend.log_path);
        Ok(backend)
    }

    /// When this Soloist build stops working, if it logged its build date.
    pub fn expires_at_unix_secs(&self) -> Option<u64> {
        self.expires_at_unix_secs
    }

    /// The configuration this process was started with.
    pub fn config(&self) -> &SoloistConfig {
        &self.config
    }

    /// Stops the supervised process and waits until it has exited, so a new
    /// Soloist can immediately take over the same data directory.
    pub async fn shutdown(mut self) {
        let _ = self.socket.close(None).await;
        let _ = self._child.start_kill();
        match timeout(Duration::from_secs(5), self._child.wait()).await {
            Ok(_) => {}
            Err(_) => tracing::warn!("Spotify Soloist did not exit within five seconds"),
        }
    }

    /// Replaces a lost-connection error when Soloist stopped because its build
    /// expired. The socket closes slightly before the process has exited.
    async fn explain_exit(&mut self, error: PlayerError) -> PlayerError {
        if !matches!(
            error,
            PlayerError::SoloistExited(_) | PlayerError::SoloistApi(_)
        ) {
            return error;
        }
        match timeout(Duration::from_millis(500), self._child.wait()).await {
            Ok(Ok(status)) if status.code() == Some(EXPIRED_EXIT_CODE) => {
                PlayerError::SoloistExpired
            }
            _ => error,
        }
    }

    async fn wait_for_auth(&mut self) -> AsyncResult<()> {
        let mut logged_in;
        let auth_deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = auth_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(PlayerError::SoloistApi(format!(
                    "timed out waiting for Soloist's auth_state event. Inspect {}.",
                    self.log_path.display()
                )));
            }
            let Some(event) =
                read_event_timeout(&mut self.socket, &self.log_path, remaining).await?
            else {
                return Err(PlayerError::SoloistApi(format!(
                    "timed out waiting for Soloist's auth_state event. Inspect {}.",
                    self.log_path.display()
                )));
            };
            match event_type(&event) {
                Some("auth_state") => {
                    logged_in = event_logged_in(&event);
                    break;
                }
                Some("error") => return Err(PlayerError::SoloistCommand(event_message(&event))),
                _ => {}
            }
        }

        // With a stored session, Soloist first emits auth_state(false) while it
        // restores the session, then auth_state(true) a moment later. Do not
        // mislead the user with a pairing warning during that short window.
        if !logged_in {
            let grace_deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let remaining = grace_deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let Some(event) =
                    read_event_timeout(&mut self.socket, &self.log_path, remaining).await?
                else {
                    break;
                };
                match event_type(&event) {
                    Some("auth_state") if event_logged_in(&event) => {
                        logged_in = true;
                        break;
                    }
                    Some("error") => {
                        return Err(PlayerError::SoloistCommand(event_message(&event)));
                    }
                    _ => {}
                }
            }
        }

        if !logged_in {
            tracing::warn!(
                device = %self.config.device_name,
                "Spotify Soloist is waiting for Spotify Connect pairing. Open a Spotify app on this network, select the '{}' device, start playback once, then return here.",
                self.config.device_name
            );
            let deadline = Instant::now() + self.config.pairing_timeout;
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(PlayerError::SoloistNotLoggedIn {
                        device: self.config.device_name.clone(),
                    });
                }
                let Some(event) =
                    read_event_timeout(&mut self.socket, &self.log_path, remaining).await?
                else {
                    return Err(PlayerError::SoloistNotLoggedIn {
                        device: self.config.device_name.clone(),
                    });
                };
                match event_type(&event) {
                    Some("auth_state") if event_logged_in(&event) => {
                        break;
                    }
                    Some("error") => {
                        return Err(PlayerError::SoloistCommand(event_message(&event)))
                    }
                    _ => {}
                }
            }
        }

        tracing::info!(device = %self.config.device_name, "Spotify Soloist session is logged in");
        Ok(())
    }

    async fn configure_explicit_queue(&mut self) -> AsyncResult<()> {
        for (command, name) in [
            (
                json!({"type": "command", "command": "activate"}),
                "activate",
            ),
            (
                json!({"type": "command", "command": "set_shuffle", "enabled": false}),
                "set_shuffle",
            ),
            (
                json!({"type": "command", "command": "set_repeat_track", "enabled": false}),
                "set_repeat_track",
            ),
            (
                json!({"type": "command", "command": "set_repeat_context", "enabled": false}),
                "set_repeat_context",
            ),
        ] {
            self.run_command(command, name).await?;
        }
        Ok(())
    }

    async fn run_command(&mut self, command: Value, name: &str) -> AsyncResult<()> {
        send_json(&mut self.socket, &command).await?;
        loop {
            let event = read_event(&mut self.socket, &self.log_path).await?;
            match event_type(&event) {
                Some("command_result") if event_command(&event) == Some(name) => return Ok(()),
                Some("error") => return Err(PlayerError::SoloistCommand(event_message(&event))),
                _ => {}
            }
        }
    }

    async fn send_command(&mut self, command: Value) -> AsyncResult<()> {
        send_json(&mut self.socket, &command).await
    }

    /// Waits for and parses the next Soloist WebSocket event.
    pub async fn next_event(&mut self) -> AsyncResult<SoloistEvent> {
        match read_event(&mut self.socket, &self.log_path).await {
            Ok(event) => Ok(parse_event(&event)),
            Err(error) => Err(self.explain_exit(error).await),
        }
    }

    /// Starts a specific track URI (replacing Soloist's current context/queue).
    pub async fn play_uri(&mut self, uri: &str) -> AsyncResult<()> {
        self.send_command(json!({"type": "command", "command": "play", "uri": uri}))
            .await
    }

    /// Resumes the current Spotify playback without replacing its context.
    pub async fn resume(&mut self) -> AsyncResult<()> {
        self.send_command(json!({"type": "command", "command": "play"}))
            .await
    }

    /// Pauses playback.
    pub async fn pause(&mut self) -> AsyncResult<()> {
        self.send_command(json!({"type": "command", "command": "pause"}))
            .await
    }

    /// Sets Soloist's output volume (clamped to 0-100).
    pub async fn set_volume(&mut self, volume: u8) -> AsyncResult<()> {
        self.send_command(json!({
            "type": "command",
            "command": "set_volume",
            "volume": volume.min(100)
        }))
        .await
    }

    /// Seeks the current playback position.
    pub async fn seek(&mut self, position_ms: u64) -> AsyncResult<()> {
        self.send_command(json!({
            "type": "command",
            "command": "seek",
            "position_ms": position_ms
        }))
        .await
    }

    /// Appends a track URI to Soloist's explicit queue.
    pub async fn add_to_queue(&mut self, uri: &str) -> AsyncResult<()> {
        self.send_command(json!({
            "type": "command",
            "command": "add_to_queue",
            "uri": uri
        }))
        .await
    }

    /// Makes Soloist the active Spotify Connect playback device.
    pub async fn activate(&mut self) -> AsyncResult<()> {
        self.send_command(json!({"type": "command", "command": "activate"}))
            .await
    }

    /// Requests a full `playback_state` snapshot. The reply arrives via [`next_event`](Self::next_event).
    pub async fn request_state(&mut self) -> AsyncResult<()> {
        self.send_command(json!({"type": "command", "command": "get_state"}))
            .await
    }

    /// Requests Spotify's upcoming queue. The reply arrives as `queue_changed`.
    pub async fn request_queue(&mut self) -> AsyncResult<()> {
        self.send_command(json!({"type": "command", "command": "get_queue"}))
            .await
    }

    /// Disables shuffle and repeat without waiting for the replies, so only
    /// the explicitly queued lookahead follows the current track.
    pub async fn apply_explicit_options(&mut self) -> AsyncResult<()> {
        for command in [
            json!({"type": "command", "command": "set_shuffle", "enabled": false}),
            json!({"type": "command", "command": "set_repeat_track", "enabled": false}),
            json!({"type": "command", "command": "set_repeat_context", "enabled": false}),
        ] {
            self.send_command(command).await?;
        }
        Ok(())
    }

    /// Restarts the supervised Soloist process with the same stored session and configuration.
    pub async fn restart(&mut self) -> AsyncResult<()> {
        let config = self.config.clone();
        // Soloist's session can be left idle/inactive after a URI it cannot
        // play. Start a fresh supervised process with the same stored session
        // before trying the next track.
        let _ = self._child.kill().await;
        let _ = self._child.wait().await;
        let fresh = Self::connect(config).await?;
        *self = fresh;
        Ok(())
    }

    async fn wait_for_track_start(&mut self, uri: &str) -> AsyncResult<bool> {
        let timeout_duration = self.config.start_timeout;
        let log_path = self.log_path.clone();
        let socket = &mut self.socket;
        let started = timeout(timeout_duration, async {
            loop {
                let event = read_event(socket, &log_path).await?;
                match event_type(&event) {
                    Some("track_changed") if entity_uri(&event) == Some(uri) => return Ok(true),
                    Some("error") => {
                        tracing::warn!(
                            uri = %uri,
                            error = %event_message(&event),
                            "Spotify Soloist could not start this track; treating it as unavailable"
                        );
                        return Ok(false);
                    }
                    _ => {}
                }
            }
        })
        .await;

        let did_start = match started {
            Ok(result) => result?,
            Err(_) => {
                // Soloist accepts an unplayable URI with command_result and
                // then emits no track_changed at all. It stays idle. Treat a
                // start timeout as an unavailable track, not a fatal error, so
                // the queue can skip it and keep playing.
                tracing::warn!(
                    uri = %uri,
                    timeout_seconds = timeout_duration.as_secs(),
                    log = %self.log_path.display(),
                    "Spotify Soloist did not start this track; treating it as unavailable"
                );
                false
            }
        };
        if did_start {
            self.current_uri = Some(uri.to_owned());
        } else {
            self.needs_restart = true;
        }
        Ok(did_start)
    }

    async fn wait_for_track_end(&mut self) -> AsyncResult<PlaybackOutcome> {
        loop {
            let event = read_event(&mut self.socket, &self.log_path).await?;
            match event_type(&event) {
                Some("track_changed") => {
                    let new_uri = entity_uri(&event).map(str::to_owned);
                    let expected = self.expected_next_uri.take();
                    self.next_ready =
                        expected.is_some() && expected.as_deref() == new_uri.as_deref();
                    self.current_uri = new_uri;
                    return Ok(PlaybackOutcome::Finished);
                }
                Some("playback_changed") if event_status(&event) == Some("idle") => {
                    self.current_uri = None;
                    self.expected_next_uri = None;
                    self.next_ready = false;
                    return Ok(PlaybackOutcome::Finished);
                }
                Some("playback_state") if event_status(&event) == Some("idle") => {
                    self.current_uri = None;
                    self.expected_next_uri = None;
                    self.next_ready = false;
                    return Ok(PlaybackOutcome::Finished);
                }
                Some("error") => {
                    tracing::warn!(
                        error = %event_message(&event),
                        "Spotify Soloist reported an error while playing; treating this track as unavailable"
                    );
                    self.current_uri = None;
                    self.expected_next_uri = None;
                    self.next_ready = false;
                    self.needs_restart = true;
                    return Ok(PlaybackOutcome::Unavailable);
                }
                _ => {}
            }
        }
    }
}

#[async_trait::async_trait]
impl PlaybackBackend for SoloistBackend {
    async fn start_track(
        &mut self,
        track: &PlaylistTrack,
        next: Option<&PlaylistTrack>,
    ) -> Result<StartResult, PlayerError> {
        if self.needs_restart {
            self.restart().await?;
        }
        if !self.cli_prepared {
            // The CLI owns playback outright: take the active device and
            // configure explicit queue control once per Soloist process.
            self.configure_explicit_queue().await?;
            self.cli_prepared = true;
        }
        let already_started =
            self.next_ready && self.current_uri.as_deref() == Some(track.uri.as_str());
        self.next_ready = false;

        if !already_started {
            self.send_command(json!({
                "type": "command",
                "command": "play",
                "uri": track.uri
            }))
            .await?;
            if !self.wait_for_track_start(&track.uri).await? {
                return Ok(StartResult::Unavailable);
            }
        }

        self.expected_next_uri = next.map(|next_track| next_track.uri.clone());
        if let Some(next_track) = next {
            self.send_command(json!({
                "type": "command",
                "command": "add_to_queue",
                "uri": next_track.uri
            }))
            .await?;
        }

        Ok(StartResult::Started)
    }

    async fn wait_for_track_end(&mut self) -> Result<PlaybackOutcome, PlayerError> {
        match SoloistBackend::wait_for_track_end(self).await {
            Ok(outcome) => Ok(outcome),
            Err(error) => Err(self.explain_exit(error).await),
        }
    }

    async fn pause_playback(&mut self) -> Result<(), PlayerError> {
        self.send_command(json!({"type": "command", "command": "pause"}))
            .await
    }
}

#[cfg(windows)]
mod process_job {
    use std::sync::OnceLock;

    use tokio::process::Child;
    use windows::Win32::{
        Foundation::HANDLE,
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
    };

    /// The kill-on-close job handle, stored as an integer because raw handles
    /// are not `Send`. It is intentionally never closed: Windows closes it
    /// when this process exits, which terminates every assigned Soloist.
    static JOB: OnceLock<Option<isize>> = OnceLock::new();

    fn job() -> Option<HANDLE> {
        let raw = JOB.get_or_init(|| unsafe {
            // SAFETY: creates a process-lifetime kill-on-close job object.
            let job = CreateJobObjectW(None, None).ok()?;
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .ok()?;
            Some(job.0 as isize)
        });
        raw.map(|raw| HANDLE(raw as *mut _))
    }

    /// Places a freshly spawned Soloist in the kill-on-close job.
    pub(super) fn assign(child: &Child) {
        let Some(process) = child.raw_handle() else {
            return;
        };
        let Some(job) = job() else {
            tracing::warn!("Could not create the Soloist process job");
            return;
        };
        // SAFETY: `process` is the live Soloist child handle; `job` is the
        // process-lifetime kill-on-close job created above.
        if let Err(error) = unsafe { AssignProcessToJobObject(job, HANDLE(process as *mut _)) } {
            tracing::warn!(%error, "Could not tie Spotify Soloist to OxyTune's lifetime");
        }
    }
}

/// The warning to show while a build is in its last days, or `None`.
pub fn expiry_warning(expires_at_unix_secs: u64, now_unix_secs: u64) -> Option<String> {
    let left = expires_at_unix_secs.checked_sub(now_unix_secs)?;
    if left == 0 || left > EXPIRY_WARNING_SECS {
        return None;
    }
    let when = match left.div_ceil(DAY_SECS) {
        1 => "within a day".to_owned(),
        days => format!("in {days} days"),
    };
    Some(format!(
        "Spotify Soloist expires {when}. To keep playing, {SOLOIST_RENEWAL_STEP}, then restart OxyTune."
    ))
}

/// Reads the build date from the first line of Soloist's log, for example
/// `... soloist 2.1.1.5 build 1797962514 (20261222) ...`.
fn read_build_expiry(log_path: &Path) -> Option<u64> {
    let mut head = Vec::new();
    fs::File::open(log_path)
        .ok()?
        .take(4096)
        .read_to_end(&mut head)
        .ok()?;
    parse_build_expiry(&String::from_utf8_lossy(&head))
}

fn parse_build_expiry(log: &str) -> Option<u64> {
    let line = log.lines().find(|line| line.contains("soloist "))?;
    let (_, build) = line.split_once(" build ")?;
    let build: u64 = build.split_whitespace().next()?.parse().ok()?;
    build.checked_add(BUILD_LIFETIME_SECS)
}

fn read_endpoint(data_dir: &Path) -> Option<(String, u16)> {
    let addr = fs::read_to_string(data_dir.join("ws.addr")).ok()?;
    let port = fs::read_to_string(data_dir.join("ws.port")).ok()?;
    let addr = addr.trim().to_owned();
    let port = port.trim().parse::<u16>().ok()?;
    let ip = addr.parse::<IpAddr>().ok()?;
    if !ip.is_loopback() || port == 0 {
        return None;
    }
    Some((addr, port))
}

async fn endpoint_is_reachable(addr: &str, port: u16) -> bool {
    // A live loopback listener completes the TCP handshake immediately. When
    // nothing listens, Windows can take about half a second to report the
    // refused connection, so a queued stale endpoint would otherwise delay
    // every launch. Bound only this liveness probe; 50 ms is ample for a local
    // socket and keeps startup fast after an interrupted Soloist process.
    matches!(
        timeout(Duration::from_millis(50), TcpStream::connect((addr, port))).await,
        Ok(Ok(_))
    )
}

async fn send_json(socket: &mut SoloistSocket, value: &Value) -> AsyncResult<()> {
    let text = serde_json::to_string(value)
        .map_err(|error| PlayerError::SoloistApi(format!("could not encode command: {error}")))?;
    socket
        .send(Message::Text(text.into()))
        .await
        .map_err(|error| PlayerError::SoloistApi(format!("could not send command: {error}")))
}

async fn read_event(socket: &mut SoloistSocket, log_path: &Path) -> AsyncResult<Value> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                return serde_json::from_str(text.as_str()).map_err(|error| {
                    PlayerError::SoloistApi(format!("invalid JSON event from Soloist: {error}"))
                });
            }
            Some(Ok(Message::Close(_))) | None => {
                return Err(PlayerError::SoloistExited(format!(
                    "The local WebSocket closed. Inspect {} for the Soloist log.",
                    log_path.display()
                )));
            }
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                return Err(PlayerError::SoloistApi(format!(
                    "WebSocket read failed: {error}"
                )));
            }
        }
    }
}

async fn read_event_timeout(
    socket: &mut SoloistSocket,
    log_path: &Path,
    duration: Duration,
) -> AsyncResult<Option<Value>> {
    match timeout(duration, read_event(socket, log_path)).await {
        Ok(result) => result.map(Some),
        Err(_) => Ok(None),
    }
}

fn event_type(event: &Value) -> Option<&str> {
    event.get("type").and_then(Value::as_str)
}

fn event_command(event: &Value) -> Option<&str> {
    event.get("command").and_then(Value::as_str)
}

fn event_status(event: &Value) -> Option<&str> {
    event.get("status").and_then(Value::as_str)
}

fn event_message(event: &Value) -> String {
    event
        .get("message")
        .and_then(Value::as_str)
        .filter(|message| !message.is_empty())
        .unwrap_or("unknown Spotify Soloist error")
        .to_owned()
}

fn event_logged_in(event: &Value) -> bool {
    event
        .get("logged_in")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn entity_uri(event: &Value) -> Option<&str> {
    event
        .get("item")?
        .get("uri")?
        .as_str()
        .filter(|uri| !uri.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn default_config_is_looped_and_uses_oxytune_device_name() {
        let config = SoloistConfig::new("soloist.exe", "data", "cache");
        assert_eq!(config.device_name, "OxyTune");
        assert_eq!(config.startup_timeout, Duration::from_secs(15));
        assert_eq!(config.pairing_timeout, Duration::from_secs(300));
        assert_eq!(config.start_timeout, Duration::from_secs(10));
    }

    #[test]
    fn endpoint_reader_accepts_only_a_nonzero_loopback_port() {
        let temp = tempdir().unwrap();
        fs::write(temp.path().join("ws.addr"), "127.0.0.1\n").unwrap();
        fs::write(temp.path().join("ws.port"), "54843\n").unwrap();
        assert_eq!(
            read_endpoint(temp.path()),
            Some(("127.0.0.1".to_owned(), 54843))
        );

        fs::write(temp.path().join("ws.addr"), "0.0.0.0\n").unwrap();
        assert_eq!(read_endpoint(temp.path()), None);
        fs::write(temp.path().join("ws.addr"), "127.0.0.1\n").unwrap();
        fs::write(temp.path().join("ws.port"), "0\n").unwrap();
        assert_eq!(read_endpoint(temp.path()), None);
    }

    #[test]
    fn soloist_event_helpers_read_the_documented_fields() {
        let track_changed = json!({
            "type": "track_changed",
            "item": {"uri": "spotify:track:abc", "entity_type": "track"}
        });
        assert_eq!(event_type(&track_changed), Some("track_changed"));
        assert_eq!(entity_uri(&track_changed), Some("spotify:track:abc"));

        let auth = json!({"type": "auth_state", "logged_in": true});
        assert!(event_logged_in(&auth));
        let error = json!({"type": "error", "message": "not available"});
        assert_eq!(event_message(&error), "not available");
    }

    #[test]
    fn typed_events_preserve_control_ui_fields() {
        let playback = json!({
            "type": "playback_state",
            "status": "playing",
            "item": {"uri": "spotify:track:abc", "entity_type": "track"},
            "position": {"position_ms": 45000, "timestamp_ms": 1747654321000_u64, "speed": 1.0},
            "volume": 65,
            "audio_quality": {"tier": "lossless", "source_bit_depth": 16},
            "is_active": true
        });
        assert_eq!(
            parse_event(&playback),
            SoloistEvent::PlaybackState {
                status: "playing".to_owned(),
                uri: Some("spotify:track:abc".to_owned()),
                item: Some(SoloistItem {
                    uri: "spotify:track:abc".to_owned(),
                    ..SoloistItem::default()
                }),
                position: PlaybackPosition {
                    position_ms: 45000,
                    timestamp_ms: 1747654321000,
                    speed: 1.0,
                },
                volume: Some(65),
                audio_quality: Some(AudioQualityReport {
                    tier: "lossless".to_owned(),
                    bit_depth: Some(16),
                }),
                is_active: true,
                options: PlaybackOptions::default(),
            }
        );

        let position = json!({
            "type": "position_sync",
            "position": {"position_ms": 45000, "timestamp_ms": 1747654321000_u64, "speed": 0.0}
        });
        assert_eq!(
            parse_event(&position),
            SoloistEvent::PositionSync(PlaybackPosition {
                position_ms: 45000,
                timestamp_ms: 1747654321000,
                speed: 0.0,
            })
        );
        assert_eq!(
            parse_event(&json!({"type": "volume_changed", "volume": 42})),
            SoloistEvent::VolumeChanged { volume: Some(42) }
        );
        assert_eq!(
            parse_event(&json!({"type": "device_changed", "is_active": false})),
            SoloistEvent::DeviceChanged {
                is_active: Some(false)
            }
        );
        assert_eq!(
            parse_event(&json!({"type": "command_result", "command": "seek"})),
            SoloistEvent::CommandResult {
                command: "seek".to_owned()
            }
        );
    }
    #[test]
    fn item_metadata_and_queue_sources_are_parsed() {
        let item = json!({
            "uri": "spotify:track:xyz",
            "entity_type": "track",
            "decorations": {
                "identity": {"name": "Song"},
                "visual_identity": {"cover": [
                    {"url": "https://i.scdn.co/image/small", "size": "small"},
                    {"url": "https://i.scdn.co/image/large", "size": "large"},
                    {"url": "https://i.scdn.co/image/xlarge", "size": "xlarge"}
                ]}
            },
            "parent": {"entity": {"uri": "spotify:album:a", "decorations": {"identity": {"name": "Album"}}}},
            "creators": [
                {"entity": {"uri": "spotify:artist:1", "decorations": {"identity": {"name": "One"}}}},
                {"entity": {"uri": "spotify:artist:2", "decorations": {"identity": {"name": "Two"}}}}
            ],
            "playback": {"duration_ms": 123000}
        });
        let expected = SoloistItem {
            uri: "spotify:track:xyz".to_owned(),
            title: "Song".to_owned(),
            artists: vec!["One".to_owned(), "Two".to_owned()],
            album: "Album".to_owned(),
            cover_url: Some("https://i.scdn.co/image/xlarge".to_owned()),
            duration_ms: 123000,
        };
        assert_eq!(
            parse_event(&json!({"type": "track_changed", "item": item.clone()})),
            SoloistEvent::TrackChanged {
                uri: Some("spotify:track:xyz".to_owned()),
                item: Some(expected.clone()),
            }
        );

        let queue = parse_event(&json!({
            "type": "queue_changed",
            "previous": [],
            "upcoming": [
                {"uid": "q1", "source": "queue", "item": item},
                {"uid": "c1", "source": "context", "item": {"uri": "spotify:track:ctx"}},
                {"uid": "broken", "source": "queue"}
            ]
        }));
        let SoloistEvent::QueueChanged { upcoming } = queue else {
            panic!("expected a queue event");
        };
        assert_eq!(upcoming.len(), 2);
        assert!(upcoming[0].is_user_queued());
        assert_eq!(upcoming[0].item, expected);
        assert!(!upcoming[1].is_user_queued());
        assert_eq!(upcoming[1].item.uri, "spotify:track:ctx");
    }

    #[test]
    fn playback_options_detect_explicit_queue_control() {
        let SoloistEvent::PlaybackState { options, .. } = parse_event(&json!({
            "type": "playback_state",
            "status": "paused",
            "options": {"shuffle": false, "repeat": "context"}
        })) else {
            panic!("expected a playback state");
        };
        assert_eq!(options.shuffle, Some(false));
        assert!(!options.is_explicit());
        let explicit = PlaybackOptions {
            shuffle: Some(false),
            repeat: Some("off".to_owned()),
        };
        assert!(explicit.is_explicit());
        assert!(!PlaybackOptions::default().is_explicit());
    }

    #[test]
    fn only_the_process_identity_decides_soloist_reuse() {
        let base = SoloistConfig::new("soloist.exe", "data", "cache");
        let mut louder = base.clone();
        louder.initial_volume = Some(80);
        assert!(base.same_process(&louder));
        let mut finer = base.clone();
        finer.audio_quality = Some(AudioQuality::Lossless);
        assert!(!base.same_process(&finer));
        let moved = SoloistConfig::new("soloist.exe", "other-data", "cache");
        assert!(!base.same_process(&moved));
        let renamed = SoloistConfig::new("other\\soloist.exe", "data", "cache");
        assert!(!base.same_process(&renamed));
    }

    #[test]
    fn build_expiry_is_read_from_the_startup_log() {
        let log = "2026-01-01 10:00:00.000: soloist 1.2.3.4 build 1700000000 (20231114) (gabc) (linux/x86_64)\nmore";
        assert_eq!(parse_build_expiry(log), Some(1_700_000_000 + 90 * DAY_SECS));
        assert_eq!(parse_build_expiry("soloist 9 (new format)"), None);
        assert_eq!(parse_build_expiry("soloist 9 build next (x)"), None);
        assert_eq!(parse_build_expiry(""), None);
    }

    #[test]
    fn expiry_warning_covers_only_the_last_week() {
        let expiry = 1_700_000_000;
        assert_eq!(expiry_warning(expiry, expiry - 7 * DAY_SECS - 1), None);
        assert_eq!(expiry_warning(expiry, expiry), None);
        assert_eq!(expiry_warning(expiry, expiry + 1), None);
        let text = |left| expiry_warning(expiry, expiry - left).unwrap();
        assert!(text(7 * DAY_SECS).contains("in 7 days"));
        assert!(text(DAY_SECS + 1).contains("in 2 days"));
        assert!(text(DAY_SECS).contains("within a day"));
        assert!(text(60).contains("--renew-soloist"));
    }

    /// A stand-in for Soloist: a shell script that runs `body`.
    #[cfg(unix)]
    fn fake_soloist(root: &Path, body: &str) -> SoloistConfig {
        use std::os::unix::fs::PermissionsExt;

        let executable = root.join("soloist");
        fs::write(&executable, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        SoloistConfig::new(executable, root.join("data"), root.join("cache"))
    }

    // One test, run in sequence: writing a script while another test starts a
    // process can fail with "text file busy".
    #[cfg(unix)]
    #[tokio::test]
    async fn exit_code_10_is_reported_as_an_expired_build() {
        let temp = tempfile::tempdir().unwrap();

        let error = SoloistBackend::connect(fake_soloist(temp.path(), "exit 10"))
            .await
            .err()
            .expect("an expired build cannot connect");
        assert!(matches!(error, PlayerError::SoloistExpired), "{error}");
        let message = error.to_string();
        assert!(message.contains("expired"), "{message}");
        assert!(message.contains("--renew-soloist"), "{message}");

        let error = SoloistBackend::connect(fake_soloist(temp.path(), "exit 1"))
            .await
            .err()
            .expect("a failing build cannot connect");
        assert!(matches!(error, PlayerError::SoloistStart(_)), "{error}");

        // A build that expires while it is running closes its WebSocket.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = fake_soloist(
            temp.path(),
            &format!(
                "echo 'soloist 1.2.3.4 build 1700000000 (20231114)'\nprintf 127.0.0.1 > '{data}/ws.addr'\nprintf {port} > '{data}/ws.port'\nwhile [ ! -e '{data}/stop' ]; do sleep 0.02; done\nexit 10",
                data = temp.path().join("data").display()
            ),
        );
        let stop = config.data_dir.join("stop");
        let server = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let auth = json!({"type": "auth_state", "logged_in": true, "is_active": false});
            socket
                .send(Message::Text(auth.to_string().into()))
                .await
                .unwrap();
            socket
        };
        let (backend, socket) = tokio::join!(SoloistBackend::connect(config), server);
        let mut backend = backend.unwrap();
        assert_eq!(
            backend.expires_at_unix_secs(),
            Some(1_700_000_000 + BUILD_LIFETIME_SECS)
        );
        drop(socket);
        fs::write(stop, "").unwrap();
        let error = backend.next_event().await.unwrap_err();
        assert!(matches!(error, PlayerError::SoloistExpired), "{error}");
    }
}
