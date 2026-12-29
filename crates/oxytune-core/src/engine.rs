//! Controllable background playback engine used by the desktop application.
//!
//! Unlike the automatic one-way runtime used by the CLI, this engine
//! keeps the latest player state for `get_state`, accepts control commands
//! from the UI/tray, follows Soloist events continuously, and merges playlist
//! changes into the remaining queue without disturbing the current track.
//!
//! OxyTune shares the Spotify Connect session with the user's other Spotify
//! apps. While another device is active the engine only observes; when a
//! phone starts a track or queues tracks on the OxyTune device, the engine
//! follows them and returns to its own playlist once they are done.
//!
//! With local files as the music source, the [`local_session`] submodule runs
//! instead: neither Soloist nor any Spotify request is started.

mod local_session;

use local_session::LocalExit;

use crate::quality::AudioQualityReport;
use std::{
    collections::HashSet,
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
    local::FileFormat,
    player::{sync_error_stops_polling, PlayerError},
    playlist::{load_track, PlaylistError, PlaylistTrack},
    queue::{QueueSyncReport, QueuedTrack, ShuffledQueue},
    soloist::{
        expiry_warning, PlaybackOptions, PlaybackPosition, QueueEntry, SoloistBackend,
        SoloistConfig, SoloistEvent, SoloistItem,
    },
    sync::{PlaylistChangeSource, PlaylistSync, PlaylistUpdate},
};

/// How long before the end of a track OxyTune queues its next track in
/// Soloist. Queueing late keeps Spotify's shared queue clean: a manual jump
/// earlier in the track leaves no stale OxyTune entry behind.
const LOOKAHEAD_LEAD_MS: u64 = 15_000;
/// Right after launch, a restored Soloist session that starts playing by
/// itself is silenced. Later activations come from the user's other apps.
const STARTUP_GUARD: Duration = Duration::from_secs(4);
/// Volume reports that differ from a value just requested by OxyTune are
/// echoes of earlier slider positions and are ignored for this long.
const VOLUME_ECHO_WINDOW: Duration = Duration::from_millis(1500);
/// Minimum delay between two periodic writes of the playback session file.
const SAVE_INTERVAL: Duration = Duration::from_secs(3);
/// A device-inactive report this soon after OxyTune requested playback is
/// treated as part of the activation handshake, not as a device switch.
const ACTIVATION_GRACE: Duration = Duration::from_secs(5);
/// Distance from the end of a track inside which an unannounced track change
/// or an idle report is treated as the natural end of that track.
const NEAR_END_MS: u64 = 5_000;
/// A `queue_changed` received this shortly before a track change may already
/// describe the queue after that change.
const QUEUE_REORDER_WINDOW: Duration = Duration::from_millis(1500);
/// Soloist may accept an unplayable URI and then emit no `track_changed`.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// While OxyTune plays here, Soloist's state is read again this often (local
/// WebSocket only, no Web API request) so a missed event can never leave a
/// wrong track or status on screen for long.
const RECONCILE_INTERVAL: Duration = Duration::from_secs(30);
/// A `get_state` request without a reply after this long may be sent again.
const STATE_REQUEST_RETRY: Duration = Duration::from_secs(3);
/// Upper bound for remembered stale lookaheads. Entries are removed when they
/// are played; this only bounds the list during very long sessions.
const MAX_STALE_QUEUED: usize = 64;

/// A finished background playlist snapshot check: the updated watcher and
/// its outcome.
type SyncOutcome = (PlaylistSync, Result<Option<PlaylistUpdate>, PlaylistError>);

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

impl From<&SoloistItem> for NowPlaying {
    fn from(item: &SoloistItem) -> Self {
        Self {
            id: uri_id(&item.uri),
            uri: item.uri.clone(),
            title: if item.title.is_empty() {
                "Spotify track".to_owned()
            } else {
                item.title.clone()
            },
            artists: item.artists.clone(),
            album: item.album.clone(),
            cover_url: item.cover_url.clone(),
            duration_ms: item.duration_ms,
        }
    }
}

fn uri_id(uri: &str) -> String {
    uri.rsplit(':').next().unwrap_or_default().to_owned()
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

/// Where the music comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MusicSource {
    /// A Spotify playlist, played by Spotify Soloist.
    Spotify,
    /// Audio files of a folder, played by OxyTune itself.
    Local,
}

/// Serialized state returned by the `get_state` command and emitted to windows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    /// `choosing`, `starting`, `setup`, `paused`, `buffering`, `playing`, or
    /// `error`.
    pub status: String,
    /// Fatal startup/backend error shown by the interface, if any.
    pub error: Option<String>,
    /// Current track (also present while paused at startup).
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
    /// Whether the current track was chosen from another Spotify app (for
    /// example a phone) instead of OxyTune's playlist.
    pub from_spotify: bool,
    /// Tracks waiting in Spotify's queue that another Spotify app added; they
    /// play before OxyTune's playlist resumes.
    pub spotify_queue: Vec<NowPlaying>,
    /// When the running Soloist build stops working (Unix seconds), if known.
    #[serde(default)]
    pub soloist_expires_at_unix_secs: Option<u64>,
    /// Streaming quality while Soloist plays here, when it reports one.
    #[serde(default)]
    pub audio_quality: Option<AudioQualityReport>,
    /// The active music source; `None` until the user has chosen one.
    #[serde(default)]
    pub source: Option<MusicSource>,
    /// Real format of the current local file.
    #[serde(default)]
    pub file_format: Option<FileFormat>,
    /// What the user should know about the music folder, for example files
    /// that were skipped.
    #[serde(default)]
    pub library_notice: Option<String>,
}

