//! Controllable background playback engine used by the desktop application.
//!
//! Unlike the automatic one-way runtime used by the CLI prototype, this engine
//! keeps the latest player state for `get_state`, accepts control commands
//! from the UI/tray, follows Soloist events continuously, and merges playlist
//! changes into the remaining queue without disturbing the current track.

use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rand::{rngs::StdRng, SeedableRng};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{sleep_until, Instant},
};

use crate::{
    auth::Authenticator,
    player::sync_error_stops_polling,
    playlist::PlaylistTrack,
    queue::{QueueSyncReport, QueuedTrack, ShuffledQueue},
    soloist::{PlaybackPosition, SoloistBackend, SoloistConfig, SoloistEvent},
    sync::{PlaylistChangeSource, PlaylistSync},
};

/// Track metadata sent to the front end and used for cover-art lookup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    /// Spotify track ID.
    pub id: String,
    /// Canonical `spotify:track:` URI.
    pub uri: String,
    /// Track title.
    pub title: String,
    /// Artist names.
    pub artists: Vec<String>,
    /// Album name.
    pub album: String,
    /// Largest available cover URL.
    pub cover_url: Option<String>,
    /// Track duration in milliseconds.
    pub duration_ms: u64,
}

impl From<&PlaylistTrack> for NowPlaying {
    fn from(track: &PlaylistTrack) -> Self {
        Self {
            id: track.id.clone(),
            uri: track.uri.clone(),
            title: track.title.clone(),
            artists: track.artists.clone(),
            album: track.album.clone(),
            cover_url: track.cover_url.clone(),
            duration_ms: track.duration_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{pending_start_matches, EngineHandle, EngineInit};
    use crate::{
        auth::{AuthConfig, Authenticator},
        soloist::SoloistConfig,
    };

    #[test]
    fn playback_state_confirms_start_only_for_the_requested_uri() {
        assert!(pending_start_matches(
            Some("spotify:track:abc"),
            Some("spotify:track:abc")
        ));
        assert!(!pending_start_matches(
            Some("spotify:track:abc"),
            Some("spotify:track:def")
        ));
        assert!(!pending_start_matches(Some("spotify:track:abc"), None));
        assert!(!pending_start_matches(None, Some("spotify:track:abc")));
        assert!(!pending_start_matches(None, None));
    }

    #[tokio::test]
    async fn empty_playlist_enters_setup_without_starting_soloist() {
        let dir = std::env::temp_dir().join(format!("oxytune-engine-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let auth = Authenticator::new(AuthConfig::new(
            "preview-client",
            "http://127.0.0.1:8888/callback",
            dir.join("token.json"),
        ))
        .unwrap();
        let init = EngineInit {
            authenticator: auth,
            soloist: SoloistConfig::new(
                dir.join("soloist.exe"),
                dir.join("soloist-data"),
                dir.join("soloist-cache"),
            ),
            playlist: String::new(),
            poll_interval: std::time::Duration::from_secs(90),
            resume_on_launch: true,
            remember_volume: true,
            state_path: dir.join("playback-state.json"),
            shuffle_enabled: true,
        };
        let handle = EngineHandle::spawn(init);
        let mut entered_setup = false;
        for _ in 0..100 {
            if handle.snapshot().status == "setup" {
                entered_setup = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(entered_setup, "engine should enter the setup state");
        assert!(handle.snapshot().track.is_none());
        assert!(handle.play_pause().await.is_err());
        handle.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The active sleep timer, represented without per-second backend wakeups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SleepTimerStatus {
    /// Pause at this Unix wall-clock time in milliseconds.
    Duration {
        #[serde(rename = "endsAtUnixMs")]
        ends_at_unix_ms: u64,
    },
    /// Pause after this many track boundaries (including the current track).
    Tracks { remaining: u32 },
}

/// Serialized state returned by the `get_state` command and emitted to windows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    /// `starting`, `setup`, `paused`, `buffering`, `playing`, or `error`.
    pub status: String,
    /// Fatal startup/backend error shown by the interface, if any.
    pub error: Option<String>,
    /// Current shuffled track (also present while paused at startup).
    pub track: Option<NowPlaying>,
    /// Last known playback position in milliseconds.
    pub position_ms: u64,
    /// Soloist's server wall-clock timestamp for `position_ms` (Unix ms).
    pub position_timestamp_ms: u64,
    /// Position speed multiplier: 1 while playing, 0 while paused/buffering.
    pub speed: f64,
    /// Volume percentage, 0-100.
    pub volume: u8,
    /// Whether Soloist is currently the active Spotify Connect device.
    pub is_active: bool,
    /// Whether `previous` has an earlier track.
    pub has_previous: bool,
    /// Number of playlist entries in the current listing.
    pub queue_len: usize,
    /// One-based current shuffle cycle.
    pub cycle: u64,
    /// One-based position within the active cycle.
    pub cycle_position: usize,
    /// Scheduled length of the active cycle.
    pub cycle_length: usize,
    /// Whether live playlist snapshot polling is still active.
    pub sync_enabled: bool,
    /// Whether upcoming playback uses shuffled cycles or playlist order.
    pub shuffle_enabled: bool,
    /// Active sleep timer (duration deadline or remaining track boundaries).
    pub sleep_timer: Option<SleepTimerStatus>,
}

impl PlayerState {
    fn starting() -> Self {
        Self {
            status: "starting".to_owned(),
            error: None,
            track: None,
            position_ms: 0,
            position_timestamp_ms: 0,
            speed: 0.0,
            volume: 40,
            is_active: false,
            has_previous: false,
            queue_len: 0,
            cycle: 0,
            cycle_position: 0,
            cycle_length: 0,
            sync_enabled: true,
            shuffle_enabled: true,
            sleep_timer: None,
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self {
            status: "error".to_owned(),
            error: Some(message.into()),
            speed: 0.0,
            ..Self::starting()
        }
    }

    /// Connected settings exist, but the owner still has to choose a playlist.
    fn setup() -> Self {
        Self {
            status: "setup".to_owned(),
            ..Self::starting()
        }
    }
}

/// Everything the engine needs to initialize from application configuration.
#[derive(Clone)]
pub struct EngineInit {
    /// Web API authorization/token cache and lazy Soloist authorization.
    pub authenticator: Authenticator,
    /// Official Soloist binary and persistent/cache directories.
    pub soloist: SoloistConfig,
    /// Playlist ID, URI, or URL to keep in sync.
    pub playlist: String,
    /// Snapshot polling interval while a track is playing.
    pub poll_interval: Duration,
    /// Resume the saved playing track/position on this initialization.
    ///
    /// The desktop startup sets this from the user's "Resume playback on
    /// launch" setting. A settings-driven engine reconfigure sets it to false
    /// so reloading a playlist does not unexpectedly auto-play.
    pub resume_on_launch: bool,
    /// Remember and restore output volume through `state_path`.
    pub remember_volume: bool,
    /// JSON file used for the small last-playback/volume session state.
    pub state_path: PathBuf,
    /// Shuffle upcoming playback (`false` follows playlist order).
    pub shuffle_enabled: bool,
}

enum EngineCommand {
    PlayPause(oneshot::Sender<Result<(), String>>),
    Next(oneshot::Sender<Result<(), String>>),
    Previous(oneshot::Sender<Result<(), String>>),
    SetVolume(u8, oneshot::Sender<Result<(), String>>),
    Seek(u64, oneshot::Sender<Result<(), String>>),
    SetShuffle(bool, oneshot::Sender<Result<(), String>>),
    GetUpNext(oneshot::Sender<Result<Vec<NowPlaying>, String>>),
    GetPlaylistTracks(oneshot::Sender<Result<Vec<NowPlaying>, String>>),
    MoveUpcoming(
        usize,
        usize,
        oneshot::Sender<Result<Vec<NowPlaying>, String>>,
    ),
    PlayUpcoming(usize, oneshot::Sender<Result<Vec<NowPlaying>, String>>),
    MakeUpcomingNext(String, oneshot::Sender<Result<Vec<NowPlaying>, String>>),
    PlayPlaylistTrack(String, oneshot::Sender<Result<(), String>>),
    SetSleepDuration(u32, oneshot::Sender<Result<(), String>>),
    SetSleepTracks(u32, oneshot::Sender<Result<(), String>>),
    ClearSleepTimer(oneshot::Sender<Result<(), String>>),
    Retry(oneshot::Sender<Result<(), String>>),
    Reconfigure(Box<EngineInit>, oneshot::Sender<Result<(), String>>),
    Shutdown(oneshot::Sender<Result<(), String>>),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedPlaybackState {
    last_track_uri: Option<String>,
    position_ms: u64,
    was_playing: bool,
    volume: Option<u8>,
}

/// Cloneable handle used by Tauri commands, the tray, and the state bridge.
#[derive(Clone)]
pub struct EngineHandle {
    commands: mpsc::UnboundedSender<EngineCommand>,
    state: watch::Receiver<PlayerState>,
}

impl EngineHandle {
    /// Creates the shared state, spawns the actor, and returns immediately.
    ///
    /// Playlist loading and Soloist startup happen asynchronously in the
    /// background. Normal launch prepares the first shuffled track and waits
    /// paused; no window or front-end event loop is needed.
    pub fn spawn(init: EngineInit) -> Self {
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (state_tx, state_rx) = watch::channel(PlayerState::starting());
        let handle = Self {
            commands: command_tx,
            state: state_rx,
        };
        tokio::spawn(async move {
            engine_actor(init, command_rx, state_tx).await;
        });
        handle
    }

    /// Returns a snapshot of the latest player state.
    pub fn snapshot(&self) -> PlayerState {
        self.state.borrow().clone()
    }

    /// Subscribes to state changes (used by the Tauri event bridge).
    pub fn subscribe(&self) -> watch::Receiver<PlayerState> {
        self.state.clone()
    }

    async fn request<T, F>(&self, make_command: F) -> Result<T, String>
    where
        F: FnOnce(oneshot::Sender<Result<T, String>>) -> EngineCommand,
    {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.commands
            .send(make_command(reply_tx))
            .map_err(|_| "The OxyTune playback engine is not running.".to_owned())?;
        reply_rx
            .await
            .map_err(|_| "The OxyTune playback engine stopped before replying.".to_owned())?
    }

    /// Toggles between playing and paused (or starts the prepared track).
    pub async fn play_pause(&self) -> Result<(), String> {
        self.request(EngineCommand::PlayPause).await
    }

    /// Advances the reversible shuffle queue and starts the selected track.
    pub async fn next(&self) -> Result<(), String> {
        self.request(EngineCommand::Next).await
    }

    /// Goes back in the shuffle history (or restarts the current track at the start).
    pub async fn previous(&self) -> Result<(), String> {
        self.request(EngineCommand::Previous).await
    }

    /// Sets the output volume, clamped to 0-100.
    pub async fn set_volume(&self, volume: u8) -> Result<(), String> {
        self.request(|reply| EngineCommand::SetVolume(volume, reply))
            .await
    }

    /// Seeks to a position in milliseconds, clamped to the current track duration.
    pub async fn seek(&self, position_ms: u64) -> Result<(), String> {
        self.request(|reply| EngineCommand::Seek(position_ms, reply))
            .await
    }

    /// Switches between shuffled and playlist-order playback immediately,
    /// without stopping the current track.
    pub async fn set_shuffle(&self, enabled: bool) -> Result<(), String> {
        self.request(|reply| EngineCommand::SetShuffle(enabled, reply))
            .await
    }

    /// Returns the remaining future queue in its actual play order.
    pub async fn up_next(&self) -> Result<Vec<NowPlaying>, String> {
        self.request(EngineCommand::GetUpNext).await
    }

    /// Returns every playlist track (including the current one) in playlist order.
    pub async fn playlist_tracks(&self) -> Result<Vec<NowPlaying>, String> {
        self.request(EngineCommand::GetPlaylistTracks).await
    }

    /// Moves an upcoming entry and returns the refreshed future queue.
    pub async fn move_upcoming(&self, from: usize, to: usize) -> Result<Vec<NowPlaying>, String> {
        self.request(|reply| EngineCommand::MoveUpcoming(from, to, reply))
            .await
    }

    /// Plays an upcoming entry immediately and returns the refreshed queue.
    pub async fn play_upcoming(&self, index: usize) -> Result<Vec<NowPlaying>, String> {
        self.request(|reply| EngineCommand::PlayUpcoming(index, reply))
            .await
    }

    /// Moves/inserts a track at the front of the upcoming queue and returns it.
    pub async fn make_upcoming_next(&self, uri: &str) -> Result<Vec<NowPlaying>, String> {
        self.request(|reply| EngineCommand::MakeUpcomingNext(uri.to_owned(), reply))
            .await
    }

    /// Turns to a playlist track selected in search.
    pub async fn play_playlist_track(&self, uri: &str) -> Result<(), String> {
        self.request(|reply| EngineCommand::PlayPlaylistTrack(uri.to_owned(), reply))
            .await
    }

    /// Pauses after the given number of minutes (1-1440).
    pub async fn set_sleep_timer_duration(&self, minutes: u32) -> Result<(), String> {
        self.request(|reply| EngineCommand::SetSleepDuration(minutes, reply))
            .await
    }

    /// Pauses after the given number of track boundaries (1-99).
    pub async fn set_sleep_timer_tracks(&self, tracks: u32) -> Result<(), String> {
        self.request(|reply| EngineCommand::SetSleepTracks(tracks, reply))
            .await
    }

    /// Cancels any active sleep timer.
    pub async fn clear_sleep_timer(&self) -> Result<(), String> {
        self.request(EngineCommand::ClearSleepTimer).await
    }

    /// Reinitializes the engine after a startup or backend error.
    pub async fn retry(&self) -> Result<(), String> {
        self.request(EngineCommand::Retry).await
    }

    /// Replaces the engine configuration and reinitializes the playlist/Soloist
    /// session in the same actor. Current playback is stopped first.
    pub async fn reconfigure(&self, init: EngineInit) -> Result<(), String> {
        self.request(|reply| EngineCommand::Reconfigure(Box::new(init), reply))
            .await
    }

    /// Stops playback, kills the supervised Soloist daemon, and ends the actor.
    pub async fn shutdown(&self) -> Result<(), String> {
        self.request(EngineCommand::Shutdown).await
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn read_saved_state(path: &std::path::Path) -> Option<SavedPlaybackState> {
    let bytes = fs::read(path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(saved) => Some(saved),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "Ignoring an invalid saved playback state");
            None
        }
    }
}

fn pending_start_matches(pending_uri: Option<&str>, state_uri: Option<&str>) -> bool {
    matches!((pending_uri, state_uri), (Some(pending), Some(current)) if pending == current)
}

async fn engine_actor(
    mut init: EngineInit,
    mut commands: mpsc::UnboundedReceiver<EngineCommand>,
    state_tx: watch::Sender<PlayerState>,
) {
    loop {
        if init.playlist.trim().is_empty() {
            state_tx.send_replace(PlayerState::setup());
            match wait_for_retry(&mut commands).await {
                RetryWait::Retry => continue,
                RetryWait::Reconfigure(next_init) => {
                    init = *next_init;
                    continue;
                }
                RetryWait::Shutdown => return,
            }
        }
        state_tx.send_replace(PlayerState::starting());
        match ConnectedEngine::initialize(&init, state_tx.clone()).await {
            Ok(mut engine) => match engine.run(&mut commands).await {
                SessionExit::Shutdown => return,
                SessionExit::Retry => continue,
                SessionExit::Reconfigure(next_init) => {
                    init = *next_init;
                    continue;
                }
                SessionExit::Fatal(message) => {
                    let mut state = engine.state.clone();
                    state.status = "error".to_owned();
                    state.error = Some(message);
                    state.speed = 0.0;
                    state_tx.send_replace(state);
                }
            },
            Err(message) => {
                state_tx.send_replace(PlayerState::error(message));
            }
        }

        match wait_for_retry(&mut commands).await {
            RetryWait::Retry => continue,
            RetryWait::Reconfigure(next_init) => {
                init = *next_init;
                continue;
            }
            RetryWait::Shutdown => return,
        }
    }
}

enum RetryWait {
    Retry,
    Reconfigure(Box<EngineInit>),
    Shutdown,
}

async fn wait_for_retry(commands: &mut mpsc::UnboundedReceiver<EngineCommand>) -> RetryWait {
    loop {
        match commands.recv().await {
            Some(EngineCommand::Retry(reply)) => {
                let _ = reply.send(Ok(()));
                return RetryWait::Retry;
            }
            Some(EngineCommand::Reconfigure(next_init, reply)) => {
                let _ = reply.send(Ok(()));
                return RetryWait::Reconfigure(next_init);
            }
            Some(EngineCommand::Shutdown(reply)) => {
                let _ = reply.send(Ok(()));
                return RetryWait::Shutdown;
            }
            Some(
                EngineCommand::PlayPause(reply)
                | EngineCommand::Next(reply)
                | EngineCommand::Previous(reply)
                | EngineCommand::SetVolume(_, reply)
                | EngineCommand::Seek(_, reply)
                | EngineCommand::SetShuffle(_, reply)
                | EngineCommand::PlayPlaylistTrack(_, reply)
                | EngineCommand::SetSleepDuration(_, reply)
                | EngineCommand::SetSleepTracks(_, reply)
                | EngineCommand::ClearSleepTimer(reply),
            ) => {
                let _ = reply.send(Err(
                    "The playback engine is not ready. Check the error message and press Retry."
                        .to_owned(),
                ));
            }
            Some(
                EngineCommand::GetUpNext(reply)
                | EngineCommand::GetPlaylistTracks(reply)
                | EngineCommand::MoveUpcoming(_, _, reply)
                | EngineCommand::PlayUpcoming(_, reply)
                | EngineCommand::MakeUpcomingNext(_, reply),
            ) => {
                let _ = reply.send(Err(
                    "The playback engine is not ready. Check the error message and press Retry."
                        .to_owned(),
                ));
            }
            None => return RetryWait::Shutdown,
        }
    }
}

enum SessionExit {
    Shutdown,
    Retry,
    Reconfigure(Box<EngineInit>),
    Fatal(String),
}

enum RunWake {
    Command(Option<EngineCommand>),
    Event(Result<SoloistEvent, crate::player::PlayerError>),
    Timer,
    SleepTimer,
}

struct ConnectedEngine {
    backend: SoloistBackend,
    queue: ShuffledQueue,
    rng: StdRng,
    sync: PlaylistSync,
    sync_stopped: bool,
    expected_next_uri: Option<String>,
    awaiting_start: Option<String>,
    soloist_uri: Option<String>,
    soloist_status: String,
    has_started_playback: bool,
    state: PlayerState,
    state_tx: watch::Sender<PlayerState>,
    state_path: PathBuf,
    remember_volume: bool,
    resume_after_start: Option<u64>,
    prepared_resume_position: u64,
    last_saved_at: Instant,
    last_saved_uri: Option<String>,
    last_saved_status: String,
    last_saved_volume: u8,
    sleep_timer: Option<SleepTimerStatus>,
    sleep_deadline: Option<Instant>,
    sleep_pause_pending: bool,
}

impl ConnectedEngine {
    async fn initialize(
        init: &EngineInit,
        state_tx: watch::Sender<PlayerState>,
    ) -> Result<Self, String> {
        let started = Instant::now();
        let saved = read_saved_state(&init.state_path);
        let starting_volume = if init.remember_volume {
            saved
                .as_ref()
                .and_then(|saved| saved.volume)
                .unwrap_or(40)
                .min(100)
        } else {
            40
        };

        // Playlist loading is network-bound while Soloist startup is mostly
        // process startup and Spotify Connect login. Run them together so the
        // engine is ready in max(playlist, Soloist) instead of their sum.
        // Soloist is silenced as soon as it connects, without waiting for the
        // playlist, so a restored session cannot keep playing during loading.
        let playlist_future = PlaylistSync::initialize(
            init.authenticator.clone(),
            &init.playlist,
            init.poll_interval,
        );
        let soloist_future = async {
            let mut backend = SoloistBackend::connect(init.soloist.clone())
                .await
                .map_err(|error| format!("Could not start Spotify Soloist: {error}"))?;
            // A restored Soloist session can resume its previous Spotify
            // playback. Stop that so OxyTune's prepared queue is the single
            // source of truth, then ask for active-device state and apply the
            // remembered volume.
            backend
                .pause()
                .await
                .map_err(|error| format!("Could not control Spotify Soloist: {error}"))?;
            backend
                .request_state()
                .await
                .map_err(|error| format!("Could not query Spotify Soloist: {error}"))?;
            backend
                .set_volume(starting_volume)
                .await
                .map_err(|error| format!("Could not set Spotify Soloist volume: {error}"))?;
            Ok::<SoloistBackend, String>(backend)
        };
        let (playlist_result, soloist_result) = tokio::join!(playlist_future, soloist_future);
        let (sync, loaded) =
            playlist_result.map_err(|error| format!("Could not load your playlist: {error}"))?;
        if loaded.tracks.is_empty() {
            return Err(format!(
                "Playlist {} contains no regular Spotify tracks to play.",
                loaded.playlist_id
            ));
        }
        let backend = soloist_result?;

        let mut rng = StdRng::from_entropy();
        let track_count = loaded.tracks.len();
        let mut queue =
            ShuffledQueue::new_with_shuffle(loaded.tracks, &mut rng, init.shuffle_enabled);
        let mut current = queue
            .next(&mut rng)
            .ok_or_else(|| "The playlist became empty before playback could start.".to_owned())?;
        let mut prepared_resume_position = 0_u64;
        let mut auto_play = false;
        let mut resumed_saved = false;
        if init.resume_on_launch {
            if let Some(saved) = &saved {
                if let Some(uri) = &saved.last_track_uri {
                    if queue.resume_at_uri(uri) {
                        current = queue.current().cloned().unwrap_or(current);
                        prepared_resume_position = saved.position_ms.min(current.track.duration_ms);
                        auto_play = saved.was_playing;
                        resumed_saved = true;
                    } else if saved.was_playing {
                        // The previously playing track was removed. Start a
                        // fresh shuffled queue instead.
                        auto_play = true;
                    }
                } else if saved.was_playing {
                    auto_play = true;
                }
            }
        }
        let mut state = PlayerState::starting();
        state.status = "paused".to_owned();
        state.error = None;
        state.track = Some(NowPlaying::from(&current.track));
        state.position_ms = prepared_resume_position;
        state.position_timestamp_ms = now_unix_ms();
        state.volume = starting_volume;
        state.has_previous = queue.can_go_previous();
        state.queue_len = queue.len();
        state.cycle = current.cycle;
        state.cycle_position = current.position_in_cycle + 1;
        state.cycle_length = current.cycle_len;
        state.sync_enabled = true;
        state.shuffle_enabled = queue.shuffle_enabled();
        state_tx.send_replace(state.clone());

        tracing::info!(
            playlist = %loaded.playlist_id,
            tracks = track_count,
            resumed_saved,
            auto_play,
            volume = starting_volume,
            startup_ms = started.elapsed().as_millis() as u64,
            "Desktop playback engine is ready"
        );

        let mut engine = Self {
            backend,
            queue,
            rng,
            sync,
            sync_stopped: false,
            expected_next_uri: None,
            awaiting_start: None,
            soloist_uri: None,
            soloist_status: String::new(),
            has_started_playback: false,
            state,
            state_tx,
            state_path: init.state_path.clone(),
            remember_volume: init.remember_volume,
            resume_after_start: None,
            prepared_resume_position,
            last_saved_at: Instant::now(),
            last_saved_uri: None,
            last_saved_status: String::new(),
            last_saved_volume: 0,
            sleep_timer: None,
            sleep_deadline: None,
            sleep_pause_pending: false,
        };
        if auto_play {
            let entry = engine
                .queue
                .current()
                .cloned()
                .ok_or_else(|| "The resumed track disappeared before playback.".to_owned())?;
            engine
                .start_entry_at(entry, prepared_resume_position)
                .await?;
        } else {
            engine.maybe_save_state(true);
        }
        Ok(engine)
    }

    async fn run(&mut self, commands: &mut mpsc::UnboundedReceiver<EngineCommand>) -> SessionExit {
        let poll_interval = self.sync.poll_interval();
        let mut next_poll = Instant::now() + poll_interval;
        loop {
            let sync_enabled = !self.sync_stopped;
            let sleep_deadline = self.sleep_deadline;
            let wake = {
                let backend = &mut self.backend;
                tokio::select! {
                    command = commands.recv() => RunWake::Command(command),
                    event = backend.next_event() => RunWake::Event(event),
                    _ = sleep_until(next_poll), if sync_enabled => RunWake::Timer,
                    _ = sleep_until(sleep_deadline.unwrap_or_else(Instant::now)), if sleep_deadline.is_some() => RunWake::SleepTimer,
                }
            };

            match wake {
                RunWake::Command(None) => return SessionExit::Shutdown,
                RunWake::Command(Some(command)) => match command {
                    EngineCommand::PlayPause(reply) => {
                        let _ = reply.send(self.handle_play_pause().await);
                    }
                    EngineCommand::Next(reply) => {
                        let _ = reply.send(self.handle_next().await);
                    }
                    EngineCommand::Previous(reply) => {
                        let _ = reply.send(self.handle_previous().await);
                    }
                    EngineCommand::SetVolume(volume, reply) => {
                        let _ = reply.send(self.handle_set_volume(volume).await);
                    }
                    EngineCommand::Seek(position_ms, reply) => {
                        let _ = reply.send(self.handle_seek(position_ms).await);
                    }
                    EngineCommand::SetShuffle(enabled, reply) => {
                        let _ = reply.send(self.handle_set_shuffle(enabled));
                    }
                    EngineCommand::GetUpNext(reply) => {
                        let _ = reply.send(Ok(self.up_next()));
                    }
                    EngineCommand::GetPlaylistTracks(reply) => {
                        let _ = reply.send(Ok(self.playlist_tracks()));
                    }
                    EngineCommand::MoveUpcoming(from, to, reply) => {
                        let result = if self.queue.move_upcoming(from, to) {
                            Ok(self.up_next())
                        } else {
                            Err("That queue move is no longer available.".to_owned())
                        };
                        let _ = reply.send(result);
                    }
                    EngineCommand::PlayUpcoming(index, reply) => {
                        let result = self.handle_play_upcoming(index).await;
                        let _ = reply.send(result.map(|()| self.up_next()));
                    }
                    EngineCommand::MakeUpcomingNext(uri, reply) => {
                        let result = if self.queue.make_upcoming_next(&uri) {
                            Ok(self.up_next())
                        } else {
                            Err("That track cannot be queued next right now.".to_owned())
                        };
                        let _ = reply.send(result);
                    }
                    EngineCommand::PlayPlaylistTrack(uri, reply) => {
                        let _ = reply.send(self.handle_play_playlist_track(&uri).await);
                    }
                    EngineCommand::SetSleepDuration(minutes, reply) => {
                        let _ = reply.send(self.handle_set_sleep_duration(minutes));
                    }
                    EngineCommand::SetSleepTracks(tracks, reply) => {
                        let _ = reply.send(self.handle_set_sleep_tracks(tracks));
                    }
                    EngineCommand::ClearSleepTimer(reply) => {
                        let _ = reply.send(self.handle_clear_sleep_timer());
                    }
                    EngineCommand::Retry(reply) => {
                        let _ = reply.send(Ok(()));
                        self.maybe_save_state(true);
                        let _ = self.backend.pause().await;
                        return SessionExit::Retry;
                    }
                    EngineCommand::Reconfigure(next_init, reply) => {
                        self.maybe_save_state(true);
                        let _ = self.backend.pause().await;
                        let _ = reply.send(Ok(()));
                        return SessionExit::Reconfigure(next_init);
                    }
                    EngineCommand::Shutdown(reply) => {
                        self.maybe_save_state(true);
                        let _ = self.backend.pause().await;
                        let _ = reply.send(Ok(()));
                        return SessionExit::Shutdown;
                    }
                },
                RunWake::Event(Ok(event)) => {
                    if let Err(message) = self.handle_event(event).await {
                        return SessionExit::Fatal(message);
                    }
                }
                RunWake::Event(Err(error)) => {
                    return SessionExit::Fatal(format!(
                        "Playback engine connection failed: {error}. Press Retry to restart it."
                    ));
                }
                RunWake::Timer => {
                    next_poll = Instant::now() + poll_interval;
                    self.check_sync(self.expected_next_uri.is_some()).await;
                }
                RunWake::SleepTimer => {
                    if self.sleep_deadline.is_some() {
                        if let Err(error) = self.pause_for_sleep().await {
                            return SessionExit::Fatal(error);
                        }
                    }
                }
            }
        }
    }

    fn projected_position_ms(&self) -> u64 {
        let Some(track) = &self.state.track else {
            return 0;
        };
        let mut position = self.state.position_ms as f64;
        if self.state.speed > 0.0 && self.state.position_timestamp_ms > 0 {
            let elapsed = now_unix_ms().saturating_sub(self.state.position_timestamp_ms) as f64;
            position += elapsed * self.state.speed;
        }
        position.clamp(0.0, track.duration_ms as f64).round() as u64
    }

    /// Persists the small last-playback/volume session, at most every three
    /// seconds during steady playback, and immediately on track/status/volume
    /// changes or when `force` is set by a lifecycle command.
    fn maybe_save_state(&mut self, force: bool) {
        let now = Instant::now();
        let uri = self.state.track.as_ref().map(|track| track.uri.clone());
        let status = self.state.status.clone();
        let changed = uri != self.last_saved_uri
            || status != self.last_saved_status
            || self.state.volume != self.last_saved_volume;
        if !force
            && !changed
            && now.saturating_duration_since(self.last_saved_at) < Duration::from_secs(3)
        {
            return;
        }

        let saved = SavedPlaybackState {
            last_track_uri: uri.clone(),
            position_ms: self.projected_position_ms(),
            was_playing: matches!(self.state.status.as_str(), "playing" | "buffering"),
            volume: self.remember_volume.then_some(self.state.volume),
        };
        let temporary = self.state_path.with_extension("json.tmp");
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = self.state_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let json = serde_json::to_vec(&saved).map_err(std::io::Error::other)?;
            fs::write(&temporary, json)?;
            fs::rename(&temporary, &self.state_path)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.last_saved_at = now;
                self.last_saved_uri = uri;
                self.last_saved_status = status;
                self.last_saved_volume = self.state.volume;
            }
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                tracing::warn!(
                    path = %self.state_path.display(),
                    %error,
                    "Could not save the resumed playback state"
                );
            }
        }
    }

    fn publish(&mut self) {
        self.state.has_previous = self.queue.can_go_previous();
        self.state.queue_len = self.queue.len();
        self.state.cycle = self.queue.cycle();
        self.state.shuffle_enabled = self.queue.shuffle_enabled();
        self.state.sleep_timer = self.sleep_timer.clone();
        if let Some(current) = self.queue.current() {
            self.state.cycle_position = current.position_in_cycle + 1;
            self.state.cycle_length = current.cycle_len;
        }
        self.state_tx.send_replace(self.state.clone());
        self.maybe_save_state(false);
    }

    fn current_uri(&self) -> Option<&str> {
        self.queue.current().map(|entry| entry.track.uri.as_str())
    }

    fn is_soloist_on_current(&self) -> bool {
        self.soloist_uri.is_some() && self.soloist_uri.as_deref() == self.current_uri()
    }

    async fn handle_play_pause(&mut self) -> Result<(), String> {
        if matches!(self.state.status.as_str(), "playing" | "buffering") {
            return self
                .backend
                .pause()
                .await
                .map_err(|error| error.to_string());
        }
        if self.awaiting_start.is_some() {
            return Ok(());
        }

        let Some(current) = self.queue.current().cloned() else {
            return Err("There is no track in the queue.".to_owned());
        };

        if self.soloist_status == "paused"
            && self.soloist_uri.as_deref() == Some(current.track.uri.as_str())
        {
            self.backend
                .activate()
                .await
                .map_err(|error| error.to_string())?;
            return self
                .backend
                .resume()
                .await
                .map_err(|error| error.to_string());
        }

        let start_at = self.prepared_resume_position;
        self.start_entry_at(current, start_at).await
    }

    async fn handle_next(&mut self) -> Result<(), String> {
        let Some(entry) = self.queue.next(&mut self.rng) else {
            return Err("The playlist queue is empty.".to_owned());
        };
        self.start_entry(entry).await?;
        self.on_track_boundary().await
    }

    async fn handle_previous(&mut self) -> Result<(), String> {
        if let Some(entry) = self.queue.previous() {
            return self.start_entry(entry).await;
        }
        // At the start of history, the conventional previous action restarts
        // the current track from the beginning.
        if self.state.track.is_some() {
            self.backend
                .seek(0)
                .await
                .map_err(|error| error.to_string())?;
            self.state.position_ms = 0;
            self.state.position_timestamp_ms = now_unix_ms();
            self.publish();
        }
        Ok(())
    }

    async fn handle_set_volume(&mut self, volume: u8) -> Result<(), String> {
        let volume = volume.min(100);
        self.backend
            .set_volume(volume)
            .await
            .map_err(|error| error.to_string())?;
        self.state.volume = volume;
        self.publish();
        Ok(())
    }

    async fn handle_seek(&mut self, position_ms: u64) -> Result<(), String> {
        let duration = self
            .state
            .track
            .as_ref()
            .map(|track| track.duration_ms)
            .unwrap_or(0);
        let target = if duration > 0 {
            position_ms.min(duration)
        } else {
            position_ms
        };
        self.backend
            .seek(target)
            .await
            .map_err(|error| error.to_string())?;
        self.state.position_ms = target;
        self.state.position_timestamp_ms = now_unix_ms();
        self.publish();
        Ok(())
    }

    fn handle_set_shuffle(&mut self, enabled: bool) -> Result<(), String> {
        // Rebuild the upcoming order exactly for the selected mode. If Soloist
        // has already queued an old lookahead, the boundary handler switches
        // to the new front track and keeps the old one at its new queue position.
        self.queue.set_shuffle(enabled, &mut self.rng);
        self.state.shuffle_enabled = self.queue.shuffle_enabled();
        self.publish();
        Ok(())
    }

    fn up_next(&self) -> Vec<NowPlaying> {
        self.queue
            .upcoming_entries()
            .map(|entry| NowPlaying::from(&entry.track))
            .collect()
    }

    fn playlist_tracks(&self) -> Vec<NowPlaying> {
        self.queue
            .playlist_tracks()
            .iter()
            .map(NowPlaying::from)
            .collect()
    }

    async fn handle_play_upcoming(&mut self, index: usize) -> Result<(), String> {
        let Some(entry) = self.queue.play_upcoming(index) else {
            return Err("That track is no longer available in Up next.".to_owned());
        };
        self.start_entry(entry).await
    }

    async fn handle_play_playlist_track(&mut self, uri: &str) -> Result<(), String> {
        let Some(entry) = self.queue.play_playlist_track(uri, &mut self.rng) else {
            return Err("That track is no longer in the playlist.".to_owned());
        };
        self.start_entry(entry).await
    }

    fn handle_set_sleep_duration(&mut self, minutes: u32) -> Result<(), String> {
        if !(1..=1440).contains(&minutes) {
            return Err("A sleep timer duration must be between 1 and 1440 minutes.".to_owned());
        }
        let seconds = u64::from(minutes) * 60;
        self.sleep_deadline = Some(Instant::now() + Duration::from_secs(seconds));
        self.sleep_timer = Some(SleepTimerStatus::Duration {
            ends_at_unix_ms: now_unix_ms().saturating_add(seconds * 1000),
        });
        self.state.sleep_timer = self.sleep_timer.clone();
        self.publish();
        Ok(())
    }

    fn handle_set_sleep_tracks(&mut self, tracks: u32) -> Result<(), String> {
        if !(1..=99).contains(&tracks) {
            return Err("A sleep timer after tracks must be between 1 and 99.".to_owned());
        }
        self.sleep_deadline = None;
        self.sleep_timer = Some(SleepTimerStatus::Tracks { remaining: tracks });
        self.state.sleep_timer = self.sleep_timer.clone();
        self.publish();
        Ok(())
    }

    fn handle_clear_sleep_timer(&mut self) -> Result<(), String> {
        self.sleep_deadline = None;
        self.sleep_timer = None;
        self.state.sleep_timer = None;
        self.publish();
        Ok(())
    }

    async fn pause_for_sleep(&mut self) -> Result<(), String> {
        self.sleep_deadline = None;
        self.sleep_timer = None;
        self.state.sleep_timer = None;
        // A manual Next starts a new track asynchronously; Soloist can ignore
        // an immediate pause while that start is still being processed. Keep
        // a one-shot pending flag so the playing event retries the pause.
        self.sleep_pause_pending = self.state.status == "buffering";
        if matches!(self.state.status.as_str(), "playing" | "buffering") {
            self.backend
                .pause()
                .await
                .map_err(|error| format!("The sleep timer could not pause playback: {error}"))?;
        }
        self.publish();
        Ok(())
    }

    async fn finish_pending_sleep_pause(&mut self, status: &str) {
        if !self.sleep_pause_pending {
            return;
        }
        if status == "playing" {
            self.sleep_pause_pending = false;
            let _ = self.backend.pause().await;
            self.publish();
        } else if status == "paused" {
            self.sleep_pause_pending = false;
        }
    }

    /// Called after a track boundary that counts toward a "pause after N
    /// tracks" timer: automatic advancement or a successful manual Next.
    async fn on_track_boundary(&mut self) -> Result<(), String> {
        let Some(SleepTimerStatus::Tracks { remaining }) = self.sleep_timer.as_mut() else {
            return Ok(());
        };
        *remaining = remaining.saturating_sub(1);
        if *remaining == 0 {
            self.pause_for_sleep().await
        } else {
            self.state.sleep_timer = self.sleep_timer.clone();
            self.publish();
            Ok(())
        }
    }

    async fn start_entry(&mut self, entry: QueuedTrack) -> Result<(), String> {
        self.start_entry_at(entry, 0).await
    }

    /// Completes an explicitly requested start after Soloist has confirmed the
    /// requested URI, then installs OxyTune's lookahead and applies the saved
    /// resume position. Confirmation can arrive either as `track_changed` or as
    /// a `playback_state` snapshot; the latter is the only signal Soloist sends
    /// when the requested URI is already its current item (for example the
    /// paused track restored at launch).
    async fn confirm_pending_start(&mut self, uri: String) -> Result<u64, String> {
        self.awaiting_start = None;
        self.has_started_playback = true;
        self.soloist_uri = Some(uri);
        let resume_position = self.resume_after_start.take().unwrap_or(0);
        self.state.position_ms = resume_position;
        self.state.position_timestamp_ms = now_unix_ms();
        self.state.speed = 0.0;
        self.state.status = "buffering".to_owned();
        self.state.error = None;
        self.publish();
        self.prepare_next_after_start().await?;
        if resume_position > 0 {
            self.backend
                .seek(resume_position)
                .await
                .map_err(|error| error.to_string())?;
            self.state.position_timestamp_ms = now_unix_ms();
            self.publish();
        }
        Ok(resume_position)
    }

    async fn start_entry_at(
        &mut self,
        entry: QueuedTrack,
        start_position_ms: u64,
    ) -> Result<(), String> {
        let uri = entry.track.uri.clone();
        let start_position_ms = start_position_ms.min(entry.track.duration_ms);
        self.sleep_pause_pending = false;
        self.state.track = Some(NowPlaying::from(&entry.track));
        self.state.status = "buffering".to_owned();
        self.state.error = None;
        self.state.position_ms = start_position_ms;
        self.state.position_timestamp_ms = now_unix_ms();
        self.state.speed = 0.0;
        self.awaiting_start = Some(uri.clone());
        self.expected_next_uri = None;
        self.soloist_uri = None;
        self.soloist_status = "buffering".to_owned();
        self.resume_after_start = (start_position_ms > 0).then_some(start_position_ms);
        self.prepared_resume_position = 0;
        self.publish();
        self.backend
            .activate()
            .await
            .map_err(|error| error.to_string())?;
        self.backend
            .play_uri(&uri)
            .await
            .map_err(|error| error.to_string())
    }

    async fn prepare_next_after_start(&mut self) -> Result<(), String> {
        // Check the snapshot on every track change before selecting the next
        // lookahead for Soloist's queue.
        self.check_sync(false).await;
        let next = self.queue.peek_next(&mut self.rng).cloned();
        if let Some(next) = next {
            self.backend
                .add_to_queue(&next.track.uri)
                .await
                .map_err(|error| error.to_string())?;
            self.expected_next_uri = Some(next.track.uri);
        } else {
            self.expected_next_uri = None;
        }
        Ok(())
    }

    async fn handle_event(&mut self, event: SoloistEvent) -> Result<(), String> {
        match event {
            SoloistEvent::AuthState { logged_in, .. } => {
                if !logged_in {
                    return Err(
                        "Spotify Soloist is no longer signed in. Pair or sign in again, then press Retry."
                            .to_owned(),
                    );
                }
            }
            SoloistEvent::PlaybackState {
                status,
                uri,
                position,
                volume,
                is_active,
            } => {
                if pending_start_matches(self.awaiting_start.as_deref(), uri.as_deref()) {
                    // A new URI normally confirms via track_changed, but Soloist
                    // does not emit track_changed when play_uri targets the item
                    // that is already loaded (a restored paused track, or a
                    // replay of the current track). Treat a matching snapshot as
                    // confirmation so the prepared track cannot stay buffering
                    // forever and is never auto-paused by the startup guard below.
                    let expected = self.awaiting_start.clone().unwrap_or_default();
                    let resume_position = self.confirm_pending_start(expected).await?;
                    tracing::debug!(
                        uri = uri.as_deref().unwrap_or(""),
                        "Start confirmed from playback_state"
                    );
                    self.soloist_status = status.clone();
                    self.state.is_active = is_active;
                    if let Some(volume) = volume {
                        self.state.volume = volume;
                    }
                    if resume_position == 0 {
                        self.set_position(position);
                    }
                    self.apply_soloist_status();
                    self.finish_pending_sleep_pause(&status).await;
                    self.publish();
                    return Ok(());
                }
                // At startup Soloist may restore its previous paused/playing
                // track from Spotify's stored session. Until the user starts
                // OxyTune's prepared queue, use that snapshot only for volume
                // and active-device state; never leak its position into the
                // freshly prepared track.
                if !self.has_started_playback {
                    self.state.is_active = is_active;
                    if let Some(volume) = volume {
                        self.state.volume = volume;
                    }
                    if status == "playing" {
                        let _ = self.backend.pause().await;
                    }
                    self.publish();
                    return Ok(());
                }
                self.soloist_status = status.clone();
                self.soloist_uri = uri;
                self.state.is_active = is_active;
                if let Some(volume) = volume {
                    self.state.volume = volume;
                }
                if self.is_soloist_on_current() {
                    self.set_position(position);
                    self.apply_soloist_status();
                    self.finish_pending_sleep_pause(&status).await;
                    if self.has_started_playback
                        && status != "idle"
                        && self.state.status == "paused"
                        && self.awaiting_start.is_none()
                    {
                        // A restored or background pause leaves the engine ready to resume.
                    }
                } else {
                    // Ignore a restored track's pause/seek state, but prevent
                    // stray Spotify playback from running behind the interface.
                    if status == "playing" && self.awaiting_start.is_none() {
                        let _ = self.backend.pause().await;
                        self.soloist_status.clear();
                    }
                    self.publish();
                }
            }
            SoloistEvent::PlaybackChanged { status } => {
                let status_for_sleep = status.clone();
                self.soloist_status = status;
                self.apply_soloist_status();
                self.finish_pending_sleep_pause(&status_for_sleep).await;
            }
            SoloistEvent::TrackChanged { uri } => {
                if let Some(uri) = uri {
                    self.handle_track_changed(uri).await?;
                }
            }
            SoloistEvent::PositionSync(position) => {
                if self.is_soloist_on_current() && self.awaiting_start.is_none() {
                    self.set_position(position);
                    if position.speed > 0.5 && self.soloist_status == "playing" {
                        self.state.status = "playing".to_owned();
                    }
                    self.publish();
                }
            }
            SoloistEvent::VolumeChanged { volume } => {
                if let Some(volume) = volume {
                    self.state.volume = volume;
                    self.publish();
                }
            }
            SoloistEvent::DeviceChanged { is_active } => {
                if let Some(is_active) = is_active {
                    self.state.is_active = is_active;
                    self.publish();
                }
            }
            SoloistEvent::CommandResult { .. } | SoloistEvent::Other { .. } => {}
            SoloistEvent::Error { message } => {
                tracing::warn!(error = %message, "Spotify Soloist reported an error");
            }
        }
        Ok(())
    }

    fn set_position(&mut self, position: PlaybackPosition) {
        self.state.position_ms = position.position_ms;
        self.state.position_timestamp_ms = if position.timestamp_ms > 0 {
            position.timestamp_ms
        } else {
            now_unix_ms()
        };
        if self.state.status != "playing" || position.speed <= 0.5 {
            self.state.speed = position.speed;
        }
    }

    fn apply_soloist_status(&mut self) {
        if !self.is_soloist_on_current() {
            return;
        }
        let mapped = match self.soloist_status.as_str() {
            "playing" => "playing",
            "paused" => "paused",
            "buffering" => "buffering",
            "idle" => "paused",
            _ => return,
        };
        let changed =
            self.state.status != mapped || (self.state.speed > 0.5) != (mapped == "playing");
        self.state.status = mapped.to_owned();
        self.state.speed = if mapped == "playing" { 1.0 } else { 0.0 };
        if changed {
            self.state.position_timestamp_ms = now_unix_ms();
        }
        self.publish();
    }

    async fn handle_track_changed(&mut self, uri: String) -> Result<(), String> {
        if let Some(expected) = self.awaiting_start.clone() {
            if uri != expected {
                // A stale event from restored or previous playback. Wait for
                // the track OxyTune explicitly requested.
                return Ok(());
            }
            self.confirm_pending_start(uri).await?;
            return Ok(());
        }

        if self.expected_next_uri.as_deref() == Some(uri.as_str()) {
            match self.queue.next(&mut self.rng) {
                Some(entry) if entry.track.uri == uri => {
                    self.expected_next_uri = None;
                    self.soloist_uri = Some(uri);
                    self.has_started_playback = true;
                    self.expected_next_uri = None;
                    self.state.track = Some(NowPlaying::from(&entry.track));
                    self.state.position_ms = 0;
                    self.state.position_timestamp_ms = now_unix_ms();
                    self.state.speed = 0.0;
                    self.state.status = "buffering".to_owned();
                    self.publish();
                    self.prepare_next_after_start().await?;
                    return self.on_track_boundary().await;
                }
                Some(entry) => {
                    // The protected lookahead should have matched. If the
                    // queue was corrected unexpectedly, explicitly override.
                    self.start_entry(entry).await?;
                    return self.on_track_boundary().await;
                }
                None => {
                    self.expected_next_uri = None;
                    let _ = self.backend.pause().await;
                    return Ok(());
                }
            }
        }

        // A confirmation accepted from playback_state can be followed by the
        // matching track_changed event. That duplicate describes the item that
        // is already current and must not advance OxyTune's queue a second time.
        if self.soloist_uri.as_deref() == Some(uri.as_str()) {
            return Ok(());
        }

        // Unexpected track (autoplay or a stale restored item).
        if !self.has_started_playback {
            let _ = self.backend.pause().await;
            return Ok(());
        }
        self.expected_next_uri = None;
        if let Some(entry) = self.queue.next(&mut self.rng) {
            self.start_entry(entry).await?;
            self.on_track_boundary().await?;
        } else {
            let _ = self.backend.pause().await;
        }
        Ok(())
    }

    async fn check_sync(&mut self, protect_first: bool) {
        if self.sync_stopped {
            return;
        }
        match self.sync.check_for_update().await {
            Ok(Some(update)) => {
                let report: QueueSyncReport =
                    self.queue
                        .sync_playlist(update.tracks, &mut self.rng, protect_first);
                tracing::info!(
                    snapshot = %update.snapshot_id,
                    added = report.added,
                    removed = report.removed,
                    remaining = report.remaining,
                    protected_lookahead = protect_first,
                    "Playlist changed; merged the listing into the remaining queue"
                );
                self.publish();
            }
            Ok(None) => {}
            Err(error) => {
                if sync_error_stops_polling(&error) {
                    self.sync_stopped = true;
                    self.state.sync_enabled = false;
                    tracing::warn!(
                        error = %error,
                        "Playlist synchronization stopped; continuing to play the current queue"
                    );
                    self.publish();
                } else {
                    tracing::warn!(
                        error = %error,
                        "Playlist snapshot check failed; playback continues and the check will be retried"
                    );
                }
            }
        }
    }
}
