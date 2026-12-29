//! The engine session that plays local files.
//!
//! It offers the same commands and publishes the same [`PlayerState`] as the
//! Spotify session, using the same queue. The folder is read on a blocking
//! thread at startup and checked again regularly while music plays.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use rand::{rngs::StdRng, SeedableRng};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
    time::{sleep_until, Instant},
};

use super::{
    check_sleep_tracks, now_unix_ms, projected_position, read_saved_state, sleep_duration_secs,
    write_saved_state, EngineCommand, EngineInit, LibraryRescan, LocalInit, MusicSource,
    NowPlaying, PlayerState, SavedPlaybackState, SleepTimerStatus, SAVE_INTERVAL,
};
use crate::{
    local::{
        library::{Library, Listing},
        output::{Player, PlayerCommand, PlayerEvent},
        LocalTrack,
    },
    playlist::PlaylistTrack,
    queue::{QueuedTrack, ShuffledQueue},
};

/// Why the session ended.
pub(super) enum LocalExit {
    Shutdown,
    /// Start again with the same configuration and resume the track.
    Retry,
    Reconfigure {
        init: Box<EngineInit>,
        autoplay: bool,
        resume: bool,
    },
    /// Nothing can be played; the state carries the error to show.
    Fatal(Box<PlayerState>),
}

type ScanOutcome = (Library, Result<Listing, String>);

fn scan(mut library: Library, cancel: Arc<AtomicBool>) -> JoinHandle<ScanOutcome> {
    tokio::task::spawn_blocking(move || {
        let listing = library.scan(&cancel);
        (library, listing)
    })
}

/// Stops a running scan when the session ends.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn error_state(message: String) -> LocalExit {
    tracing::warn!(error = %message, "Local playback is not available");
    LocalExit::Fatal(Box::new(
        PlayerState::error(message).with_source(MusicSource::Local),
    ))
}

/// Runs local playback until it is stopped, reconfigured, or fails.
pub(super) async fn run(
    init: &LocalInit,
    commands: &mut mpsc::UnboundedReceiver<EngineCommand>,
    state_tx: &watch::Sender<PlayerState>,
    autoplay: bool,
    resume: bool,
) -> LocalExit {
    let started = Instant::now();
    state_tx.send_replace(PlayerState::starting().with_source(MusicSource::Local));
    let cancel = Arc::new(AtomicBool::new(false));
    let _cancel_guard = CancelOnDrop(Arc::clone(&cancel));
    let mut init = init.clone();
    let mut scanning = scan(Library::new(&init.folder), Arc::clone(&cancel));
    // A large folder can take a while: stay responsive to Quit and Settings.
    let outcome = loop {
        tokio::select! {
            outcome = &mut scanning => break outcome,
            command = commands.recv() => {
                if let Some(exit) = handle_while_scanning(command, &mut init) {
                    return exit;
                }
            }
        }
    };
    let (library, listing) = match outcome {
        Ok((library, Ok(listing))) => (library, listing),
        Ok((_, Err(message))) => return error_state(message),
        Err(_) => return error_state("Could not read the music folder.".to_owned()),
    };
    if listing.tracks.is_empty() {
        return error_state(empty_folder_message(&init, &listing));
    }
    tracing::info!(
        tracks = listing.tracks.len(),
        unreadable = listing.unreadable,
        need_ffmpeg = listing.need_ffmpeg,
        startup_ms = started.elapsed().as_millis() as u64,
        "Local playback engine is ready"
    );
    let Some(mut session) = Session::new(&init, library, listing, cancel, state_tx.clone(), resume)
    else {
        return error_state("The music folder has no playable file.".to_owned());
    };
    if autoplay || session.resume_playing {
        session.play_current();
    }
    session.publish();
    session.save(true);
    session.run(commands).await
}

fn handle_while_scanning(
    command: Option<EngineCommand>,
    init: &mut LocalInit,
) -> Option<LocalExit> {
    let busy = || "OxyTune is still reading your music folder.".to_owned();
    match command {
        None => return Some(LocalExit::Shutdown),
        Some(EngineCommand::Shutdown(reply)) => {
            let _ = reply.send(Ok(()));
            return Some(LocalExit::Shutdown);
        }
        Some(EngineCommand::Reconfigure(next, reply)) => {
            let _ = reply.send(Ok(()));
            return Some(LocalExit::Reconfigure {
                init: next,
                autoplay: false,
                resume: false,
            });
        }
        Some(EngineCommand::Retry(reply)) => {
            let _ = reply.send(Ok(()));
        }
        Some(EngineCommand::UpdatePreferences {
            remember_volume,
            poll_interval,
            reply,
        }) => {
            init.remember_volume = remember_volume;
            init.poll_interval = poll_interval;
            let _ = reply.send(Ok(()));
        }
        Some(EngineCommand::SetShuffle(enabled, reply)) => {
            init.shuffle_enabled = enabled;
            let _ = reply.send(Ok(()));
        }
        Some(
            EngineCommand::PlayPause(reply)
            | EngineCommand::Next(reply)
            | EngineCommand::Previous(reply)
            | EngineCommand::SetVolume(_, reply)
            | EngineCommand::Seek(_, reply)
            | EngineCommand::PlayPlaylistTrack(_, reply)
            | EngineCommand::SetSleepDuration(_, reply)
            | EngineCommand::SetSleepTracks(_, reply)
            | EngineCommand::ClearSleepTimer(reply),
        ) => {
            let _ = reply.send(Err(busy()));
        }
        Some(
            EngineCommand::GetUpNext(reply)
            | EngineCommand::GetPlaylistTracks(reply)
            | EngineCommand::MoveUpcoming(_, _, reply)
            | EngineCommand::PlayUpcoming(_, reply)
            | EngineCommand::MakeUpcomingNext(_, reply),
        ) => {
            let _ = reply.send(Err(busy()));
        }
        Some(EngineCommand::RescanLibrary(reply)) => {
            let _ = reply.send(Err(busy()));
        }
    }
    None
}

