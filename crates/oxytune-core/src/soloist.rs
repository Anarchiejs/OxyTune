//! Official Spotify Soloist playback backend.
//!
//! Spotify Soloist is a separately distributed headless player from Spotify.
//! OxyTune supervises it as a child process, talks to its loopback-only
//! WebSocket API, enforces OxyTune's shuffled order, and preloads the lookahead
//! track into Soloist's queue so tracks follow without Soloist autoplay.

use std::{
    fs,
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
    player::{PlaybackBackend, PlaybackOutcome, PlayerError, StartResult},
    playlist::PlaylistTrack,
};

type SoloistSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type AsyncResult<T> = std::result::Result<T, PlayerError>;

const DEFAULT_DEVICE_NAME: &str = "OxyTune";
const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_PAIRING_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(10);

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
        }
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
        /// Position anchor.
        position: PlaybackPosition,
        /// Volume percentage, when supplied.
        volume: Option<u8>,
        /// Whether Soloist is the active Connect device.
        is_active: bool,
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
            position: parse_position(event),
            volume: event_volume(event),
            is_active: event
                .get("is_active")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        },
        "playback_changed" => SoloistEvent::PlaybackChanged {
            status: event_status(event).unwrap_or("").to_owned(),
        },
        "track_changed" => SoloistEvent::TrackChanged {
            uri: entity_uri(event).map(str::to_owned),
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
    current_uri: Option<String>,
    expected_next_uri: Option<String>,
    next_ready: bool,
    needs_restart: bool,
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
            .arg("--ws")
            .arg("127.0.0.1:0")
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

        let started = Instant::now();
        let (addr, port) = loop {
            if let Some(status) = child.try_wait().map_err(|error| {
                PlayerError::SoloistStart(format!("could not query Soloist status: {error}"))
            })? {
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
                return Err(PlayerError::SoloistApi(format!(
                    "could not connect to {url}: {error}. Inspect {}.",
                    log_path.display()
                )))
            }
            Err(_) => {
                return Err(PlayerError::SoloistApi(format!(
                    "timed out connecting to {url}. Inspect {}.",
                    log_path.display()
                )))
            }
        };

        let mut backend = Self {
            _child: child,
            socket,
            config,
            log_path,
            current_uri: None,
            expected_next_uri: None,
            next_ready: false,
            needs_restart: false,
        };
        backend.wait_for_auth().await?;
        backend.configure_explicit_queue().await?;
        Ok(backend)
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
        let event = read_event(&mut self.socket, &self.log_path).await?;
        Ok(parse_event(&event))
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
        SoloistBackend::wait_for_track_end(self).await
    }

    async fn pause_playback(&mut self) -> Result<(), PlayerError> {
        self.send_command(json!({"type": "command", "command": "pause"}))
            .await
    }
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
            "is_active": true
        });
        assert_eq!(
            parse_event(&playback),
            SoloistEvent::PlaybackState {
                status: "playing".to_owned(),
                uri: Some("spotify:track:abc".to_owned()),
                position: PlaybackPosition {
                    position_ms: 45000,
                    timestamp_ms: 1747654321000,
                    speed: 1.0,
                },
                volume: Some(65),
                is_active: true,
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
}