impl PlayerState {
    /// The warning to show while the Soloist build is in its last days.
    pub fn soloist_expiry_warning(&self) -> Option<String> {
        expiry_warning(self.soloist_expires_at_unix_secs?, now_unix_ms() / 1000)
    }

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
            from_spotify: false,
            spotify_queue: Vec::new(),
            soloist_expires_at_unix_secs: None,
            audio_quality: None,
            source: None,
            file_format: None,
            library_notice: None,
        }
    }

    fn with_source(self, source: MusicSource) -> Self {
        Self {
            source: Some(source),
            ..self
        }
    }

    /// Nothing runs until the user picks Spotify or local files.
    fn choosing() -> Self {
        Self {
            status: "choosing".to_owned(),
            ..Self::starting()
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

/// What the engine should run.
#[derive(Clone)]
pub enum EngineInit {
    /// Wait for the user to choose a music source; nothing is started.
    ChooseSource,
    /// Play a Spotify playlist through Soloist.
    Spotify(Box<SpotifyInit>),
    /// Play the audio files of a folder.
    Local(LocalInit),
}

impl EngineInit {
    fn update_preferences(&mut self, remember_volume: bool, poll_interval: Duration) {
        match self {
            Self::ChooseSource => {}
            Self::Spotify(init) => {
                init.remember_volume = remember_volume;
                init.poll_interval = poll_interval;
            }
            Self::Local(init) => {
                init.remember_volume = remember_volume;
                init.poll_interval = poll_interval;
            }
        }
    }
}

/// Configuration of local playback. The fields shared with [`SpotifyInit`]
/// have the same meaning.
#[derive(Debug, Clone)]
pub struct LocalInit {
    /// Music folder; empty until the user has chosen one.
    pub folder: PathBuf,
    /// How often the folder is checked for changes while playing.
    pub poll_interval: Duration,
    /// Resume the saved track/position on this initialization.
    pub resume_on_launch: bool,
    /// Remember and restore output volume through `state_path`.
    pub remember_volume: bool,
    /// Session file, separate from the Spotify one.
    pub state_path: PathBuf,
    /// Shuffle upcoming playback (`false` follows folder order).
    pub shuffle_enabled: bool,
}

/// Everything Spotify playback needs from application configuration.
#[derive(Clone)]
pub struct SpotifyInit {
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
    /// launch" setting. A settings-driven reconfigure passes false; the engine
    /// itself resumes the current track when the playlist did not change.
    pub resume_on_launch: bool,
    /// Remember and restore output volume through `state_path`.
    pub remember_volume: bool,
    /// JSON file used for the small last-playback/volume session state.
    pub state_path: PathBuf,
    /// Shuffle upcoming playback (`false` follows playlist order).
    pub shuffle_enabled: bool,
}

/// What a requested check of the music folder found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRescan {
    /// Files that were not in the library before.
    pub added: usize,
    /// Files that are no longer in the folder.
    pub removed: usize,
    /// Playable files in the folder now.
    pub tracks: usize,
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
    RescanLibrary(oneshot::Sender<Result<LibraryRescan, String>>),
    UpdatePreferences {
        remember_volume: bool,
        poll_interval: Duration,
        reply: oneshot::Sender<Result<(), String>>,
    },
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

    /// Applies preferences that do not require reloading the playlist or
    /// restarting Soloist, without interrupting playback.
    /// Reads the music folder again now and merges what changed. Local files
    /// only; answers when the folder has been read.
    pub async fn rescan_library(&self) -> Result<LibraryRescan, String> {
        self.request(EngineCommand::RescanLibrary).await
    }

    pub async fn update_preferences(
        &self,
        remember_volume: bool,
        poll_interval: Duration,
    ) -> Result<(), String> {
        self.request(|reply| EngineCommand::UpdatePreferences {
            remember_volume,
            poll_interval,
            reply,
        })
        .await
    }

    /// Reinitializes the engine after a startup or backend error.
    pub async fn retry(&self) -> Result<(), String> {
        self.request(EngineCommand::Retry).await
    }

    /// Replaces the engine configuration and reloads the playlist in the same
    /// actor. The running Soloist is kept when its process settings did not
    /// change. A new playlist starts playing if music was playing; with the
    /// same playlist, the current track resumes where it was.
    pub async fn reconfigure(&self, init: EngineInit) -> Result<(), String> {
        self.request(|reply| EngineCommand::Reconfigure(Box::new(init), reply))
            .await
    }

    /// Stops playback, stops the supervised Soloist daemon, and ends the actor.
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

/// Replaces the small session file atomically.
fn write_saved_state(path: &std::path::Path, saved: &SavedPlaybackState) -> std::io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    let result = (|| {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec(saved).map_err(std::io::Error::other)?;
        fs::write(&temporary, json)?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// The playback position now, extrapolated from the last known one.
fn projected_position(state: &PlayerState) -> u64 {
    let Some(track) = &state.track else {
        return 0;
    };
    let mut position = state.position_ms as f64;
    if state.speed > 0.0 && state.position_timestamp_ms > 0 {
        let elapsed = now_unix_ms().saturating_sub(state.position_timestamp_ms) as f64;
        position += elapsed * state.speed;
    }
    if track.duration_ms > 0 {
        position = position.min(track.duration_ms as f64);
    }
    position.max(0.0).round() as u64
}

fn sleep_duration_secs(minutes: u32) -> Result<u64, String> {
    if (1..=1440).contains(&minutes) {
        Ok(u64::from(minutes) * 60)
    } else {
        Err("A sleep timer duration must be between 1 and 1440 minutes.".to_owned())
    }
}

fn check_sleep_tracks(tracks: u32) -> Result<(), String> {
    if (1..=99).contains(&tracks) {
        Ok(())
    } else {
        Err("A sleep timer after tracks must be between 1 and 99.".to_owned())
    }
}

fn pending_start_matches(pending_uri: Option<&str>, state_uri: Option<&str>) -> bool {
    matches!((pending_uri, state_uri), (Some(pending), Some(current)) if pending == current)
}

/// How the engine reacts when Spotify starts a track OxyTune did not request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExternalChange {
    /// Spotify moved on to its own context or autoplay: continue OxyTune's playlist.
    ResumePlaylist,
    /// Another Spotify app chose this track. `natural` is true when it came
    /// from Spotify's queue at the end of the previous track.
    Follow { natural: bool },
}

/// Classifies an unrequested track change using the queue Spotify reported
/// before it. A change to the queue's front is a natural advance only when
/// the previous track is finishing: a track added to the queue by another app
/// is followed, anything else (context or autoplay) hands playback back to
/// OxyTune. Mid-track, the same front entry is a pick in another app — for
/// example tapping a song in the OxyTune playlist on a phone — and is
/// followed. A track that was not next was picked on purpose, unless the
/// previous track was just ending and Spotify's queue is unknown.
fn classify_external_change(
    uri: &str,
    upcoming: &[QueueEntry],
    earlier_upcoming: Option<&[QueueEntry]>,
    finishing: bool,
) -> ExternalChange {
    let front = upcoming
        .first()
        .filter(|entry| entry.item.uri == uri)
        .or_else(|| {
            earlier_upcoming
                .and_then(<[QueueEntry]>::first)
                .filter(|entry| entry.item.uri == uri)
        });
    match front {
        Some(entry) if entry.is_user_queued() => ExternalChange::Follow { natural: true },
        Some(_) if finishing => ExternalChange::ResumePlaylist,
        Some(_) => ExternalChange::Follow { natural: false },
        None if finishing && upcoming.is_empty() => ExternalChange::ResumePlaylist,
        None => ExternalChange::Follow { natural: false },
    }
}

/// Entries of Spotify's queue that another app added: user-queued entries
/// minus OxyTune's own pending lookahead and stale lookaheads.
fn foreign_queue<'a>(
    upcoming: &'a [QueueEntry],
    stale: &[String],
    lookahead: Option<&str>,
) -> Vec<&'a QueueEntry> {
    let mut excluded: Vec<&str> = stale.iter().map(String::as_str).collect();
    excluded.extend(lookahead);
    upcoming
        .iter()
        .filter(|entry| entry.is_user_queued())
        .filter(|entry| {
            if let Some(index) = excluded.iter().position(|uri| *uri == entry.item.uri) {
                excluded.swap_remove(index);
                false
            } else {
                true
            }
        })
        .collect()
}

/// On the first queue report of a session, treats queued playlist tracks and
/// lookaheads carried over from the previous session as OxyTune's own stale
/// lookaheads (Soloist cannot remove queue entries).
fn adopt_stale(
    user_queued: &[String],
    carried: &[String],
    playlist: &HashSet<&str>,
) -> Vec<String> {
    user_queued
        .iter()
        .filter(|uri| carried.contains(uri) || playlist.contains(uri.as_str()))
        .cloned()
        .collect()
}

/// Multiset union of the entries of Spotify's queue and already known stale
/// lookaheads: every queued entry is treated as stale exactly once.
fn merge_stale(queued: &[String], known: &[String]) -> Vec<String> {
    let mut merged = queued.to_vec();
    let mut unmatched = queued.to_vec();
    for uri in known {
        if let Some(index) = unmatched.iter().position(|queued| queued == uri) {
            unmatched.swap_remove(index);
        } else {
            merged.push(uri.clone());
        }
    }
    merged
}

/// After a playlist change, the first reliable queue report makes every
/// entry of Spotify's queue stale. Returns the new stale list, or `None`
/// while the report cannot be trusted: an empty report while another device
/// is active may simply not describe the queue yet.
fn purged_stale(user_queued: &[String], stale: &[String], is_active: bool) -> Option<Vec<String>> {
    (!user_queued.is_empty() || is_active).then(|| merge_stale(user_queued, stale))
}

/// Appends a stale lookahead, keeping at most [`MAX_STALE_QUEUED`] entries
/// (the oldest are dropped first).
fn push_stale(stale: &mut Vec<String>, uri: String) {
    stale.push(uri);
    if stale.len() > MAX_STALE_QUEUED {
        let excess = stale.len() - MAX_STALE_QUEUED;
        stale.drain(..excess);
    }
}

/// State handed from one engine session to the next across a reconfigure.
#[derive(Default)]
struct SessionCarry {
    backend: Option<SoloistBackend>,
    stale_queued: Vec<String>,
    autoplay: bool,
    resume: bool,
    /// The playlist changed: nothing left in Spotify's queue by the previous
    /// playlist (or queued before the change) is played or shown again, and
    /// the saved position of the previous playlist is not resumed.
    purge_queue: bool,
    volume: Option<u8>,
}

async fn engine_actor(
    mut init: EngineInit,
    mut commands: mpsc::UnboundedReceiver<EngineCommand>,
    state_tx: watch::Sender<PlayerState>,
) {
    let mut carry = SessionCarry::default();
    loop {
        // Playing local files or choosing a source never keeps Soloist alive.
        let waiting = match &init {
            EngineInit::Spotify(spotify) if !spotify.playlist.trim().is_empty() => None,
            EngineInit::Spotify(_) => Some(PlayerState::setup().with_source(MusicSource::Spotify)),
            EngineInit::Local(local) if !local.folder.as_os_str().is_empty() => None,
            EngineInit::Local(_) | EngineInit::ChooseSource => Some(PlayerState::choosing()),
        };
        if waiting.is_some() || matches!(init, EngineInit::Local(_)) {
            if let Some(backend) = carry.backend.take() {
                backend.shutdown().await;
            }
        }
        if let Some(state) = waiting {
            carry = SessionCarry::default();
            state_tx.send_replace(state);
            match wait_for_retry(&mut commands, &mut init).await {
                RetryWait::Retry => continue,
                RetryWait::Reconfigure(next_init) => {
                    init = *next_init;
                    continue;
                }
                RetryWait::Shutdown => return,
            }
        }
        let spotify = match &init {
            EngineInit::Spotify(spotify) => spotify,
            EngineInit::ChooseSource => continue,
            EngineInit::Local(local) => {
                let SessionCarry {
                    autoplay, resume, ..
                } = std::mem::take(&mut carry);
                let resume = resume || local.resume_on_launch;
                match local_session::run(local, &mut commands, &state_tx, autoplay, resume).await {
                    LocalExit::Shutdown => return,
                    LocalExit::Retry => {
                        keep_shuffle(&mut init, &state_tx.borrow());
                        carry.resume = true;
                    }
                    LocalExit::Reconfigure {
                        init: next_init,
                        autoplay,
                        resume,
                    } => {
                        carry.autoplay = autoplay;
                        carry.resume = resume;
                        init = *next_init;
                    }
                    LocalExit::Fatal(state) => {
                        keep_shuffle(&mut init, &state);
                        state_tx.send_replace(*state);
                        match wait_for_retry(&mut commands, &mut init).await {
                            RetryWait::Retry => carry.resume = true,
                            RetryWait::Reconfigure(next_init) => init = *next_init,
                            RetryWait::Shutdown => return,
                        }
                    }
                }
                continue;
            }
        };
        state_tx.send_replace(PlayerState::starting().with_source(MusicSource::Spotify));
        match ConnectedEngine::initialize(spotify, state_tx.clone(), std::mem::take(&mut carry))
            .await
        {
            Ok(mut engine) => {
                let exit = engine.run(&mut commands).await;
                let final_state = engine.state.clone();
                let purge_queue = matches!(
                    exit,
                    SessionExit::Reconfigure {
                        playlist_changed: true,
                        ..
                    }
                );
                let (backend, stale_queued) = engine.into_parts(purge_queue);
                match exit {
                    SessionExit::Shutdown => {
                        backend.shutdown().await;
                        return;
                    }
                    SessionExit::Retry => {
                        backend.shutdown().await;
                        continue;
                    }
                    SessionExit::Reconfigure {
                        init: next_init,
                        autoplay,
                        resume,
                        playlist_changed,
                    } => {
                        // Keep Soloist running when only the playlist or Web
                        // API connection changed: restarting it would need the
                        // old process to release its data directory first and
                        // drops the Spotify Connect session.
                        let keep_soloist = matches!(
                            next_init.as_ref(),
                            EngineInit::Spotify(next)
                                if backend.config().same_process(&next.soloist)
                        );
                        carry = if keep_soloist {
                            SessionCarry {
                                backend: Some(backend),
                                stale_queued,
                                autoplay,
                                resume,
                                purge_queue: playlist_changed,
                                volume: Some(final_state.volume),
                            }
                        } else {
                            backend.shutdown().await;
                            SessionCarry {
                                // Spotify's queue survives a Soloist restart.
                                stale_queued,
                                autoplay,
                                resume,
                                purge_queue: playlist_changed,
                                ..SessionCarry::default()
                            }
                        };
                        init = *next_init;
                        continue;
                    }
                    SessionExit::Fatal(message) => {
                        tracing::warn!(error = %message, "Desktop playback engine stopped");
                        backend.shutdown().await;
                        let mut state = final_state;
                        state.status = "error".to_owned();
                        state.error = Some(message);
                        state.speed = 0.0;
                        state_tx.send_replace(state);
                    }
                }
            }
            Err(message) => {
                tracing::warn!(error = %message, "Desktop playback engine could not start");
                state_tx
                    .send_replace(PlayerState::error(message).with_source(MusicSource::Spotify));
            }
        }

        match wait_for_retry(&mut commands, &mut init).await {
            RetryWait::Retry => continue,
            RetryWait::Reconfigure(next_init) => {
                init = *next_init;
                continue;
            }
            RetryWait::Shutdown => return,
        }
    }
}

/// A restarted local session keeps the shuffle mode chosen while it ran. An
/// error before any track was ready says nothing about it.
fn keep_shuffle(init: &mut EngineInit, state: &PlayerState) {
    if let (EngineInit::Local(local), Some(_)) = (init, &state.track) {
        local.shuffle_enabled = state.shuffle_enabled;
    }
}

/// The expiry message is complete on its own; other errors need the context.
fn soloist_start_message(error: PlayerError) -> String {
    match error {
        PlayerError::SoloistExpired => error.to_string(),
        _ => format!("Could not start Spotify Soloist: {error}"),
    }
}

enum RetryWait {
    Retry,
    Reconfigure(Box<EngineInit>),
    Shutdown,
}

async fn wait_for_retry(
    commands: &mut mpsc::UnboundedReceiver<EngineCommand>,
    init: &mut EngineInit,
) -> RetryWait {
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
            Some(EngineCommand::UpdatePreferences {
                remember_volume,
                poll_interval,
                reply,
            }) => {
                init.update_preferences(remember_volume, poll_interval);
                let _ = reply.send(Ok(()));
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
            Some(EngineCommand::RescanLibrary(reply)) => {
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
    Reconfigure {
        init: Box<EngineInit>,
        autoplay: bool,
        resume: bool,
        playlist_changed: bool,
    },
    Fatal(String),
}

enum RunWake {
    Command(Option<EngineCommand>),
    Event(Result<SoloistEvent, PlayerError>),
    Timer,
    SleepTimer,
    Lookahead,
    Save,
    StartTimeout,
    Reconcile,
    Metadata(String, Result<PlaylistTrack, String>),
    Sync(Box<SyncOutcome>),
}

struct ConnectedEngine {
    backend: SoloistBackend,
    queue: ShuffledQueue,
    rng: StdRng,
    sync: PlaylistSync,
    sync_stopped: bool,
    /// A snapshot check runs in the background. The actor never waits for
    /// the Web API: a slow request, a token refresh or a rate-limit wait
    /// must not stop it from following Soloist's events.
    sync_in_flight: bool,
    sync_tx: mpsc::UnboundedSender<Box<SyncOutcome>>,
    sync_rx: mpsc::UnboundedReceiver<Box<SyncOutcome>>,
    poll_interval: Duration,
    next_poll: Instant,
    next_reconcile: Instant,
    playlist_setting: String,
    connected_at: Instant,
    /// OxyTune's lookahead currently waiting in Spotify's queue.
    expected_next_uri: Option<String>,
    /// Earlier OxyTune lookaheads still in Spotify's queue after a manual jump.
    stale_queued: Vec<String>,
    adopt_initial_queue: bool,
    /// The playlist just changed: the first reliable queue report marks
    /// every entry of Spotify's queue as stale.
    purge_initial_queue: bool,
    spotify_upcoming: Vec<QueueEntry>,
    earlier_upcoming: Vec<QueueEntry>,
    upcoming_changed_at: Option<Instant>,
    lookahead_deadline: Option<Instant>,
    /// Soloist does not always know a followed track's artists/duration;
    /// those are then looked up once with the Web API, off the actor.
    authenticator: Authenticator,
    metadata_tx: mpsc::UnboundedSender<(String, Result<PlaylistTrack, String>)>,
    metadata_rx: mpsc::UnboundedReceiver<(String, Result<PlaylistTrack, String>)>,
    metadata_requested_for: Option<String>,
    /// Track for which OxyTune deliberately queued no lookahead (Spotify's
    /// queue from another app plays first).
    lookahead_skipped_for: Option<String>,
    /// The current track was chosen from another Spotify app.
    remote: bool,
    awaiting_start: Option<String>,
    start_requested_at: Option<Instant>,
    unavailable_skips: usize,
    soloist_uri: Option<String>,
    soloist_status: String,
    /// When the last unanswered `get_state` was sent.
    state_requested_at: Option<Instant>,
    options_explicit: bool,
    has_started_playback: bool,
    state: PlayerState,
    state_tx: watch::Sender<PlayerState>,
    state_path: PathBuf,
    remember_volume: bool,
    volume_request: Option<(u8, Instant)>,
    resume_after_start: Option<u64>,
    prepared_resume_position: u64,
    last_saved_at: Instant,
    last_saved_uri: Option<String>,
    last_saved_status: String,
    last_saved_volume: u8,
    save_deadline: Option<Instant>,
    sleep_timer: Option<SleepTimerStatus>,
    sleep_deadline: Option<Instant>,
    sleep_pause_pending: bool,
}

impl ConnectedEngine {
    async fn initialize(
        init: &SpotifyInit,
        state_tx: watch::Sender<PlayerState>,
        carry: SessionCarry,
    ) -> Result<Self, String> {
        let started = Instant::now();
        let saved = read_saved_state(&init.state_path);
        // The saved track and position belong to the previous playlist after
        // a playlist change: start the new playlist fresh.
        let resume = !carry.purge_queue && (init.resume_on_launch || carry.resume);
        let starting_volume = carry
            .volume
            .unwrap_or_else(|| {
                if init.remember_volume {
                    saved.as_ref().and_then(|saved| saved.volume).unwrap_or(40)
                } else {
                    40
                }
            })
            .min(100);

        // Playlist loading is network-bound while Soloist startup is mostly
        // process startup and Spotify Connect login. Run them together so the
        // engine is ready in max(playlist, Soloist) instead of their sum.
        // Soloist is not activated here: if another device is playing, OxyTune
        // must not take over or pause it until the user asks for playback.
        let playlist_future = PlaylistSync::initialize(
            init.authenticator.clone(),
            &init.playlist,
            init.poll_interval,
        );
        let mut soloist_config = init.soloist.clone();
        soloist_config.initial_volume = Some(starting_volume);
        let existing = carry.backend;
        let soloist_future = async move {
            let mut backend = match existing {
                Some(backend) => backend,
                None => SoloistBackend::connect(soloist_config)
                    .await
                    .map_err(soloist_start_message)?,
            };
            let requested = match backend.request_state().await {
                Ok(()) => backend.request_queue().await,
                Err(error) => Err(error),
            };
            if let Err(error) = requested {
                backend.shutdown().await;
                return Err(format!("Could not query Spotify Soloist: {error}"));
            }
            Ok::<SoloistBackend, String>(backend)
        };
        let (playlist_result, soloist_result) = tokio::join!(playlist_future, soloist_future);
        let (sync, loaded) = match playlist_result {
            Ok(loaded) if !loaded.1.tracks.is_empty() => loaded,
            outcome => {
                if let Ok(backend) = soloist_result {
                    backend.shutdown().await;
                }
                return Err(match outcome {
                    Ok((_, loaded)) => format!(
                        "Playlist {} contains no regular Spotify tracks to play.",
                        loaded.playlist_id
                    ),
                    Err(error) => format!("Could not load your playlist: {error}"),
                });
            }
        };
        let backend = soloist_result?;

        let mut rng = StdRng::from_entropy();
        let track_count = loaded.tracks.len();
        let mut queue =
            ShuffledQueue::new_with_shuffle(loaded.tracks, &mut rng, init.shuffle_enabled);
        let mut current = queue
            .next(&mut rng)
            .ok_or_else(|| "The playlist became empty before playback could start.".to_owned())?;
        let mut prepared_resume_position = 0_u64;
        let mut auto_play = carry.autoplay;
        let mut resumed_saved = false;
        if resume && !carry.autoplay {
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
        let mut state = PlayerState::starting().with_source(MusicSource::Spotify);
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
        state.soloist_expires_at_unix_secs = backend.expires_at_unix_secs();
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

        let now = Instant::now();
        let (metadata_tx, metadata_rx) = mpsc::unbounded_channel();
        let (sync_tx, sync_rx) = mpsc::unbounded_channel();
        let mut engine = Self {
            backend,
            queue,
            rng,
            sync,
            sync_stopped: false,
            sync_in_flight: false,
            sync_tx,
            sync_rx,
            poll_interval: init.poll_interval,
            next_poll: now + init.poll_interval,
            next_reconcile: now + RECONCILE_INTERVAL,
            playlist_setting: init.playlist.clone(),
            connected_at: now,
            expected_next_uri: None,
            stale_queued: carry.stale_queued,
            adopt_initial_queue: !carry.purge_queue,
            purge_initial_queue: carry.purge_queue,
            spotify_upcoming: Vec::new(),
            earlier_upcoming: Vec::new(),
            upcoming_changed_at: None,
            lookahead_deadline: None,
            authenticator: init.authenticator.clone(),
            metadata_tx,
            metadata_rx,
            metadata_requested_for: None,
            lookahead_skipped_for: None,
            remote: false,
            awaiting_start: None,
            start_requested_at: None,
            unavailable_skips: 0,
            soloist_uri: None,
            soloist_status: String::new(),
            // `initialize` asked Soloist for its state.
            state_requested_at: Some(now),
            options_explicit: false,
            has_started_playback: false,
            state,
            state_tx,
            state_path: init.state_path.clone(),
            remember_volume: init.remember_volume,
            volume_request: None,
            resume_after_start: None,
            prepared_resume_position,
            last_saved_at: now,
            last_saved_uri: None,
            last_saved_status: String::new(),
            last_saved_volume: 0,
            save_deadline: None,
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
            if let Err(error) = engine.start_entry_at(entry, prepared_resume_position).await {
                engine.backend.shutdown().await;
                return Err(error);
            }
        } else {
            engine.maybe_save_state(true);
        }
        Ok(engine)
    }

    /// Returns the Soloist process and every OxyTune lookahead that is still
    /// in Spotify's queue, for the next session. With `purge_queue` (the
    /// playlist changed), every entry of Spotify's queue is included: none of
    /// them belongs to the new playlist's queue.
    fn into_parts(self, purge_queue: bool) -> (SoloistBackend, Vec<String>) {
        let mut stale = self.stale_queued;
        stale.extend(self.expected_next_uri);
        if purge_queue {
            let queued: Vec<String> = self
                .spotify_upcoming
                .iter()
                .filter(|entry| entry.is_user_queued())
                .map(|entry| entry.item.uri.clone())
                .collect();
            stale = merge_stale(&queued, &stale);
        }
        (self.backend, stale)
    }

    async fn run(&mut self, commands: &mut mpsc::UnboundedReceiver<EngineCommand>) -> SessionExit {
        loop {
            let sync_enabled = !self.sync_stopped;
            let next_poll = self.next_poll;
            let sleep_deadline = self.sleep_deadline;
            let lookahead_deadline = self.lookahead_deadline;
            let save_deadline = self.save_deadline;
            let next_reconcile = self.next_reconcile;
            let start_deadline = self
                .start_requested_at
                .map(|requested| requested + START_TIMEOUT);
            let wake = {
                let backend = &mut self.backend;
                let metadata_rx = &mut self.metadata_rx;
                let sync_rx = &mut self.sync_rx;
                tokio::select! {
                    command = commands.recv() => RunWake::Command(command),
                    event = backend.next_event() => RunWake::Event(event),
                    _ = sleep_until(next_poll), if sync_enabled => RunWake::Timer,
                    _ = sleep_until(sleep_deadline.unwrap_or_else(Instant::now)), if sleep_deadline.is_some() => RunWake::SleepTimer,
                    _ = sleep_until(lookahead_deadline.unwrap_or_else(Instant::now)), if lookahead_deadline.is_some() => RunWake::Lookahead,
                    _ = sleep_until(save_deadline.unwrap_or_else(Instant::now)), if save_deadline.is_some() => RunWake::Save,
                    _ = sleep_until(start_deadline.unwrap_or_else(Instant::now)), if start_deadline.is_some() => RunWake::StartTimeout,
                    _ = sleep_until(next_reconcile) => RunWake::Reconcile,
                    Some((uri, result)) = metadata_rx.recv() => RunWake::Metadata(uri, result),
                    Some(outcome) = sync_rx.recv() => RunWake::Sync(outcome),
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
                    EngineCommand::RescanLibrary(reply) => {
                        let _ = reply
                            .send(Err("Only a local music folder can be refreshed.".to_owned()));
                    }
                    EngineCommand::UpdatePreferences {
                        remember_volume,
                        poll_interval,
                        reply,
                    } => {
                        self.remember_volume = remember_volume;
                        if poll_interval != self.poll_interval {
                            self.poll_interval = poll_interval;
                            self.next_poll = Instant::now() + poll_interval;
                        }
                        self.maybe_save_state(true);
                        let _ = reply.send(Ok(()));
                    }
                    EngineCommand::Retry(reply) => {
                        let _ = reply.send(Ok(()));
                        self.maybe_save_state(true);
                        self.pause_if_playing_here().await;
                        return SessionExit::Retry;
                    }
                    EngineCommand::Reconfigure(next_init, reply) => {
                        let was_playing = self.is_playing_here();
                        let playlist_changed = match next_init.as_ref() {
                            EngineInit::Spotify(next) => {
                                next.playlist.trim() != self.playlist_setting.trim()
                            }
                            // Another music source: this session is over. It
                            // resumes from its saved state when chosen again.
                            _ => {
                                self.maybe_save_state(true);
                                self.pause_if_playing_here().await;
                                let _ = reply.send(Ok(()));
                                return SessionExit::Reconfigure {
                                    init: next_init,
                                    autoplay: false,
                                    resume: false,
                                    playlist_changed: false,
                                };
                            }
                        };
                        self.maybe_save_state(true);
                        self.pause_if_playing_here().await;
                        let _ = reply.send(Ok(()));
                        return SessionExit::Reconfigure {
                            init: next_init,
                            autoplay: playlist_changed && was_playing,
                            resume: !playlist_changed,
                            playlist_changed,
                        };
                    }
                    EngineCommand::Shutdown(reply) => {
                        self.maybe_save_state(true);
                        self.pause_if_playing_here().await;
                        let _ = reply.send(Ok(()));
                        return SessionExit::Shutdown;
                    }
                },
                RunWake::Event(Ok(event)) => {
                    if let Err(message) = self.handle_event(event).await {
                        return SessionExit::Fatal(message);
                    }
                }
                RunWake::Event(Err(error @ PlayerError::SoloistExpired)) => {
                    return SessionExit::Fatal(error.to_string());
                }
                RunWake::Event(Err(error)) => {
                    return SessionExit::Fatal(format!(
                        "Playback engine connection failed: {error}. Press Retry to restart it."
                    ));
                }
                RunWake::Timer => {
                    self.next_poll = Instant::now() + self.poll_interval;
                    self.request_sync();
                }
                RunWake::SleepTimer => {
                    if self.sleep_deadline.is_some() {
                        if let Err(error) = self.pause_for_sleep().await {
                            return SessionExit::Fatal(error);
                        }
                    }
                }
                RunWake::Lookahead => {
                    if let Err(error) = self.queue_lookahead().await {
                        return SessionExit::Fatal(error);
                    }
                }
                RunWake::Save => {
                    self.save_deadline = None;
                    self.maybe_save_state(true);
                }
                RunWake::StartTimeout => {
                    if self.awaiting_start.is_some() {
                        if let Err(error) = self.skip_unavailable_start("start timed out").await {
                            return SessionExit::Fatal(error);
                        }
                    }
                }
                RunWake::Reconcile => {
                    self.next_reconcile = Instant::now() + RECONCILE_INTERVAL;
                    if self.should_reconcile() {
                        self.request_state_once().await;
                    }
                }
                RunWake::Metadata(uri, result) => self.apply_looked_up_metadata(&uri, result),
                RunWake::Sync(outcome) => {
                    let (sync, result) = *outcome;
                    self.apply_sync_result(sync, result);
                }
            }
        }
    }

    fn is_playing_here(&self) -> bool {
        self.state.is_active && matches!(self.state.status.as_str(), "playing" | "buffering")
    }

    /// Pauses Soloist only when it is the active device: a pause sent while a
    /// phone is active would pause the phone.
    async fn pause_if_playing_here(&mut self) {
        if self.is_playing_here() {
            let _ = self.backend.pause().await;
        }
    }

    fn projected_position_ms(&self) -> u64 {
        projected_position(&self.state)
    }

    fn near_track_end(&self) -> bool {
        let Some(track) = &self.state.track else {
            return false;
        };
        track.duration_ms > 0
            && matches!(self.state.status.as_str(), "playing" | "buffering")
            && self.projected_position_ms() + NEAR_END_MS >= track.duration_ms
    }

    /// Whether the current track is ending, including the idle gap after it
    /// finishes. Mid-track, a jump to Spotify's next context item is a pick
    /// from another app rather than an automatic continuation.
    fn track_is_finishing(&self) -> bool {
        if self.near_track_end() || self.soloist_status == "idle" {
            return true;
        }
        let Some(track) = &self.state.track else {
            return false;
        };
        track.duration_ms > 0 && self.projected_position_ms() + NEAR_END_MS >= track.duration_ms
    }

    /// Persists the small last-playback/volume session: immediately on track
    /// or status changes or when `force` is set, otherwise at most every three
    /// seconds. A volume drag therefore never writes the file on every step.
    fn maybe_save_state(&mut self, force: bool) {
        let now = Instant::now();
        // A track chosen from another Spotify app is not part of the playlist;
        // resume the interrupted playlist track instead.
        let (uri, position_ms) = if self.remote {
            (self.queue.current().map(|entry| entry.track.uri.clone()), 0)
        } else {
            (
                self.state.track.as_ref().map(|track| track.uri.clone()),
                self.projected_position_ms(),
            )
        };
        let status = self.state.status.clone();
        let changed = uri != self.last_saved_uri || status != self.last_saved_status;
        if !force && !changed && now.saturating_duration_since(self.last_saved_at) < SAVE_INTERVAL {
            if self.state.volume != self.last_saved_volume && self.save_deadline.is_none() {
                self.save_deadline = Some(self.last_saved_at + SAVE_INTERVAL);
            }
            return;
        }
        self.save_deadline = None;

        let saved = SavedPlaybackState {
            last_track_uri: uri.clone(),
            position_ms,
            was_playing: matches!(self.state.status.as_str(), "playing" | "buffering"),
            volume: self.remember_volume.then_some(self.state.volume),
        };
        match write_saved_state(&self.state_path, &saved) {
            Ok(()) => {
                self.last_saved_at = now;
                self.last_saved_uri = uri;
                self.last_saved_status = status;
                self.last_saved_volume = self.state.volume;
            }
            Err(error) => {
                tracing::warn!(
                    path = %self.state_path.display(),
                    %error,
                    "Could not save the resumed playback state"
                );
            }
        }
    }

    fn publish(&mut self) {
        self.state.has_previous = self.remote || self.queue.can_go_previous();
        self.state.queue_len = self.queue.len();
        self.state.cycle = self.queue.cycle();
        self.state.shuffle_enabled = self.queue.shuffle_enabled();
        self.state.sleep_timer = self.sleep_timer.clone();
        self.state.from_spotify = self.remote;
        if let Some(current) = self.queue.current() {
            self.state.cycle_position = current.position_in_cycle + 1;
            self.state.cycle_length = current.cycle_len;
        }
        self.refresh_spotify_queue();
        self.schedule_lookahead();
        self.state_tx.send_replace(self.state.clone());
        self.maybe_save_state(false);
    }

    fn refresh_spotify_queue(&mut self) {
        let foreign: Vec<NowPlaying> = foreign_queue(
            &self.spotify_upcoming,
            &self.stale_queued,
            self.expected_next_uri.as_deref(),
        )
        .into_iter()
        .map(|entry| NowPlaying::from(&entry.item))
        .collect();
        // Compare whole entries: metadata can be completed by a later report.
        if foreign != self.state.spotify_queue {
            self.state.spotify_queue = foreign;
        }
    }

    fn displayed_uri(&self) -> Option<&str> {
        self.state.track.as_ref().map(|track| track.uri.as_str())
    }

    fn is_soloist_on_current(&self) -> bool {
        self.soloist_uri.is_some() && self.soloist_uri.as_deref() == self.displayed_uri()
    }

    fn start_is_fresh(&self) -> bool {
        self.start_requested_at
            .is_some_and(|requested| requested.elapsed() < ACTIVATION_GRACE)
    }

    /// Asks Soloist for a full state snapshot unless a request is already
    /// waiting for its reply. A request that got no reply (for example across
    /// a Soloist restart) does not block later ones.
    async fn request_state_once(&mut self) {
        let pending = self
            .state_requested_at
            .is_some_and(|requested| requested.elapsed() < STATE_REQUEST_RETRY);
        if !pending {
            self.state_requested_at = Some(Instant::now());
            let _ = self.backend.request_state().await;
        }
    }

    /// Whether the periodic state check may run now. It needs OxyTune to be
    /// the active device and is skipped around a track boundary, where the
    /// boundary handlers already compare Spotify's report with the queue.
    fn should_reconcile(&self) -> bool {
        if !self.state.is_active || self.awaiting_start.is_some() || !self.has_started_playback {
            return false;
        }
        let Some(track) = &self.state.track else {
            return false;
        };
        track.duration_ms == 0
            || self.projected_position_ms() + LOOKAHEAD_LEAD_MS + NEAR_END_MS < track.duration_ms
    }

    /// Remembers an OxyTune lookahead that stays in Spotify's queue.
    fn remember_stale(&mut self, uri: String) {
        push_stale(&mut self.stale_queued, uri);
    }

    async fn handle_play_pause(&mut self) -> Result<(), String> {
        if self.is_playing_here() {
            return self
                .backend
                .pause()
                .await
                .map_err(|error| error.to_string());
        }
        if self.awaiting_start.is_some() {
            // A pending start can stall if Soloist accepted an unplayable URI.
            // Play retries the current track instead of ignoring the command.
            let Some(current) = self.queue.current().cloned() else {
                return Err("There is no track in the queue.".to_owned());
            };
            let start_at = self.resume_after_start.unwrap_or(self.state.position_ms);
            return self.start_entry_at(current, start_at).await;
        }

        if self.state.is_active && self.soloist_status == "paused" && self.is_soloist_on_current() {
            return self
                .backend
                .resume()
                .await
                .map_err(|error| error.to_string());
        }

        // Not active here (another device took over, or nothing started yet):
        // take playback back and start OxyTune's prepared track where it was.
        let Some(current) = self.queue.current().cloned() else {
            return Err("There is no track in the queue.".to_owned());
        };
        let start_at = if self.remote {
            0
        } else {
            self.prepared_resume_position
        };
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
        if self.remote {
            // Leave the track chosen in another Spotify app and go back to the
            // playlist track it interrupted.
            let Some(entry) = self.queue.current().cloned() else {
                return Err("There is no track in the queue.".to_owned());
            };
            return self.start_entry(entry).await;
        }
        if let Some(entry) = self.queue.previous() {
            return self.start_entry(entry).await;
        }
        // At the start of history, the conventional previous action restarts
        // the current track from the beginning.
        if self.state.track.is_some() {
            if self.state.is_active && self.is_soloist_on_current() {
                self.backend
                    .seek(0)
                    .await
                    .map_err(|error| error.to_string())?;
            } else {
                self.prepared_resume_position = 0;
            }
            self.state.position_ms = 0;
            self.state.position_timestamp_ms = now_unix_ms();
            self.publish();
        }
        Ok(())
    }

    async fn handle_set_volume(&mut self, volume: u8) -> Result<(), String> {
        let volume = volume.min(100);
        self.volume_request = Some((volume, Instant::now()));
        // While another device is active, Soloist volume commands would act on
        // that device. Keep the value; it is applied when OxyTune plays again.
        if self.state.is_active {
            self.backend
                .set_volume(volume)
                .await
                .map_err(|error| error.to_string())?;
        }
        self.state.volume = volume;
        self.publish();
        Ok(())
    }

    /// Applies a volume reported by Soloist, ignoring late echoes of earlier
    /// values while the user is still moving the slider.
    fn accept_reported_volume(&mut self, volume: u8) -> bool {
        if let Some((requested, at)) = self.volume_request {
            if at.elapsed() < VOLUME_ECHO_WINDOW && volume != requested {
                return false;
            }
            self.volume_request = None;
        }
        if self.state.volume == volume {
            return false;
        }
        self.state.volume = volume;
        true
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
        if self.awaiting_start.is_some() {
            self.resume_after_start = (target > 0).then_some(target);
        } else if self.state.is_active && self.is_soloist_on_current() {
            self.backend
                .seek(target)
                .await
                .map_err(|error| error.to_string())?;
        } else {
            self.prepared_resume_position = target;
        }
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
        let seconds = sleep_duration_secs(minutes)?;
        self.sleep_deadline = Some(Instant::now() + Duration::from_secs(seconds));
        self.sleep_timer = Some(SleepTimerStatus::Duration {
            ends_at_unix_ms: now_unix_ms().saturating_add(seconds * 1000),
        });
        self.state.sleep_timer = self.sleep_timer.clone();
        self.publish();
        Ok(())
    }

    fn handle_set_sleep_tracks(&mut self, tracks: u32) -> Result<(), String> {
        check_sleep_tracks(tracks)?;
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
        self.sleep_pause_pending = self.state.is_active && self.state.status == "buffering";
        if self.is_playing_here() {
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
            if self.state.is_active {
                let _ = self.backend.pause().await;
            }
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

    /// Disables shuffle/repeat once per activation so only OxyTune's explicit
    /// lookahead follows its track. Never applied to a track chosen in another
    /// Spotify app, whose options belong to that app.
    async fn ensure_explicit_options(&mut self) -> Result<(), String> {
        if self.options_explicit || self.remote || !self.state.is_active {
            return Ok(());
        }
        self.backend
            .apply_explicit_options()
            .await
            .map_err(|error| error.to_string())?;
        self.options_explicit = true;
        Ok(())
    }

    /// Completes an explicitly requested start after Soloist has confirmed the
    /// requested URI, then applies the saved resume position. Confirmation can
    /// arrive either as `track_changed` or as a `playback_state` snapshot; the
    /// latter is the only signal Soloist sends when the requested URI is
    /// already its current item (for example the paused track restored at
    /// launch). The lookahead is queued later, shortly before the track ends.
    async fn confirm_pending_start(&mut self, uri: String) -> Result<u64, String> {
        self.awaiting_start = None;
        self.start_requested_at = None;
        self.unavailable_skips = 0;
        self.has_started_playback = true;
        self.soloist_uri = Some(uri);
        let resume_position = self.resume_after_start.take().unwrap_or(0);
        self.state.position_ms = resume_position;
        self.state.position_timestamp_ms = now_unix_ms();
        self.state.speed = 0.0;
        self.state.status = "buffering".to_owned();
        self.state.error = None;
        self.publish();
        // Check the snapshot on every track change, in the background; the
        // result arrives long before the lookahead is chosen.
        self.request_sync();
        self.ensure_explicit_options().await?;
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
        // Soloist cannot remove a queued entry: a lookahead that will not be
        // reached naturally stays in Spotify's queue and is recognized later.
        if let Some(lookahead) = self.expected_next_uri.take() {
            self.remember_stale(lookahead);
        }
        let was_active = self.state.is_active;
        self.remote = false;
        self.lookahead_skipped_for = None;
        self.sleep_pause_pending = false;
        self.state.track = Some(NowPlaying::from(&entry.track));
        self.state.status = "buffering".to_owned();
        self.state.error = None;
        self.state.position_ms = start_position_ms;
        self.state.position_timestamp_ms = now_unix_ms();
        self.state.speed = 0.0;
        self.awaiting_start = Some(uri.clone());
        self.start_requested_at = Some(Instant::now());
        self.soloist_uri = None;
        self.soloist_status = "buffering".to_owned();
        self.resume_after_start = (start_position_ms > 0).then_some(start_position_ms);
        self.prepared_resume_position = 0;
        self.publish();
        self.backend
            .activate()
            .await
            .map_err(|error| error.to_string())?;
        if !was_active {
            // Volume changes made while another device was active were kept
            // locally; apply the current value now that OxyTune plays here.
            self.options_explicit = false;
            self.backend
                .set_volume(self.state.volume)
                .await
                .map_err(|error| error.to_string())?;
        }
        self.backend
            .play_uri(&uri)
            .await
            .map_err(|error| error.to_string())
    }

    fn schedule_lookahead(&mut self) {
        self.lookahead_deadline = None;
        if !self.state.is_active
            || self.awaiting_start.is_some()
            || self.expected_next_uri.is_some()
            || self.state.status != "playing"
            || !self.is_soloist_on_current()
        {
            return;
        }
        let Some(track) = &self.state.track else {
            return;
        };
        if track.duration_ms == 0
            || self.lookahead_skipped_for.as_deref() == Some(track.uri.as_str())
        {
            return;
        }
        let remaining = track
            .duration_ms
            .saturating_sub(self.projected_position_ms());
        let wait = remaining.saturating_sub(LOOKAHEAD_LEAD_MS);
        self.lookahead_deadline = Some(Instant::now() + Duration::from_millis(wait));
    }

    /// Queues OxyTune's next track in Soloist shortly before the current one
    /// ends, so playback continues gaplessly into the playlist.
    async fn queue_lookahead(&mut self) -> Result<(), String> {
        self.lookahead_deadline = None;
        let Some(current_uri) = self.displayed_uri().map(str::to_owned) else {
            return Ok(());
        };
        let ready = self.state.is_active
            && self.awaiting_start.is_none()
            && self.expected_next_uri.is_none()
            && self.state.status == "playing"
            && self.is_soloist_on_current()
            && self.lookahead_skipped_for.as_deref() != Some(current_uri.as_str());
        if !ready {
            return Ok(());
        }
        let remaining = self
            .state
            .track
            .as_ref()
            .map(|track| {
                track
                    .duration_ms
                    .saturating_sub(self.projected_position_ms())
            })
            .unwrap_or(0);
        if remaining > LOOKAHEAD_LEAD_MS + 1_000 {
            // A seek moved the position back; wait again.
            self.schedule_lookahead();
            return Ok(());
        }
        // Spotify plays its own queue first, in order. Never queue OxyTune's
        // track behind other entries: it would be reached late and, after an
        // override, linger as one more stale entry at every boundary.
        let first_queued = self
            .spotify_upcoming
            .iter()
            .find(|entry| entry.is_user_queued())
            .map(|entry| entry.item.uri.clone());
        if let Some(first) = first_queued {
            let stale_index = self.stale_queued.iter().position(|stale| *stale == first);
            // Only when it is still ahead in OxyTune's own order: a track that
            // was already played this cycle is overridden at the boundary
            // instead of being heard twice.
            let still_upcoming = self
                .queue
                .upcoming_entries()
                .any(|entry| entry.track.uri == first);
            match stale_index {
                Some(index) if still_upcoming && self.queue.make_upcoming_next(&first) => {
                    // An earlier OxyTune lookahead is next in Spotify's queue:
                    // let it be the next playlist track, so it is consumed
                    // gaplessly instead of being overridden at the boundary.
                    self.stale_queued.remove(index);
                    self.expected_next_uri = Some(first);
                    self.publish();
                }
                _ => {
                    // Tracks queued from another Spotify app play first;
                    // OxyTune's playlist resumes once they are done.
                    self.lookahead_skipped_for = Some(current_uri);
                }
            }
            return Ok(());
        }
        let next = self.queue.peek_next(&mut self.rng).cloned();
        match next {
            Some(next) => {
                self.backend
                    .add_to_queue(&next.track.uri)
                    .await
                    .map_err(|error| error.to_string())?;
                self.expected_next_uri = Some(next.track.uri);
            }
            None => self.lookahead_skipped_for = Some(current_uri),
        }
        self.publish();
        Ok(())
    }

    async fn handle_event(&mut self, event: SoloistEvent) -> Result<(), String> {
        match event {
            SoloistEvent::AuthState {
                logged_in,
                is_active,
                ..
            } => {
                if !logged_in {
                    return Err(
                        "Spotify Soloist is no longer signed in. Pair or sign in again, then press Retry."
                            .to_owned(),
                    );
                }
                self.set_active(is_active, true).await;
            }
            SoloistEvent::DeviceChanged { is_active } => {
                if let Some(is_active) = is_active {
                    self.set_active(is_active, true).await;
                }
            }
            SoloistEvent::PlaybackState {
                status,
                uri,
                item,
                position,
                volume,
                audio_quality,
                is_active,
                options,
            } => {
                // Another device's playback is only mirrored, not heard here.
                self.state.audio_quality = audio_quality.filter(|_| is_active);
                self.handle_playback_state(status, uri, item, position, volume, is_active, options)
                    .await?;
            }
            SoloistEvent::PlaybackChanged { status } => {
                if !self.state.is_active {
                    // Soloist mirrors playback on another device: observe only.
                    self.request_state_once().await;
                    return Ok(());
                }
                self.soloist_status = status.clone();
                if status == "idle" && self.advance_after_idle().await? {
                    return Ok(());
                }
                self.apply_soloist_status();
                self.finish_pending_sleep_pause(&status).await;
            }
            SoloistEvent::TrackChanged { uri, item } => {
                let Some(uri) = uri else {
                    return Ok(());
                };
                if !self.state.is_active {
                    if self.awaiting_start.as_deref() == Some(uri.as_str()) {
                        // OxyTune's own start; the active flag may lag behind.
                        self.confirm_pending_start(uri).await?;
                    }
                    self.request_state_once().await;
                    return Ok(());
                }
                self.handle_track_changed(uri, item).await?;
            }
            SoloistEvent::QueueChanged { upcoming } => {
                self.on_queue_changed(upcoming);
            }
            SoloistEvent::PositionSync(position) => {
                if self.state.is_active
                    && self.is_soloist_on_current()
                    && self.awaiting_start.is_none()
                {
                    if self.near_track_end() && position.position_ms < NEAR_END_MS {
                        // Soloist sends no track_changed when the next queued
                        // entry is the same URI: the position simply restarts.
                        if self.handle_same_uri_restart().await? {
                            return Ok(());
                        }
                    }
                    self.set_position(position);
                    if position.speed > 0.5 && self.soloist_status == "playing" {
                        self.state.status = "playing".to_owned();
                    }
                    self.publish();
                    if position.speed <= 0.5 {
                        // A paused position report: keep the resume point exact.
                        self.maybe_save_state(true);
                    }
                }
            }
            SoloistEvent::VolumeChanged { volume } => {
                if let Some(volume) = volume {
                    if self.state.is_active && self.accept_reported_volume(volume) {
                        self.publish();
                    }
                }
            }
            SoloistEvent::CommandResult { .. } | SoloistEvent::Other { .. } => {}
            SoloistEvent::Error { message } => {
                tracing::warn!(error = %message, "Spotify Soloist reported an error");
                if self.awaiting_start.is_some() {
                    self.skip_unavailable_start(&message).await?;
                }
            }
        }
        Ok(())
    }

    /// Tracks whether Soloist is the active Spotify Connect device.
    async fn set_active(&mut self, active: bool, refresh: bool) {
        if self.state.is_active == active {
            return;
        }
        if active {
            self.state.is_active = true;
            self.options_explicit = false;
            if refresh {
                // A device switch from a phone brings its own track: look at
                // what Spotify plays here before reacting.
                self.request_state_once().await;
            }
            let _ = self.backend.request_queue().await;
        } else if self.awaiting_start.is_some() && self.start_is_fresh() {
            // Device-inactive during OxyTune's own activation handshake is
            // not a takeover. Keep is_active so observe-only mode does not
            // start from that blip.
            return;
        } else {
            self.state.is_active = false;
            self.on_deactivated();
        }
        self.publish();
    }

    /// Another device took over: OxyTune only observes from now on and keeps
    /// its playlist position so Play resumes here.
    fn on_deactivated(&mut self) {
        tracing::info!("Another device took over Spotify playback; OxyTune is now paused");
        let position = if self.remote {
            0
        } else {
            self.projected_position_ms()
        };
        if self.remote {
            self.remote = false;
            if let Some(current) = self.queue.current() {
                self.state.track = Some(NowPlaying::from(&current.track));
            }
        }
        self.state.status = "paused".to_owned();
        self.state.speed = 0.0;
        self.state.position_ms = position;
        self.state.position_timestamp_ms = now_unix_ms();
        self.prepared_resume_position = position;
        self.awaiting_start = None;
        self.start_requested_at = None;
        self.resume_after_start = None;
        self.soloist_uri = None;
        self.soloist_status.clear();
        if let Some(lookahead) = self.expected_next_uri.take() {
            self.remember_stale(lookahead);
        }
        self.lookahead_deadline = None;
        self.lookahead_skipped_for = None;
        self.sleep_pause_pending = false;
    }

    #[allow(clippy::too_many_arguments)]
    async fn handle_playback_state(
        &mut self,
        status: String,
        uri: Option<String>,
        item: Option<SoloistItem>,
        position: PlaybackPosition,
        volume: Option<u8>,
        is_active: bool,
        options: PlaybackOptions,
    ) -> Result<(), String> {
        self.state_requested_at = None;
        self.set_active(is_active, false).await;
        if pending_start_matches(self.awaiting_start.as_deref(), uri.as_deref()) {
            // A new URI normally confirms via track_changed, but Soloist does
            // not emit track_changed when play_uri targets the item that is
            // already loaded (a restored paused track, or a replay of the
            // current track). Treat a matching snapshot as confirmation.
            let expected = self.awaiting_start.clone().unwrap_or_default();
            let resume_position = self.confirm_pending_start(expected).await?;
            tracing::debug!(
                uri = uri.as_deref().unwrap_or(""),
                "Start confirmed from playback_state"
            );
            self.soloist_status = status.clone();
            if let Some(volume) = volume {
                self.accept_reported_volume(volume);
            }
            if resume_position == 0 {
                self.set_position(position);
            }
            self.apply_soloist_status();
            self.finish_pending_sleep_pause(&status).await;
            self.publish();
            return Ok(());
        }
        if !is_active || self.awaiting_start.is_some() {
            // Another device plays, or OxyTune waits for its own start.
            self.publish();
            return Ok(());
        }
        self.options_explicit = options.is_explicit();
        if let Some(volume) = volume {
            self.accept_reported_volume(volume);
        }
        let Some(uri) = uri else {
            self.publish();
            return Ok(());
        };
        let playing = matches!(status.as_str(), "playing" | "buffering");
        if !self.has_started_playback && playing && self.connected_at.elapsed() < STARTUP_GUARD {
            // A restored session resumed by itself right after launch.
            let _ = self.backend.pause().await;
            self.publish();
            return Ok(());
        }
        if self.displayed_uri() == Some(uri.as_str()) {
            if self.remote {
                // track_changed can carry only part of the metadata; the
                // full snapshot completes artists, album and duration.
                if let Some(item) = item
                    .as_ref()
                    .filter(|item| !item.title.is_empty() && !item.artists.is_empty())
                {
                    let complete = NowPlaying::from(item);
                    if self.state.track.as_ref() != Some(&complete) {
                        self.state.track = Some(complete);
                    }
                }
                self.request_metadata_lookup();
            }
            self.soloist_uri = Some(uri);
            self.soloist_status = status.clone();
            if playing {
                self.has_started_playback = true;
            }
            self.set_position(position);
            if status == "idle" && self.advance_after_idle().await? {
                return Ok(());
            }
            self.apply_soloist_status();
            self.finish_pending_sleep_pause(&status).await;
            if playing {
                self.ensure_explicit_options().await?;
            }
            self.publish();
            return Ok(());
        }
        if playing {
            // Another Spotify app chose what plays on this device (for example
            // a phone switching its playback to OxyTune). Classify it the same
            // way as track_changed: a mid-track pick is followed, a context
            // continuation at the end of the track returns to the playlist.
            self.soloist_status = status;
            return self
                .handle_unrequested_track(uri, item, Some(position))
                .await;
        }
        // Paused or idle on another item: keep OxyTune's prepared track.
        // Do not adopt the other URI as current: a following track_changed
        // would then look like a duplicate and the first play from a phone
        // would be ignored.
        self.soloist_status = status;
        self.publish();
        Ok(())
    }

    /// Shows and follows a track that another Spotify app started here.
    async fn follow_external(
        &mut self,
        uri: String,
        item: Option<SoloistItem>,
        position: Option<PlaybackPosition>,
        natural: bool,
    ) -> Result<(), String> {
        let complete = |item: &SoloistItem| {
            !item.title.is_empty() && !item.artists.is_empty() && item.duration_ms > 0
        };
        // track_changed can carry partial metadata. Spotify's queue report
        // and the playlist hold the complete item for queued/playlist tracks.
        let track = item
            .as_ref()
            .filter(|item| complete(item))
            .or_else(|| {
                self.spotify_upcoming
                    .iter()
                    .chain(&self.earlier_upcoming)
                    .map(|entry| &entry.item)
                    .find(|queued| queued.uri == uri && complete(queued))
            })
            .map(NowPlaying::from)
            .or_else(|| {
                self.queue
                    .playlist_tracks()
                    .iter()
                    .find(|track| track.uri == uri)
                    .map(NowPlaying::from)
            });
        let track = match track {
            Some(track) => track,
            None => {
                // Ask Soloist for a full snapshot with the complete metadata;
                // it updates the displayed track when it arrives.
                self.state_requested_at = None;
                self.request_state_once().await;
                item.as_ref().map(NowPlaying::from).unwrap_or_else(|| {
                    NowPlaying::from(&SoloistItem {
                        uri: uri.clone(),
                        ..SoloistItem::default()
                    })
                })
            }
        };
        tracing::info!(
            uri = %uri,
            from_queue = natural,
            "Following a track chosen in another Spotify app"
        );
        self.remote = true;
        self.has_started_playback = true;
        self.awaiting_start = None;
        self.start_requested_at = None;
        self.resume_after_start = None;
        self.lookahead_skipped_for = None;
        self.soloist_uri = Some(uri);
        self.state.track = Some(track);
        self.state.error = None;
        self.request_metadata_lookup();
        match position {
            Some(position) => self.set_position(position),
            None => {
                self.state.position_ms = 0;
                self.state.position_timestamp_ms = now_unix_ms();
            }
        }
        let mapped = match self.soloist_status.as_str() {
            "playing" => "playing",
            "paused" | "idle" => "paused",
            _ => "buffering",
        };
        self.state.status = mapped.to_owned();
        self.state.speed = if mapped == "playing" { 1.0 } else { 0.0 };
        self.publish();
        if natural {
            self.on_track_boundary().await?;
        }
        Ok(())
    }

    fn displayed_metadata_complete(&self) -> bool {
        self.state
            .track
            .as_ref()
            .is_some_and(|track| !track.artists.is_empty() && track.duration_ms > 0)
    }

    /// Looks up a followed track's missing artists/duration once, in the
    /// background (Personal `get-track`; nothing is persisted).
    fn request_metadata_lookup(&mut self) {
        if !self.remote || self.displayed_metadata_complete() {
            return;
        }
        let Some(uri) = self.displayed_uri().map(str::to_owned) else {
            return;
        };
        if self.metadata_requested_for.as_deref() == Some(uri.as_str()) {
            return;
        }
        let Some(id) = uri.strip_prefix("spotify:track:").map(str::to_owned) else {
            return;
        };
        self.metadata_requested_for = Some(uri.clone());
        let authenticator = self.authenticator.clone();
        let sender = self.metadata_tx.clone();
        tokio::spawn(async move {
            let result = load_track(&authenticator, &id)
                .await
                .map_err(|error| error.to_string());
            let _ = sender.send((uri, result));
        });
    }

    fn apply_looked_up_metadata(&mut self, uri: &str, result: Result<PlaylistTrack, String>) {
        match result {
            Ok(track) => {
                if self.remote && self.displayed_uri() == Some(uri) {
                    let mut looked_up = NowPlaying::from(&track);
                    if looked_up.cover_url.is_none() {
                        looked_up.cover_url = self
                            .state
                            .track
                            .as_ref()
                            .and_then(|current| current.cover_url.clone());
                    }
                    self.state.track = Some(looked_up);
                    self.publish();
                }
            }
            Err(error) => {
                tracing::warn!(%error, "Could not look up the details of the followed track");
            }
        }
    }

    /// Marks the pending start as unavailable, restarts Soloist, and continues
    /// with the next playlist track. Matches the CLI 10-second start timeout.
    async fn skip_unavailable_start(&mut self, reason: &str) -> Result<(), String> {
        let uri = self.awaiting_start.take().unwrap_or_default();
        self.start_requested_at = None;
        self.resume_after_start = None;
        tracing::warn!(
            uri = %uri,
            reason,
            "Spotify Soloist did not start this track; treating it as unavailable"
        );
        if let Err(error) = self.backend.restart().await {
            return Err(format!(
                "Spotify Soloist could not restart after an unavailable track: {error}"
            ));
        }
        self.soloist_uri = None;
        self.soloist_status.clear();
        self.unavailable_skips = self.unavailable_skips.saturating_add(1);
        let limit = self.queue.playlist_tracks().len().max(1);
        if self.unavailable_skips >= limit {
            self.state.status = "paused".to_owned();
            self.state.speed = 0.0;
            self.state.error = Some(
                "None of the remaining tracks could be started. Press Retry or choose another playlist."
                    .to_owned(),
            );
            self.publish();
            return Ok(());
        }
        self.advance_playlist().await
    }

    /// Continues OxyTune's playlist with its next track.
    async fn advance_playlist(&mut self) -> Result<(), String> {
        match self.queue.next(&mut self.rng) {
            Some(entry) => {
                self.start_entry(entry).await?;
                self.on_track_boundary().await
            }
            None => {
                self.pause_if_playing_here().await;
                Ok(())
            }
        }
    }

    /// Soloist went idle: when the current track was ending and nothing was
    /// queued after it, continue the playlist.
    async fn advance_after_idle(&mut self) -> Result<bool, String> {
        if self.awaiting_start.is_some()
            || !self.has_started_playback
            || !self.is_soloist_on_current()
            || !self.near_track_end()
        {
            return Ok(false);
        }
        self.advance_playlist().await?;
        Ok(true)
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
        if changed {
            // Freeze the extrapolated position before the speed changes, so a
            // pause keeps (and saves) where playback actually stopped.
            self.state.position_ms = self.projected_position_ms();
        }
        self.state.status = mapped.to_owned();
        self.state.speed = if mapped == "playing" { 1.0 } else { 0.0 };
        if changed {
            self.state.position_timestamp_ms = now_unix_ms();
        }
        self.publish();
    }

    async fn handle_track_changed(
        &mut self,
        uri: String,
        item: Option<SoloistItem>,
    ) -> Result<(), String> {
        if let Some(expected) = self.awaiting_start.clone() {
            if uri != expected {
                // A stale event from restored or previous playback. Wait for
                // the track OxyTune explicitly requested.
                return Ok(());
            }
            self.confirm_pending_start(uri).await?;
            return Ok(());
        }

        self.handle_unrequested_track(uri, item, None).await
    }

    /// Reacts to a track OxyTune did not request: follow a pick or a queued
    /// entry from another Spotify app, or resume the playlist when Spotify
    /// continues its own context at the end of the current track.
    async fn handle_unrequested_track(
        &mut self,
        uri: String,
        item: Option<SoloistItem>,
        position: Option<PlaybackPosition>,
    ) -> Result<(), String> {
        if self.expected_next_uri.as_deref() == Some(uri.as_str()) {
            // OxyTune's lookahead was reached; it has left Spotify's queue.
            self.expected_next_uri = None;
            return match self.queue.next(&mut self.rng) {
                Some(entry) if entry.track.uri == uri => {
                    self.remote = false;
                    self.soloist_uri = Some(uri);
                    self.has_started_playback = true;
                    self.lookahead_skipped_for = None;
                    self.state.track = Some(NowPlaying::from(&entry.track));
                    self.state.position_ms = 0;
                    self.state.position_timestamp_ms = now_unix_ms();
                    self.state.speed = 0.0;
                    self.state.status = "buffering".to_owned();
                    self.publish();
                    self.request_sync();
                    self.ensure_explicit_options().await?;
                    self.on_track_boundary().await
                }
                Some(entry) => {
                    // The upcoming order changed after the lookahead was
                    // queued (Up next edit, shuffle toggle): switch at once.
                    self.start_entry(entry).await?;
                    self.on_track_boundary().await
                }
                None => {
                    self.pause_if_playing_here().await;
                    Ok(())
                }
            };
        }

        // A confirmation accepted from playback_state can be followed by the
        // matching track_changed event. That duplicate describes the item that
        // is already current and must not advance OxyTune's queue a second time.
        // The same URI coming next out of Spotify's queue at the end of the
        // track is a new playback, though (for example a stale lookahead of
        // the track that was playing).
        if self.soloist_uri.as_deref() == Some(uri.as_str())
            && self.displayed_uri() == Some(uri.as_str())
            && !self.track_is_finishing()
            && !self.queue_front_is(&uri)
        {
            return Ok(());
        }

        if let Some(index) = self.stale_queued.iter().position(|stale| *stale == uri) {
            if self.track_is_finishing() {
                // An earlier OxyTune lookahead, left behind by a manual jump,
                // reached playback: continue with the queue's actual next track.
                self.stale_queued.remove(index);
                return self.advance_playlist().await;
            }
            // Mid-track, the other app started this URI on purpose.
            self.stale_queued.remove(index);
        }

        match classify_external_change(
            &uri,
            &self.spotify_upcoming,
            self.recent_earlier_upcoming(),
            self.track_is_finishing(),
        ) {
            ExternalChange::ResumePlaylist => {
                tracing::info!(
                    uri = %uri,
                    "Spotify continued its own context; returning to OxyTune's playlist"
                );
                self.advance_playlist().await
            }
            ExternalChange::Follow { natural } => {
                if self.soloist_status.is_empty() || self.soloist_status == "idle" {
                    self.soloist_status = "buffering".to_owned();
                }
                self.follow_external(uri, item, position, natural).await
            }
        }
    }

    /// The current URI restarted from Spotify's queue at the end of the track.
    /// Returns whether the event was fully handled.
    async fn handle_same_uri_restart(&mut self) -> Result<bool, String> {
        let Some(uri) = self.displayed_uri().map(str::to_owned) else {
            return Ok(false);
        };
        if let Some(index) = self.stale_queued.iter().position(|stale| *stale == uri) {
            // A stale OxyTune lookahead of this same track: continue the
            // playlist instead of hearing it twice.
            self.stale_queued.remove(index);
            self.advance_playlist().await?;
            return Ok(true);
        }
        if self.queue_front_is(&uri) {
            // Queued again from another Spotify app: a new playback.
            tracing::info!(uri = %uri, "Following a repeat queued in another Spotify app");
            self.remote = true;
            self.on_track_boundary().await?;
        }
        Ok(false)
    }

    /// The queue reported just before the latest one, while it may still
    /// describe the state before a track change.
    fn recent_earlier_upcoming(&self) -> Option<&[QueueEntry]> {
        self.upcoming_changed_at
            .filter(|changed| changed.elapsed() < QUEUE_REORDER_WINDOW)
            .map(|_| self.earlier_upcoming.as_slice())
    }

    /// Whether `uri` was the next entry of Spotify's own queue.
    fn queue_front_is(&self, uri: &str) -> bool {
        let front_is = |entries: &[QueueEntry]| {
            entries
                .first()
                .is_some_and(|entry| entry.is_user_queued() && entry.item.uri == uri)
        };
        front_is(&self.spotify_upcoming) || self.recent_earlier_upcoming().is_some_and(front_is)
    }

    fn on_queue_changed(&mut self, upcoming: Vec<QueueEntry>) {
        let user_queued: Vec<String> = upcoming
            .iter()
            .filter(|entry| entry.is_user_queued())
            .map(|entry| entry.item.uri.clone())
            .collect();
        // After a playlist change, everything already in Spotify's queue was
        // queued for the previous playlist (or before the change): purge it
        // from OxyTune's point of view. Soloist cannot remove queue entries,
        // so they are never shown or followed, and one that Spotify reaches
        // is replaced by the new playlist's next track at once. An empty
        // report counts only while OxyTune is the active device.
        let purged = self
            .purge_initial_queue
            .then(|| purged_stale(&user_queued, &self.stale_queued, self.state.is_active))
            .flatten();
        if let Some(stale) = purged {
            self.purge_initial_queue = false;
            self.stale_queued = stale;
            tracing::info!(
                queued = user_queued.len(),
                stale = self.stale_queued.len(),
                "Playlist changed; ignoring entries left in Spotify's queue"
            );
        }
        // Reports sent while Soloist is inactive or switching device can be
        // empty, so adopt the first report that lists queued entries. Stale
        // entries are never dropped because a report misses them; they are
        // removed when they are played (or adopted as OxyTune's next track).
        if self.adopt_initial_queue && !user_queued.is_empty() {
            self.adopt_initial_queue = false;
            let playlist: HashSet<&str> = self
                .queue
                .playlist_tracks()
                .iter()
                .map(|track| track.uri.as_str())
                .collect();
            let adopted = adopt_stale(&user_queued, &self.stale_queued, &playlist);
            tracing::info!(
                queued = user_queued.len(),
                adopted = adopted.len(),
                "Recognized earlier OxyTune entries in Spotify's queue"
            );
            self.stale_queued = adopted;
        }
        self.earlier_upcoming = std::mem::replace(&mut self.spotify_upcoming, upcoming);
        self.upcoming_changed_at = Some(Instant::now());
        // Spotify's queue changed: decide again whether OxyTune's next track
        // can be queued (for example after the other app's queue was played).
        self.lookahead_skipped_for = None;
        self.publish();
    }

    /// Starts a background playlist snapshot check unless one is running.
    fn request_sync(&mut self) {
        if self.sync_stopped || self.sync_in_flight {
            return;
        }
        self.sync_in_flight = true;
        let mut sync = self.sync.clone();
        let sender = self.sync_tx.clone();
        tokio::spawn(async move {
            let result = sync.check_for_update().await;
            // The session may have ended meanwhile; its result is then moot.
            let _ = sender.send(Box::new((sync, result)));
        });
    }

    /// Merges a finished snapshot check into the queue. A queued Soloist
    /// lookahead is protected when the result arrives.
    fn apply_sync_result(
        &mut self,
        sync: PlaylistSync,
        result: Result<Option<PlaylistUpdate>, PlaylistError>,
    ) {
        self.sync_in_flight = false;
        self.sync = sync;
        if self.sync_stopped {
            return;
        }
        match result {
            Ok(Some(update)) => {
                let protect_first = self.expected_next_uri.is_some();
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

#[cfg(test)]
mod tests {
    use super::{
        adopt_stale, classify_external_change, foreign_queue, merge_stale, pending_start_matches,
        purged_stale, push_stale, EngineHandle, EngineInit, ExternalChange, NowPlaying,
        SpotifyInit, MAX_STALE_QUEUED,
    };
    use crate::{
        auth::{AuthConfig, Authenticator},
        soloist::{QueueEntry, SoloistConfig, SoloistItem},
    };
    use std::collections::HashSet;

    fn entry(uri: &str, source: &str) -> QueueEntry {
        QueueEntry {
            source: source.to_owned(),
            item: SoloistItem {
                uri: uri.to_owned(),
                ..SoloistItem::default()
            },
        }
    }

    fn uris(entries: &[&QueueEntry]) -> Vec<String> {
        entries.iter().map(|entry| entry.item.uri.clone()).collect()
    }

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

    #[test]
    fn tracks_queued_from_a_phone_are_followed_and_context_hands_back() {
        let upcoming = vec![
            entry("spotify:track:phone", "queue"),
            entry("spotify:track:ctx", "context"),
        ];
        assert_eq!(
            classify_external_change("spotify:track:phone", &upcoming, None, true),
            ExternalChange::Follow { natural: true }
        );
        let context_front = vec![entry("spotify:track:ctx", "context")];
        assert_eq!(
            classify_external_change("spotify:track:ctx", &context_front, None, true),
            ExternalChange::ResumePlaylist
        );
        let autoplay_front = vec![entry("spotify:track:auto", "autoplay")];
        assert_eq!(
            classify_external_change("spotify:track:auto", &autoplay_front, None, true),
            ExternalChange::ResumePlaylist
        );
        // Mid-track, the same context/autoplay front is a pick from the phone.
        assert_eq!(
            classify_external_change("spotify:track:ctx", &context_front, None, false),
            ExternalChange::Follow { natural: false }
        );
        assert_eq!(
            classify_external_change("spotify:track:auto", &autoplay_front, None, false),
            ExternalChange::Follow { natural: false }
        );
    }

    #[test]
    fn a_track_picked_in_another_app_is_followed() {
        let upcoming = vec![entry("spotify:track:ctx", "context")];
        assert_eq!(
            classify_external_change("spotify:track:picked", &upcoming, None, false),
            ExternalChange::Follow { natural: false }
        );
        // Even near the end, a known queue shows that this was a deliberate pick.
        assert_eq!(
            classify_external_change("spotify:track:picked", &upcoming, None, true),
            ExternalChange::Follow { natural: false }
        );
        // With no queue information, a change at the very end is Spotify
        // continuing on its own.
        assert_eq!(
            classify_external_change("spotify:track:auto", &[], None, true),
            ExternalChange::ResumePlaylist
        );
        assert_eq!(
            classify_external_change("spotify:track:picked", &[], None, false),
            ExternalChange::Follow { natural: false }
        );
    }

    #[test]
    fn a_queue_report_that_arrives_first_is_matched_against_the_earlier_queue() {
        let after = vec![entry("spotify:track:after", "context")];
        let before = vec![
            entry("spotify:track:phone", "queue"),
            entry("spotify:track:after", "context"),
        ];
        assert_eq!(
            classify_external_change("spotify:track:phone", &after, Some(&before), false),
            ExternalChange::Follow { natural: true }
        );
        // A playlist tap can land while the previous queue still lists that
        // song as the next context entry. Mid-track, follow it immediately.
        let previous_context = vec![entry("spotify:track:picked", "context")];
        assert_eq!(
            classify_external_change(
                "spotify:track:picked",
                &after,
                Some(&previous_context),
                false
            ),
            ExternalChange::Follow { natural: false }
        );
    }

    #[test]
    fn the_foreign_queue_excludes_oxytune_lookaheads() {
        let upcoming = vec![
            entry("spotify:track:stale", "queue"),
            entry("spotify:track:look", "queue"),
            entry("spotify:track:phone", "queue"),
            entry("spotify:track:stale", "queue"),
            entry("spotify:track:ctx", "context"),
        ];
        let stale = vec!["spotify:track:stale".to_owned()];
        let foreign = foreign_queue(&upcoming, &stale, Some("spotify:track:look"));
        assert_eq!(
            uris(&foreign),
            vec![
                "spotify:track:phone".to_owned(),
                "spotify:track:stale".to_owned()
            ]
        );
        assert!(foreign_queue(&[entry("spotify:track:ctx", "context")], &[], None).is_empty());
    }

    #[test]
    fn queued_playlist_tracks_and_carried_lookaheads_are_adopted_at_startup() {
        let queued = vec![
            "spotify:track:in-playlist".to_owned(),
            "spotify:track:carried".to_owned(),
            "spotify:track:phone".to_owned(),
        ];
        let playlist: HashSet<&str> = ["spotify:track:in-playlist"].into_iter().collect();
        let adopted = adopt_stale(&queued, &["spotify:track:carried".to_owned()], &playlist);
        assert_eq!(
            adopted,
            vec![
                "spotify:track:in-playlist".to_owned(),
                "spotify:track:carried".to_owned()
            ]
        );
    }

    #[test]
    fn merging_stale_entries_counts_each_queued_occurrence_once() {
        let queued = vec!["a".to_owned(), "b".to_owned(), "a".to_owned()];
        let known = vec!["a".to_owned(), "c".to_owned()];
        let mut merged = merge_stale(&queued, &known);
        merged.sort();
        assert_eq!(merged, ["a", "a", "b", "c"]);
        assert!(merge_stale(&[], &[]).is_empty());
    }

    #[test]
    fn a_playlist_change_purges_everything_left_in_spotifys_queue() {
        // The previous playlist left its lookaheads and a track queued from a
        // phone in Spotify's queue. None of them is in the new playlist.
        let upcoming = [
            entry("spotify:track:old-lookahead", "queue"),
            entry("spotify:track:phone-pick", "queue"),
            entry("spotify:track:old-lookahead-2", "queue"),
            entry("spotify:track:context", "context"),
        ];
        let user_queued: Vec<String> = upcoming
            .iter()
            .filter(|entry| entry.is_user_queued())
            .map(|entry| entry.item.uri.clone())
            .collect();
        let carried = vec!["spotify:track:old-lookahead".to_owned()];
        let stale = purged_stale(&user_queued, &carried, true).expect("report is trusted");
        assert_eq!(stale.len(), 3, "each queued entry is stale exactly once");
        // Nothing of the previous queue is shown as Spotify's own queue.
        assert!(foreign_queue(&upcoming, &stale, None).is_empty());
        // Followed tracks from another app would come from that list: purged.
        assert!(stale.iter().any(|uri| uri == "spotify:track:phone-pick"));
    }

    #[test]
    fn an_empty_queue_report_from_another_device_does_not_end_the_purge() {
        let carried = vec!["spotify:track:old-lookahead".to_owned()];
        assert_eq!(purged_stale(&[], &carried, false), None);
        assert_eq!(purged_stale(&[], &carried, true), Some(carried.clone()));
    }

    #[test]
    fn stale_lookaheads_stay_bounded_during_long_sessions() {
        let mut stale = Vec::new();
        for index in 0..(MAX_STALE_QUEUED + 10) {
            push_stale(&mut stale, format!("spotify:track:{index}"));
        }
        assert_eq!(stale.len(), MAX_STALE_QUEUED);
        assert_eq!(stale.first().map(String::as_str), Some("spotify:track:10"));
        assert_eq!(
            stale.last().map(String::as_str),
            Some(format!("spotify:track:{}", MAX_STALE_QUEUED + 9).as_str())
        );
    }

    #[test]
    fn soloist_items_become_displayable_tracks() {
        let track = NowPlaying::from(&SoloistItem {
            uri: "spotify:track:abc123".to_owned(),
            title: String::new(),
            artists: vec!["Artist".to_owned()],
            album: "Album".to_owned(),
            cover_url: Some("https://i.scdn.co/image/x".to_owned()),
            duration_ms: 1000,
        });
        assert_eq!(track.id, "abc123");
        assert_eq!(track.title, "Spotify track");
        assert_eq!(track.artists, vec!["Artist".to_owned()]);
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
        let init = EngineInit::Spotify(Box::new(SpotifyInit {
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
        }));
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
        handle
            .update_preferences(false, std::time::Duration::from_secs(30))
            .await
            .unwrap();
        handle.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