fn files(count: usize) -> String {
    format!("{count} audio file{}", if count == 1 { "" } else { "s" })
}

fn empty_folder_message(init: &LocalInit, listing: &Listing) -> String {
    let folder = init.folder.display();
    if listing.need_ffmpeg > 0 {
        format!(
            "{} in {folder} can only be played with FFmpeg. Install FFmpeg, then press Retry.",
            files(listing.need_ffmpeg)
        )
    } else if listing.unreadable > 0 {
        format!(
            "{folder} contains {}, but none can be read. Choose another folder in Settings.",
            files(listing.unreadable)
        )
    } else {
        format!("No audio files were found in {folder}. Choose another folder in Settings.")
    }
}

/// Tells the user about skipped files, once per listing.
fn listing_notice(listing: &Listing) -> Option<String> {
    let mut parts = Vec::new();
    if listing.need_ffmpeg > 0 {
        parts.push(format!(
            "{} need{} FFmpeg, which is not installed.",
            files(listing.need_ffmpeg),
            if listing.need_ffmpeg == 1 { "s" } else { "" }
        ));
    }
    if listing.unreadable > 0 {
        parts.push(format!("{} could not be read.", files(listing.unreadable)));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

enum Wake {
    Command(Option<EngineCommand>),
    Player(PlayerEvent),
    Poll,
    Scanned(Box<ScanOutcome>),
    ScanFailed,
    SleepTimer,
    Save,
}

struct Session {
    folder: PathBuf,
    /// Taken while a rescan runs.
    library: Option<Library>,
    scanning: Option<JoinHandle<ScanOutcome>>,
    /// Refresh requests that wait for the folder to be read.
    rescan_waiters: Vec<oneshot::Sender<Result<LibraryRescan, String>>>,
    /// A refresh was requested while an older scan was running; that scan
    /// may have passed the new files already, so another one follows it.
    rescan_again: bool,
    /// Changes merged since the first waiting request: added, removed.
    rescan_changes: (usize, usize),
    cancel: Arc<AtomicBool>,
    files: HashMap<String, Arc<LocalTrack>>,
    queue: ShuffledQueue,
    rng: StdRng,
    /// Started by the first playback, so nothing holds the audio device
    /// before that.
    player: Option<Player>,
    player_tx: mpsc::UnboundedSender<PlayerEvent>,
    player_rx: mpsc::UnboundedReceiver<PlayerEvent>,
    last_token: u64,
    /// Start loaded in the player; `None` while a track is only prepared.
    loaded: Option<u64>,
    /// Lookahead given to the player: its token and URI.
    queued_next: Option<(u64, String)>,
    /// The player asked for a next track and got no answer yet.
    next_wanted: bool,
    /// Where the prepared track will start.
    prepared_position: u64,
    failed_in_a_row: usize,
    resume_playing: bool,
    poll_interval: Duration,
    next_poll: Instant,
    state: PlayerState,
    state_tx: watch::Sender<PlayerState>,
    state_path: PathBuf,
    remember_volume: bool,
    last_saved_at: Instant,
    last_saved: Option<(String, String)>,
    save_deadline: Option<Instant>,
    sleep_timer: Option<SleepTimerStatus>,
    sleep_deadline: Option<Instant>,
}

fn index_files(tracks: &[LocalTrack]) -> HashMap<String, Arc<LocalTrack>> {
    tracks
        .iter()
        .map(|file| (file.track.uri.clone(), Arc::new(file.clone())))
        .collect()
}

fn queue_tracks(tracks: &[LocalTrack]) -> Vec<PlaylistTrack> {
    tracks.iter().map(|file| file.track.clone()).collect()
}

impl Session {
    fn new(
        init: &LocalInit,
        library: Library,
        listing: Listing,
        cancel: Arc<AtomicBool>,
        state_tx: watch::Sender<PlayerState>,
        resume: bool,
    ) -> Option<Self> {
        let saved = read_saved_state(&init.state_path);
        let volume = saved
            .as_ref()
            .filter(|_| init.remember_volume)
            .and_then(|saved| saved.volume)
            .unwrap_or(40)
            .min(100);
        let mut rng = StdRng::from_entropy();
        let mut queue = ShuffledQueue::new_with_shuffle(
            queue_tracks(&listing.tracks),
            &mut rng,
            init.shuffle_enabled,
        );
        let mut current = queue.next(&mut rng)?;
        let mut prepared_position = 0;
        let mut resume_playing = false;
        if let Some(saved) = saved.filter(|_| resume) {
            if saved
                .last_track_uri
                .as_deref()
                .is_some_and(|uri| queue.resume_at_uri(uri))
            {
                current = queue.current().cloned().unwrap_or(current);
                prepared_position = saved.position_ms.min(current.track.duration_ms);
                resume_playing = saved.was_playing;
            }
        }
        let (player_tx, player_rx) = mpsc::unbounded_channel();
        let mut state = PlayerState::starting().with_source(MusicSource::Local);
        state.status = "paused".to_owned();
        state.volume = volume;
        state.position_ms = prepared_position;
        state.position_timestamp_ms = now_unix_ms();
        state.library_notice = listing_notice(&listing);
        let now = Instant::now();
        let mut session = Self {
            folder: init.folder.clone(),
            library: Some(library),
            scanning: None,
            rescan_waiters: Vec::new(),
            rescan_again: false,
            rescan_changes: (0, 0),
            cancel,
            files: index_files(&listing.tracks),
            queue,
            rng,
            player: None,
            player_tx,
            player_rx,
            last_token: 0,
            loaded: None,
            queued_next: None,
            next_wanted: false,
            prepared_position,
            failed_in_a_row: 0,
            resume_playing,
            poll_interval: init.poll_interval,
            next_poll: now + init.poll_interval,
            state,
            state_tx,
            state_path: init.state_path.clone(),
            remember_volume: init.remember_volume,
            last_saved_at: now,
            last_saved: None,
            save_deadline: None,
            sleep_timer: None,
            sleep_deadline: None,
        };
        session.show(&current.track);
        Some(session)
    }

    async fn run(&mut self, commands: &mut mpsc::UnboundedReceiver<EngineCommand>) -> LocalExit {
        loop {
            let poll_enabled = self.scanning.is_none() && self.is_playing();
            let next_poll = self.next_poll;
            let sleep_deadline = self.sleep_deadline;
            let save_deadline = self.save_deadline;
            let wake = tokio::select! {
                command = commands.recv() => Wake::Command(command),
                Some(event) = self.player_rx.recv() => Wake::Player(event),
                _ = sleep_until(next_poll), if poll_enabled => Wake::Poll,
                outcome = async { self.scanning.as_mut().expect("guarded").await }, if self.scanning.is_some() => {
                    match outcome {
                        Ok(outcome) => Wake::Scanned(Box::new(outcome)),
                        Err(_) => Wake::ScanFailed,
                    }
                }
                _ = sleep_until(sleep_deadline.unwrap_or_else(Instant::now)), if sleep_deadline.is_some() => Wake::SleepTimer,
                _ = sleep_until(save_deadline.unwrap_or_else(Instant::now)), if save_deadline.is_some() => Wake::Save,
            };
            match wake {
                Wake::Command(None) => return LocalExit::Shutdown,
                Wake::Command(Some(command)) => {
                    if let Some(exit) = self.handle_command(command) {
                        return exit;
                    }
                }
                Wake::Player(event) => {
                    if let Err(message) = self.handle_player_event(event) {
                        return self.fatal(message);
                    }
                }
                Wake::Poll => self.start_scan(),
                Wake::Scanned(outcome) => {
                    self.scanning = None;
                    let (library, listing) = *outcome;
                    self.library = Some(library);
                    let merged = listing.and_then(|listing| self.merge_listing(listing));
                    if let Err(error) = &merged {
                        tracing::warn!(%error, "Could not check the music folder; it will be retried");
                    }
                    self.finish_rescan(merged);
                }
                Wake::ScanFailed => {
                    self.scanning = None;
                    self.library = Some(Library::new(&self.folder));
                    self.finish_rescan(Err("Could not read the music folder.".to_owned()));
                }
                Wake::SleepTimer => {
                    self.clear_sleep();
                    self.pause();
                    self.publish();
                }
                Wake::Save => {
                    self.save_deadline = None;
                    self.save(true);
                }
            }
        }
    }

    fn fatal(&mut self, message: String) -> LocalExit {
        tracing::warn!(error = %message, "Local playback stopped");
        self.save(true);
        let mut state = self.state.clone();
        state.status = "error".to_owned();
        state.error = Some(message);
        state.speed = 0.0;
        LocalExit::Fatal(Box::new(state))
    }

    fn handle_command(&mut self, command: EngineCommand) -> Option<LocalExit> {
        match command {
            EngineCommand::PlayPause(reply) => {
                if self.is_playing() {
                    self.pause();
                } else {
                    self.play_current();
                }
                self.publish();
                let _ = reply.send(Ok(()));
            }
            EngineCommand::Next(reply) => {
                let result = match self.queue.next(&mut self.rng) {
                    Some(entry) => {
                        self.advance_to(entry);
                        Ok(())
                    }
                    None => Err("The music queue is empty.".to_owned()),
                };
                let _ = reply.send(result);
            }
            EngineCommand::Previous(reply) => {
                match self.queue.previous() {
                    Some(entry) => self.start(&entry, 0),
                    // At the start of history, restart the current track.
                    None => self.seek(0),
                }
                self.publish();
                let _ = reply.send(Ok(()));
            }
            EngineCommand::SetVolume(volume, reply) => {
                let volume = volume.min(100);
                self.state.volume = volume;
                self.send(PlayerCommand::Volume(volume));
                self.publish();
                let _ = reply.send(Ok(()));
            }
            EngineCommand::Seek(position_ms, reply) => {
                self.seek(position_ms);
                self.publish();
                let _ = reply.send(Ok(()));
            }
            EngineCommand::SetShuffle(enabled, reply) => {
                self.queue.set_shuffle(enabled, &mut self.rng);
                self.refresh_next();
                self.publish();
                let _ = reply.send(Ok(()));
            }
            EngineCommand::GetUpNext(reply) => {
                let _ = reply.send(Ok(self.up_next()));
            }
            EngineCommand::GetPlaylistTracks(reply) => {
                let tracks = self.queue.playlist_tracks();
                let _ = reply.send(Ok(tracks.iter().map(NowPlaying::from).collect()));
            }
            EngineCommand::MoveUpcoming(from, to, reply) => {
                let result = if self.queue.move_upcoming(from, to) {
                    self.refresh_next();
                    Ok(self.up_next())
                } else {
                    Err("That queue move is no longer available.".to_owned())
                };
                let _ = reply.send(result);
            }
            EngineCommand::PlayUpcoming(index, reply) => {
                let result = match self.queue.play_upcoming(index) {
                    Some(entry) => {
                        self.start(&entry, 0);
                        self.publish();
                        Ok(self.up_next())
                    }
                    None => Err("That track is no longer available in Up next.".to_owned()),
                };
                let _ = reply.send(result);
            }
            EngineCommand::MakeUpcomingNext(uri, reply) => {
                let result = if self.queue.make_upcoming_next(&uri) {
                    self.refresh_next();
                    Ok(self.up_next())
                } else {
                    Err("That track cannot be queued next right now.".to_owned())
                };
                let _ = reply.send(result);
            }
            EngineCommand::PlayPlaylistTrack(uri, reply) => {
                let result = match self.queue.play_playlist_track(&uri, &mut self.rng) {
                    Some(entry) => {
                        self.start(&entry, 0);
                        self.publish();
                        Ok(())
                    }
                    None => Err("That track is no longer in the music folder.".to_owned()),
                };
                let _ = reply.send(result);
            }
            EngineCommand::SetSleepDuration(minutes, reply) => {
                let _ = reply.send(sleep_duration_secs(minutes).map(|seconds| {
                    self.sleep_deadline = Some(Instant::now() + Duration::from_secs(seconds));
                    self.sleep_timer = Some(SleepTimerStatus::Duration {
                        ends_at_unix_ms: now_unix_ms().saturating_add(seconds * 1000),
                    });
                    self.publish();
                }));
            }
            EngineCommand::SetSleepTracks(tracks, reply) => {
                let _ = reply.send(check_sleep_tracks(tracks).map(|()| {
                    self.sleep_deadline = None;
                    self.sleep_timer = Some(SleepTimerStatus::Tracks { remaining: tracks });
                    self.refresh_next();
                    self.publish();
                }));
            }
            EngineCommand::ClearSleepTimer(reply) => {
                self.clear_sleep();
                self.answer_next();
                self.publish();
                let _ = reply.send(Ok(()));
            }
            EngineCommand::RescanLibrary(reply) => {
                self.rescan_waiters.push(reply);
                if self.scanning.is_some() {
                    self.rescan_again = true;
                } else {
                    self.start_scan();
                }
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
                self.save(true);
                let _ = reply.send(Ok(()));
            }
            EngineCommand::Retry(reply) => {
                self.save(true);
                let _ = reply.send(Ok(()));
                return Some(LocalExit::Retry);
            }
            EngineCommand::Reconfigure(next, reply) => {
                let same_folder = matches!(
                    next.as_ref(),
                    EngineInit::Local(next) if next.folder == self.folder
                );
                let new_folder = matches!(next.as_ref(), EngineInit::Local(_)) && !same_folder;
                let was_playing = self.is_playing();
                self.save(true);
                let _ = reply.send(Ok(()));
                return Some(LocalExit::Reconfigure {
                    init: next,
                    autoplay: new_folder && was_playing,
                    resume: same_folder,
                });
            }
            EngineCommand::Shutdown(reply) => {
                self.save(true);
                let _ = reply.send(Ok(()));
                return Some(LocalExit::Shutdown);
            }
        }
        None
    }

    fn handle_player_event(&mut self, event: PlayerEvent) -> Result<(), String> {
        match event {
            PlayerEvent::Position {
                token,
                position_ms,
                playing,
            } if self.loaded == Some(token) => {
                self.set_position(position_ms, playing);
                if playing {
                    self.failed_in_a_row = 0;
                }
                self.publish();
                if !playing {
                    self.save(true);
                }
            }
            PlayerEvent::NeedNext { token } if self.loaded == Some(token) => {
                self.next_wanted = true;
                self.answer_next();
            }
            PlayerEvent::Advanced { token } => {
                let Some((_, uri)) = self.queued_next.take_if(|(next, _)| *next == token) else {
                    return Ok(());
                };
                self.next_wanted = false;
                let Some(entry) = self.queue.next(&mut self.rng) else {
                    return Ok(());
                };
                if entry.track.uri == uri {
                    self.loaded = Some(token);
                    self.show(&entry.track);
                    self.set_position(0, true);
                    // The timer may have been set after the lookahead started.
                    if self.sleep_after_boundary() {
                        self.prepare(&entry);
                    }
                    self.publish();
                } else {
                    self.advance_to(entry);
                }
            }
            PlayerEvent::Finished { token } if self.loaded == Some(token) => {
                if let Some(entry) = self.queue.next(&mut self.rng) {
                    self.advance_to(entry);
                }
            }
            PlayerEvent::Failed { token, message } if self.loaded == Some(token) => {
                tracing::warn!(
                    file = self.state.track.as_ref().map_or("", |track| track.uri.as_str()),
                    error = %message,
                    "Skipping a file that cannot be played"
                );
                if !self.folder.is_dir() {
                    return Err(format!(
                        "The music folder {} is not available. Reconnect the drive, then press Retry.",
                        self.folder.display()
                    ));
                }
                self.failed_in_a_row += 1;
                if self.failed_in_a_row >= self.queue.len().max(1) {
                    return Err(format!("None of the files can be played: {message}"));
                }
                if let Some(entry) = self.queue.next(&mut self.rng) {
                    self.advance_to(entry);
                }
            }
            PlayerEvent::DeviceLost { token, message } if self.loaded == Some(token) => {
                return Err(format!(
                    "{message} Connect or enable an audio output, then press Retry."
                ));
            }
            // About a track that was replaced in the meantime.
            _ => {}
        }
        Ok(())
    }

    // Playback ------------------------------------------------------------------

    fn is_playing(&self) -> bool {
        matches!(self.state.status.as_str(), "playing" | "buffering")
    }

    fn send(&self, command: PlayerCommand) {
        if let Some(player) = &self.player {
            player.send(command);
        }
    }

    fn next_token(&mut self) -> u64 {
        self.last_token += 1;
        self.last_token
    }

    /// Shows a track without playing it.
    fn show(&mut self, track: &PlaylistTrack) {
        self.state.track = Some(NowPlaying::from(track));
        self.state.file_format = self.files.get(&track.uri).map(|file| file.format.clone());
        self.state.error = None;
    }

    fn set_position(&mut self, position_ms: u64, playing: bool) {
        self.state.position_ms = position_ms;
        self.state.position_timestamp_ms = now_unix_ms();
        self.state.speed = if playing { 1.0 } else { 0.0 };
        self.state.status = if playing { "playing" } else { "paused" }.to_owned();
        self.state.is_active = playing;
    }

    fn start(&mut self, entry: &QueuedTrack, start_ms: u64) {
        self.show(&entry.track);
        self.set_position(start_ms, false);
        self.queued_next = None;
        self.next_wanted = false;
        self.loaded = None;
        self.prepared_position = start_ms;
        let token = self.next_token();
        let Some(track) = self.files.get(&entry.track.uri).cloned() else {
            return;
        };
        if self.player.is_none() {
            match Player::spawn(self.player_tx.clone(), self.state.volume) {
                Ok(player) => self.player = Some(player),
                Err(message) => {
                    tracing::warn!(error = %message, "Could not start the audio player");
                    return;
                }
            }
        }
        self.loaded = Some(token);
        self.state.status = "buffering".to_owned();
        self.state.is_active = true;
        self.send(PlayerCommand::Load {
            token,
            track,
            start_ms,
        });
    }

    /// Shows a track, paused at its start.
    fn prepare(&mut self, entry: &QueuedTrack) {
        self.send(PlayerCommand::Pause);
        self.loaded = None;
        self.queued_next = None;
        self.next_wanted = false;
        self.prepared_position = 0;
        self.show(&entry.track);
        self.set_position(0, false);
    }

    /// Moves on to `entry` after a natural end or a manual Next.
    fn advance_to(&mut self, entry: QueuedTrack) {
        if self.sleep_after_boundary() {
            self.prepare(&entry);
        } else {
            self.start(&entry, 0);
        }
        self.publish();
    }

    /// Counts a track boundary; true when the sleep timer pauses here.
    fn sleep_after_boundary(&mut self) -> bool {
        let Some(SleepTimerStatus::Tracks { remaining }) = &mut self.sleep_timer else {
            return false;
        };
        *remaining = remaining.saturating_sub(1);
        if *remaining > 0 {
            return false;
        }
        self.clear_sleep();
        true
    }

    fn clear_sleep(&mut self) {
        self.sleep_deadline = None;
        self.sleep_timer = None;
    }

    fn play_current(&mut self) {
        if self.loaded.is_some() {
            self.send(PlayerCommand::Play);
            self.set_position(self.state.position_ms, true);
        } else if let Some(entry) = self.queue.current().cloned() {
            self.start(&entry, self.prepared_position);
        }
    }

    fn pause(&mut self) {
        if self.is_playing() {
            self.set_position(projected_position(&self.state), false);
            self.send(PlayerCommand::Pause);
        }
    }

    fn seek(&mut self, position_ms: u64) {
        let duration = self
            .state
            .track
            .as_ref()
            .map_or(0, |track| track.duration_ms);
        let target = if duration > 0 {
            position_ms.min(duration)
        } else {
            position_ms
        };
        if self.loaded.is_some() {
            // The player drops its lookahead and asks for it again.
            self.queued_next = None;
            self.next_wanted = false;
            self.send(PlayerCommand::Seek(target));
        } else {
            self.prepared_position = target;
        }
        self.state.position_ms = target;
        self.state.position_timestamp_ms = now_unix_ms();
    }

    // Lookahead -----------------------------------------------------------------

    /// Gives the player the next track, so it follows without a gap.
    fn answer_next(&mut self) {
        // A timer that ends here pauses on the next track: let this one end.
        let sleeping = matches!(
            self.sleep_timer,
            Some(SleepTimerStatus::Tracks { remaining: 0 | 1 })
        );
        if !self.next_wanted || sleeping {
            return;
        }
        let Some(uri) = self
            .queue
            .peek_next(&mut self.rng)
            .map(|entry| entry.track.uri.clone())
        else {
            return;
        };
        let Some(track) = self.files.get(&uri).cloned() else {
            return;
        };
        self.next_wanted = false;
        let token = self.next_token();
        self.queued_next = Some((token, uri));
        self.send(PlayerCommand::SetNext { token, track });
    }

    /// The upcoming order changed: replace a lookahead that is now wrong.
    fn refresh_next(&mut self) {
        if self.queued_next.take().is_some() {
            // The player asks again if it still needs one.
            self.send(PlayerCommand::ClearNext);
        }
    }

    // Folder changes ---------------------------------------------------------------

    /// Reads the folder again on a blocking thread, unless that is running.
    fn start_scan(&mut self) {
        if self.scanning.is_some() {
            return;
        }
        self.next_poll = Instant::now() + self.poll_interval;
        let library = self
            .library
            .take()
            .unwrap_or_else(|| Library::new(&self.folder));
        self.scanning = Some(scan(library, Arc::clone(&self.cancel)));
    }

    /// Answers the refresh requests once a scan that started after them ends.
    fn finish_rescan(&mut self, merged: Result<(usize, usize), String>) {
        if self.rescan_waiters.is_empty() {
            return;
        }
        if let Ok((added, removed)) = merged {
            self.rescan_changes.0 += added;
            self.rescan_changes.1 += removed;
        }
        if std::mem::take(&mut self.rescan_again) {
            self.start_scan();
            return;
        }
        let (added, removed) = std::mem::take(&mut self.rescan_changes);
        let result = merged.map(|_| LibraryRescan {
            added,
            removed,
            tracks: self.queue.playlist_tracks().len(),
        });
        for reply in self.rescan_waiters.drain(..) {
            let _ = reply.send(result.clone());
        }
    }

    /// Merges a new listing into the queue; returns the files added and
    /// removed.
    fn merge_listing(&mut self, listing: Listing) -> Result<(usize, usize), String> {
        if listing.tracks.is_empty() {
            // Most likely an unplugged drive; keep the queue for its return.
            return Err(format!(
                "No audio files were found in {}; the current queue was kept.",
                self.folder.display()
            ));
        }
        let tracks = queue_tracks(&listing.tracks);
        let notice = listing_notice(&listing);
        if tracks == self.queue.playlist_tracks() && notice == self.state.library_notice {
            return Ok((0, 0));
        }
        let (added, removed) = {
            let old: HashSet<&str> = self
                .queue
                .playlist_tracks()
                .iter()
                .map(|track| track.uri.as_str())
                .collect();
            let new: HashSet<&str> = tracks.iter().map(|track| track.uri.as_str()).collect();
            (new.difference(&old).count(), old.difference(&new).count())
        };
        // Keep the playing file known even when it was removed.
        let current = self
            .queue
            .current()
            .and_then(|entry| self.files.get(&entry.track.uri).cloned());
        self.files = index_files(&listing.tracks);
        if let Some(current) = current {
            self.files
                .entry(current.track.uri.clone())
                .or_insert(current);
        }
        let report = self.queue.sync_playlist(tracks, &mut self.rng, false);
        tracing::info!(
            added = report.added,
            removed = report.removed,
            remaining = report.remaining,
            "The music folder changed; merged it into the remaining queue"
        );
        self.state.library_notice = notice;
        self.refresh_next();
        self.publish();
        Ok((added, removed))
    }

    // State -------------------------------------------------------------------------

    fn up_next(&self) -> Vec<NowPlaying> {
        self.queue
            .upcoming_entries()
            .map(|entry| NowPlaying::from(&entry.track))
            .collect()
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
        self.save(false);
    }

    /// Writes the session file: at once when the track or status changed or
    /// when `force` is set, otherwise at most every few seconds.
    fn save(&mut self, force: bool) {
        let uri = self
            .state
            .track
            .as_ref()
            .map(|track| track.uri.clone())
            .unwrap_or_default();
        let key = (uri.clone(), self.state.status.clone());
        let now = Instant::now();
        if !force
            && self.last_saved.as_ref() == Some(&key)
            && now.saturating_duration_since(self.last_saved_at) < SAVE_INTERVAL
        {
            self.save_deadline
                .get_or_insert(self.last_saved_at + SAVE_INTERVAL);
            return;
        }
        self.save_deadline = None;
        let saved = SavedPlaybackState {
            last_track_uri: Some(uri),
            position_ms: projected_position(&self.state),
            was_playing: self.is_playing(),
            volume: self.remember_volume.then_some(self.state.volume),
        };
        match write_saved_state(&self.state_path, &saved) {
            Ok(()) => {
                self.last_saved_at = now;
                self.last_saved = Some(key);
            }
            Err(error) => tracing::warn!(
                path = %self.state_path.display(),
                %error,
                "Could not save the local playback state"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::EngineHandle, local::test_files::write_wav};
    use std::path::Path;

    /// The fake test device plays far faster than real time, so a "track" of
    /// a few seconds lasts a fraction of one.
    const RATE: u32 = 8_000;

    fn add_track(folder: &Path, name: &str, seconds: f64) {
        let samples = vec![1_000_i16; (f64::from(RATE) * seconds) as usize];
        write_wav(&folder.join(name), RATE, &samples);
    }

    fn init(folder: &Path) -> LocalInit {
        LocalInit {
            folder: folder.join("music"),
            poll_interval: Duration::from_secs(90),
            resume_on_launch: true,
            remember_volume: true,
            state_path: folder.join("local-state.json"),
            shuffle_enabled: false,
        }
    }

    /// A folder with files `1.wav`..; the first is short, the others long.
    fn music(seconds: &[f64]) -> (tempfile::TempDir, LocalInit) {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("music")).unwrap();
        for (index, seconds) in seconds.iter().enumerate() {
            add_track(
                &folder.path().join("music"),
                &format!("{}.wav", index + 1),
                *seconds,
            );
        }
        let init = init(folder.path());
        (folder, init)
    }

    async fn until(
        handle: &EngineHandle,
        what: &str,
        check: impl Fn(&PlayerState) -> bool,
    ) -> PlayerState {
        let mut state = handle.subscribe();
        let result = tokio::time::timeout(
            Duration::from_secs(15),
            state.wait_for(|state| check(state)),
        );
        let reached = match result.await {
            Ok(Ok(state)) => Some(state.clone()),
            _ => None,
        };
        reached.unwrap_or_else(|| panic!("no {what}: {:?}", handle.snapshot()))
    }

    fn title(state: &PlayerState) -> &str {
        state
            .track
            .as_ref()
            .map_or("", |track| track.title.as_str())
    }

    async fn ready(init: &LocalInit) -> EngineHandle {
        let handle = EngineHandle::spawn(EngineInit::Local(init.clone()));
        until(&handle, "the engine", |state| state.track.is_some()).await;
        handle
    }

    #[tokio::test]
    async fn plays_the_folder_in_order_and_shows_the_real_format() {
        let (_folder, init) = music(&[3.0, 3.0, 600.0]);
        let handle = ready(&init).await;
        let state = handle.snapshot();
        assert_eq!((state.status.as_str(), title(&state)), ("paused", "1"));
        assert_eq!(state.source, Some(MusicSource::Local));
        let format = state.file_format.unwrap();
        assert_eq!(format.codec, "WAV");
        assert_eq!(format.bit_depth, Some(16));
        assert_eq!(format.sample_rate_hz, Some(RATE));
        let titles: Vec<String> = handle
            .up_next()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        assert_eq!(titles, ["2", "3"]);

        handle.play_pause().await.unwrap();
        until(&handle, "track 2", |state| {
            title(state) == "2" && state.status == "playing"
        })
        .await;
        until(&handle, "track 3", |state| {
            title(state) == "3" && state.status == "playing"
        })
        .await;
        handle.previous().await.unwrap();
        assert_eq!(title(&handle.snapshot()), "2");
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn pause_and_seek_are_exact_and_survive_a_restart() {
        let (_folder, init) = music(&[600.0, 600.0]);
        let handle = ready(&init).await;
        handle.next().await.unwrap();
        until(&handle, "playback", |state| state.status == "playing").await;
        handle.play_pause().await.unwrap();
        handle.seek(123_000).await.unwrap();
        handle.set_volume(55).await.unwrap();
        until(&handle, "the seek", |state| {
            state.position_ms == 123_000 && state.status == "paused"
        })
        .await;
        handle.shutdown().await.unwrap();

        let handle = ready(&init).await;
        let state = handle.snapshot();
        assert_eq!(title(&state), "2");
        assert_eq!((state.position_ms, state.volume), (123_000, 55));
        assert_eq!(state.status, "paused");
        handle.play_pause().await.unwrap();
        let state = until(&handle, "resumed playback", |state| {
            state.status == "playing"
        })
        .await;
        assert!((123_000..200_000).contains(&state.position_ms));
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn retry_keeps_the_track_and_the_shuffle_mode() {
        let (_folder, init) = music(&[600.0, 600.0]);
        let handle = ready(&init).await;
        handle.next().await.unwrap();
        handle.set_shuffle(true).await.unwrap();
        // Timers end with the session, which tells the new one apart.
        handle.set_sleep_timer_duration(60).await.unwrap();
        handle.retry().await.unwrap();
        let state = until(&handle, "the restart", |state| {
            state.track.is_some() && state.sleep_timer.is_none()
        })
        .await;
        assert_eq!(title(&state), "2");
        assert!(state.shuffle_enabled);
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_queue_change_near_the_end_is_respected() {
        let (_folder, init) = music(&[1.5, 600.0, 600.0]);
        let handle = ready(&init).await;
        handle.play_pause().await.unwrap();
        // 1.5 s fits the buffer: the lookahead is already decided by now.
        until(&handle, "playback", |state| state.status == "playing").await;
        handle.make_upcoming_next("local:3.wav").await.unwrap();
        until(&handle, "track 3", |state| {
            title(state) == "3" && state.status == "playing"
        })
        .await;
        let titles: Vec<String> = handle
            .up_next()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        assert_eq!(titles, ["2"]);
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn the_track_sleep_timer_pauses_at_the_next_track() {
        let (_folder, init) = music(&[3.0, 600.0]);
        let handle = ready(&init).await;
        handle.set_sleep_timer_tracks(1).await.unwrap();
        handle.play_pause().await.unwrap();
        let state = until(&handle, "the sleep pause", |state| title(state) == "2").await;
        assert_eq!((state.status.as_str(), state.position_ms), ("paused", 0));
        assert!(state.sleep_timer.is_none());
        handle.play_pause().await.unwrap();
        until(&handle, "playback again", |state| state.status == "playing").await;
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn new_files_join_the_queue_while_playing() {
        let (folder, mut init) = music(&[600.0]);
        init.poll_interval = Duration::from_millis(50);
        let handle = ready(&init).await;
        handle.play_pause().await.unwrap();
        add_track(&folder.path().join("music"), "2.wav", 600.0);
        let state = until(&handle, "the new file", |state| state.queue_len == 2).await;
        assert_eq!(title(&state), "1");
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_requested_refresh_finds_new_and_removed_files_while_paused() {
        let (folder, init) = music(&[600.0, 600.0]);
        let music = folder.path().join("music");
        let handle = ready(&init).await;
        assert_eq!(
            handle.rescan_library().await.unwrap(),
            LibraryRescan {
                added: 0,
                removed: 0,
                tracks: 2
            }
        );

        add_track(&music, "3.wav", 600.0);
        add_track(&music, "4.wav", 600.0);
        std::fs::remove_file(music.join("2.wav")).unwrap();
        // Two requests at once: the second one waits for a scan of its own.
        let (first, second) = tokio::join!(handle.rescan_library(), handle.rescan_library());
        let expected = LibraryRescan {
            added: 2,
            removed: 1,
            tracks: 3,
        };
        assert_eq!(first.unwrap(), expected);
        assert_eq!(second.unwrap(), expected);
        let state = handle.snapshot();
        assert_eq!(state.queue_len, 3);
        assert_eq!(state.status, "paused");
        assert_eq!(title(&state), "1");
        let titles: Vec<String> = handle
            .playlist_tracks()
            .await
            .unwrap()
            .into_iter()
            .map(|track| track.title)
            .collect();
        assert_eq!(titles, ["1", "3", "4"]);

        // An emptied folder keeps the queue and says so.
        for name in ["1.wav", "3.wav", "4.wav"] {
            std::fs::remove_file(music.join(name)).unwrap();
        }
        let error = handle.rescan_library().await.unwrap_err();
        assert!(error.contains("the current queue was kept"), "{error}");
        assert_eq!(handle.snapshot().queue_len, 3);
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn damaged_files_are_skipped_during_playback() {
        let (folder, init) = music(&[600.0, 600.0, 600.0]);
        let handle = ready(&init).await;
        std::fs::write(folder.path().join("music/2.wav"), b"damaged meanwhile").unwrap();
        handle.next().await.unwrap();
        until(&handle, "track 3", |state| {
            title(state) == "3" && state.status == "playing"
        })
        .await;
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn choosing_a_source_and_a_usable_folder() {
        let (_folder, usable) = music(&[600.0]);
        let empty = tempfile::tempdir().unwrap();
        std::fs::create_dir(empty.path().join("music")).unwrap();
        std::fs::write(empty.path().join("music/film.mkv"), b"video").unwrap();

        let handle = EngineHandle::spawn(EngineInit::ChooseSource);
        until(&handle, "the choice", |state| state.status == "choosing").await;
        assert!(handle.play_pause().await.is_err());
        handle
            .reconfigure(EngineInit::Local(init(empty.path())))
            .await
            .unwrap();
        let state = until(&handle, "the error", |state| state.status == "error").await;
        assert!(state.error.unwrap().contains("No audio files"));
        handle.reconfigure(EngineInit::Local(usable)).await.unwrap();
        until(&handle, "the usable folder", |state| {
            state.status == "paused"
        })
        .await;
        handle.reconfigure(EngineInit::ChooseSource).await.unwrap();
        until(&handle, "the choice again", |state| {
            state.status == "choosing"
        })
        .await;
        handle.shutdown().await.unwrap();
    }
}
