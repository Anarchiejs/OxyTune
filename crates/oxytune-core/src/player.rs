//! Playback runtime and its backend boundary.
//!
//! The runtime owns the reversible shuffled walk, polls for playlist changes
//! while a track is playing, and merges changed listings into the remaining
//! queue without interrupting the current track. The concrete backend is
//! [`crate::soloist::SoloistBackend`]; tests use a scripted fake backend and
//! fake playlist source without Spotify, audio devices, or real time.

use std::time::Duration;

use async_trait::async_trait;
use rand::Rng;
use thiserror::Error;
use tokio::time::{sleep_until, Instant};

use crate::{
    auth::AuthError,
    playlist::{PlaylistError, PlaylistTrack},
    queue::{QueuedTrack, ShuffledQueue},
    sync::PlaylistChangeSource,
};

/// How an attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackOutcome {
    /// The track was played to its normal end.
    Finished,
    /// The backend could not play the track; the runtime skips it.
    Unavailable,
}

/// Result of asking a backend to start a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartResult {
    /// The track is playing (or already started as the preloaded lookahead).
    Started,
    /// The backend could not make the track playable. The runtime skips it.
    Unavailable,
}

/// How the user renews Soloist, as part of a sentence.
#[cfg(windows)]
pub(crate) const SOLOIST_RENEWAL_STEP: &str = "open \"Renew Spotify Soloist\" from the Start menu (or run `python install.py --renew-soloist` in a source checkout)";
#[cfg(not(windows))]
pub(crate) const SOLOIST_RENEWAL_STEP: &str =
    "run `python3 install.py --renew-soloist` in the OxyTune source folder";

/// Errors from the playback layer.
#[derive(Debug, Error)]
pub enum PlayerError {
    /// The official Spotify Soloist process could not be started or became ready.
    #[error("Could not start Spotify Soloist: {0}")]
    SoloistStart(String),
    /// The local Soloist WebSocket API could not be reached or returned invalid data.
    #[error("Spotify Soloist's local WebSocket API failed: {0}")]
    SoloistApi(String),
    /// Spotify Soloist rejected a command or reported an error event.
    #[error("Spotify Soloist reported an error: {0}")]
    SoloistCommand(String),
    /// Soloist is running but has no paired Spotify Connect session.
    #[error("Spotify Soloist is not logged in to Spotify Connect. Open a Spotify app on this network, select the '{device}' device, start playback once to pair it, then try again.")]
    SoloistNotLoggedIn { device: String },
    /// The Soloist build is older than 90 days and refuses to run (exit code 10).
    #[error("Spotify Soloist has expired. Spotify makes each build stop working after 90 days. To renew it, {SOLOIST_RENEWAL_STEP}, then try again. Your Spotify setup is kept.")]
    SoloistExpired,
    /// The Soloist process exited while playback was active.
    #[error("Spotify Soloist exited unexpectedly. {0}")]
    SoloistExited(String),
    /// A supplied playback backend failed.
    #[error("Playback failed: {0}")]
    Backend(String),
}

/// The backend operations the playback runtime needs.
///
/// `wait_for_track_end` is polled inside a `tokio::select!` together with the
/// playlist sync timer. Implementations must therefore make it cancel-safe:
/// cancelling the future must not lose a WebSocket event or partially update
/// playback state.
#[async_trait]
pub trait PlaybackBackend: Send {
    /// Starts `track`, or acknowledges that it was already started as the
    /// lookahead preloaded by the previous call. The optional `next` hint is a
    /// future track the backend may preload in its own queue.
    async fn start_track(
        &mut self,
        track: &PlaylistTrack,
        next: Option<&PlaylistTrack>,
    ) -> Result<StartResult, PlayerError>;

    /// Waits until the started track ends or is reported unavailable.
    ///
    /// Implementations must return promptly after consuming the terminating
    /// event and must not await further I/O before returning, so cancellation
    /// by the sync timer cannot swallow a track-change event.
    async fn wait_for_track_end(&mut self) -> Result<PlaybackOutcome, PlayerError>;

    /// Stops the current playback after a normal run limit is reached.
    /// The default is a no-op for backends without a pause control.
    async fn pause_playback(&mut self) -> Result<(), PlayerError> {
        Ok(())
    }
}

/// When a playback run should stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunLimit {
    /// Continue forever, reshuffling each cycle.
    Unlimited,
    /// Stop after this many track attempts (finished plus unavailable).
    Attempts(usize),
    /// Stop after one complete shuffled cycle of the active playlist.
    Once,
}

/// Counts returned by [`run_playback`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaybackStats {
    /// Number of tracks handed to the backend.
    pub attempted: usize,
    /// Number that reached a normal end.
    pub finished: usize,
    /// Number reported as unavailable and skipped.
    pub unavailable: usize,
}

impl PlaybackStats {
    /// Number of tracks for which playback completed normally.
    pub fn played(&self) -> usize {
        self.finished
    }
}

/// Plays from the queue until the run limit is reached.
///
/// The queue is stateful: each call advances the walk, and `previous` can move
/// it back without reshuffling. The next shuffled entry is passed as a
/// lookahead hint. If a sync source is supplied, it is checked:
///
/// * on every track change after the first track (the initial snapshot was
///   fetched by the sync source's initialization);
/// * once per [`PlaylistChangeSource::poll_interval`] while a track is playing.
///
/// A changed listing is merged into the remaining queue by
/// [`ShuffledQueue::sync_playlist`]. The current track and history are not
/// touched; while a lookahead is already queued in the backend, that first
/// remaining entry is protected and new tracks are inserted after it. A failed
/// check is logged and does not stop playback. Quota exhaustion, revoked/sign
/// in failures, access errors, and a missing playlist stop further snapshot
/// polling so OxyTune does not keep calling an affected endpoint; the existing
/// queue continues to play.
pub async fn run_playback<B, R, S>(
    queue: &mut ShuffledQueue,
    backend: &mut B,
    rng: &mut R,
    sync: Option<&mut S>,
    limit: RunLimit,
) -> Result<PlaybackStats, PlayerError>
where
    B: PlaybackBackend + ?Sized,
    R: Rng + ?Sized,
    S: PlaylistChangeSource + ?Sized,
{
    let mut stats = PlaybackStats::default();
    if queue.is_empty() || matches!(limit, RunLimit::Attempts(0)) {
        return Ok(stats);
    }

    let poll_interval = sync
        .as_deref()
        .map(PlaylistChangeSource::poll_interval)
        .unwrap_or(Duration::from_secs(3600));
    let mut sync = sync;
    let mut sync_stopped = false;
    let mut first_track = true;
    let mut current = queue
        .next(rng)
        .ok_or_else(|| PlayerError::Backend("the queue became empty unexpectedly".to_owned()))?;

    loop {
        // A just-initialized source already has the current snapshot. Check on
        // every subsequent track change, before choosing the lookahead.
        if !first_track && !sync_stopped {
            if let Some(source) = sync.as_deref_mut() {
                if check_and_apply(queue, source, rng, false).await {
                    sync_stopped = true;
                }
            }
        }
        first_track = false;

        let prefetch_allowed = match limit {
            RunLimit::Unlimited => true,
            RunLimit::Attempts(max) => stats.attempted + 1 < max,
            RunLimit::Once => true,
        };
        let hint = if !prefetch_allowed {
            None
        } else if matches!(limit, RunLimit::Once) {
            // Do not prepare a new cycle during a one-pass run.
            queue.peek_next_in_current_cycle().cloned()
        } else {
            queue.peek_next(rng).cloned()
        };

        log_track_start(&current);
        stats.attempted += 1;

        match backend
            .start_track(&current.track, hint.as_ref().map(|entry| &entry.track))
            .await?
        {
            StartResult::Unavailable => {
                stats.unavailable += 1;
                tracing::warn!(
                    track = %current.track.title,
                    artists = %current.track.artists_display(),
                    "Track is unavailable; skipping it"
                );
                match advance_after(queue, rng, limit, stats) {
                    Some(next) => {
                        current = next;
                        continue;
                    }
                    None => break,
                }
            }
            StartResult::Started => {}
        }

        let outcome = loop {
            let mut next_poll = Instant::now()
                .checked_add(poll_interval)
                .unwrap_or_else(Instant::now);
            let sync_enabled = sync.is_some() && !sync_stopped;
            tokio::select! {
                outcome = backend.wait_for_track_end() => break outcome?,
                _ = sleep_until(next_poll), if sync_enabled => {
                    next_poll = Instant::now()
                        .checked_add(poll_interval)
                        .unwrap_or_else(Instant::now);
                    if let Some(source) = sync.as_deref_mut() {
                        if check_and_apply(queue, source, rng, hint.is_some()).await {
                            sync_stopped = true;
                        }
                    }
                }
            }
        };

        match outcome {
            PlaybackOutcome::Finished => {
                stats.finished += 1;
                tracing::debug!(track = %current.track.title, "Track finished");
            }
            PlaybackOutcome::Unavailable => {
                stats.unavailable += 1;
                tracing::warn!(
                    track = %current.track.title,
                    artists = %current.track.artists_display(),
                    "Track became unavailable during playback; skipping it"
                );
            }
        }

        match advance_after(queue, rng, limit, stats) {
            Some(next) => current = next,
            None => break,
        }
    }

    let _ = backend.pause_playback().await;
    Ok(stats)
}

fn advance_after<R: Rng + ?Sized>(
    queue: &mut ShuffledQueue,
    rng: &mut R,
    limit: RunLimit,
    stats: PlaybackStats,
) -> Option<QueuedTrack> {
    match limit {
        RunLimit::Unlimited => queue.next(rng),
        RunLimit::Attempts(max) if stats.attempted >= max => None,
        RunLimit::Attempts(_) => queue.next(rng),
        RunLimit::Once => queue.next_in_current_cycle(),
    }
}

async fn check_and_apply<S, R>(
    queue: &mut ShuffledQueue,
    source: &mut S,
    rng: &mut R,
    protect_first: bool,
) -> bool
where
    S: PlaylistChangeSource + ?Sized,
    R: Rng + ?Sized,
{
    match source.check_for_update().await {
        Ok(Some(update)) => {
            let report = queue.sync_playlist(update.tracks, rng, protect_first);
            tracing::info!(
                snapshot = %update.snapshot_id,
                added = report.added,
                removed = report.removed,
                remaining = report.remaining,
                protected_lookahead = protect_first,
                "Playlist changed; merged the listing into the remaining queue"
            );
            false
        }
        Ok(None) => false,
        Err(error) => {
            let stop_polling = sync_error_stops_polling(&error);
            if stop_polling {
                tracing::warn!(
                    error = %error,
                    "Playlist synchronization stopped; continuing to play the current queue"
                );
            } else {
                tracing::warn!(
                    error = %error,
                    "Playlist snapshot check failed; playback continues and the check will be retried"
                );
            }
            stop_polling
        }
    }
}

pub(crate) fn sync_error_stops_polling(error: &PlaylistError) -> bool {
    match error {
        PlaylistError::QuotaExceeded(_)
        | PlaylistError::AccessDenied
        | PlaylistError::PlaylistNotFound
        | PlaylistError::Unauthorized
        | PlaylistError::InvalidPlaylist(_) => true,
        PlaylistError::Auth(auth_error) => matches!(
            auth_error,
            AuthError::QuotaExceeded(_)
                | AuthError::NotAuthenticated
                | AuthError::ReauthenticationRequired
                | AuthError::ClientIdMismatch
                | AuthError::MissingScopes { .. }
                | AuthError::InvalidCache { .. }
                | AuthError::Configuration(_)
                | AuthError::AuthorizationDenied(_)
        ),
        PlaylistError::RateLimited(_)
        | PlaylistError::Api(_)
        | PlaylistError::InvalidPagination(_) => false,
    }
}

fn log_track_start(entry: &QueuedTrack) {
    tracing::info!(
        track = %entry.track.title,
        artists = %entry.track.artists_display(),
        cycle = entry.cycle,
        position = entry.position_in_cycle + 1,
        cycle_length = entry.cycle_len,
        "Playing track"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        playlist::PlaylistError,
        rate_limit::RetryAfter,
        sync::{PlaylistChangeSource, PlaylistUpdate},
    };
    use async_trait::async_trait;
    use rand::{rngs::StdRng, SeedableRng};
    use std::{
        collections::{HashMap, HashSet, VecDeque},
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        },
    };

    fn track(id: &str) -> PlaylistTrack {
        PlaylistTrack {
            id: id.to_owned(),
            uri: format!("spotify:track:{id}"),
            title: format!("Title {id}"),
            artists: vec!["Artist".to_owned()],
            album: "Test Album".to_owned(),
            cover_url: None,
            duration_ms: 180_000,
            is_playable: Some(true),
        }
    }

    fn playlist(count: usize) -> Vec<PlaylistTrack> {
        (0..count)
            .map(|index| track(&format!("track{index}")))
            .collect()
    }

    fn shuffled_ids(tracks: &[PlaylistTrack], seed: u64, count: usize) -> Vec<String> {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut queue = ShuffledQueue::new(tracks.to_vec(), &mut rng);
        (0..count)
            .map(|_| queue.next(&mut rng).unwrap().track.id)
            .collect()
    }

    #[derive(Default)]
    struct FakeLog {
        started: Mutex<Vec<(String, Option<String>)>>,
        calls: AtomicUsize,
        pauses: AtomicUsize,
    }

    struct FakeBackend {
        log: Arc<FakeLog>,
        unavailable_starts: HashSet<String>,
        unavailable_ends: HashSet<String>,
        fail_ids: HashSet<String>,
        durations: HashMap<String, Duration>,
        current: Option<String>,
        end_at: Option<Instant>,
    }

    impl FakeBackend {
        fn new(
            unavailable_starts: &[&str],
            unavailable_ends: &[&str],
            fail_ids: &[&str],
        ) -> (Self, Arc<FakeLog>) {
            let log = Arc::new(FakeLog::default());
            (
                Self {
                    log: Arc::clone(&log),
                    unavailable_starts: unavailable_starts
                        .iter()
                        .map(|id| (*id).to_owned())
                        .collect(),
                    unavailable_ends: unavailable_ends.iter().map(|id| (*id).to_owned()).collect(),
                    fail_ids: fail_ids.iter().map(|id| (*id).to_owned()).collect(),
                    durations: HashMap::new(),
                    current: None,
                    end_at: None,
                },
                log,
            )
        }

        fn with_durations(mut self, durations: HashMap<String, Duration>) -> Self {
            self.durations = durations;
            self
        }
    }

    #[async_trait]
    impl PlaybackBackend for FakeBackend {
        async fn start_track(
            &mut self,
            track: &PlaylistTrack,
            next: Option<&PlaylistTrack>,
        ) -> Result<StartResult, PlayerError> {
            self.log.calls.fetch_add(1, Ordering::SeqCst);
            self.log
                .started
                .lock()
                .unwrap()
                .push((track.id.clone(), next.map(|next| next.id.clone())));
            if self.fail_ids.contains(&track.id) {
                return Err(PlayerError::Backend("simulated audio failure".to_owned()));
            }
            if self.unavailable_starts.contains(&track.id) {
                return Ok(StartResult::Unavailable);
            }
            self.current = Some(track.id.clone());
            self.end_at = self
                .durations
                .get(&track.id)
                .copied()
                .filter(|duration| !duration.is_zero())
                .map(|duration| Instant::now() + duration);
            Ok(StartResult::Started)
        }

        async fn wait_for_track_end(&mut self) -> Result<PlaybackOutcome, PlayerError> {
            let id = self.current.clone().unwrap_or_default();
            if let Some(deadline) = self.end_at {
                tokio::time::sleep_until(deadline).await;
                self.end_at = None;
            }
            if self.unavailable_ends.contains(&id) {
                Ok(PlaybackOutcome::Unavailable)
            } else {
                Ok(PlaybackOutcome::Finished)
            }
        }

        async fn pause_playback(&mut self) -> Result<(), PlayerError> {
            self.log.pauses.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    fn started_ids(log: &FakeLog) -> Vec<String> {
        log.started
            .lock()
            .unwrap()
            .iter()
            .map(|(id, _)| id.clone())
            .collect()
    }

    #[tokio::test]
    async fn playback_follows_shuffled_order_and_skips_unavailable_tracks() {
        let tracks = playlist(8);
        let expected = shuffled_ids(&tracks, 123, 8);
        let mut rng = StdRng::seed_from_u64(123);
        let mut queue = ShuffledQueue::new(tracks, &mut rng);
        let (mut backend, log) = FakeBackend::new(&["track3"], &["track4"], &[]);

        let stats = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            None::<&mut FakeSync>,
            RunLimit::Attempts(8),
        )
        .await
        .unwrap();

        assert_eq!(started_ids(&log), expected);
        assert_eq!(log.calls.load(Ordering::SeqCst), 8);
        assert_eq!(stats.attempted, 8);
        assert_eq!(stats.finished, 6);
        assert_eq!(stats.unavailable, 2);
        assert_eq!(stats.played(), 6);
        assert!(log.pauses.load(Ordering::SeqCst) >= 1);
    }

    #[tokio::test]
    async fn lookahead_is_the_next_track_except_for_the_last_allowed_attempt() {
        let mut rng = StdRng::seed_from_u64(17);
        let mut queue = ShuffledQueue::new(playlist(4), &mut rng);
        let (mut backend, log) = FakeBackend::new(&[], &[], &[]);

        let stats = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            None::<&mut FakeSync>,
            RunLimit::Attempts(4),
        )
        .await
        .unwrap();
        let started = log.started.lock().unwrap().clone();
        let played: Vec<String> = started.iter().map(|(id, _)| id.clone()).collect();

        assert_eq!(stats.attempted, 4);
        assert_eq!(started.len(), 4);
        for index in 0..3 {
            assert_eq!(
                started[index].1.as_deref(),
                Some(played[index + 1].as_str())
            );
        }
        assert_eq!(
            started[3].1, None,
            "the last allowed track has no lookahead"
        );
    }

    #[tokio::test]
    async fn unlimited_playback_reshuffles_without_repeating_positions_and_avoids_boundary_repeats()
    {
        let tracks = playlist(5);
        let mut expected_ids: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        expected_ids.sort_unstable();
        let mut rng = StdRng::seed_from_u64(456);
        let mut queue = ShuffledQueue::new(tracks, &mut rng);
        let (mut backend, log) = FakeBackend::new(&[], &[], &[]);

        let stats = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            None::<&mut FakeSync>,
            RunLimit::Attempts(11),
        )
        .await
        .unwrap();
        let played = started_ids(&log);
        assert_eq!(stats.finished, 11);
        assert_eq!(stats.unavailable, 0);
        assert_eq!(played.len(), 11);

        for window in played[..10].chunks_exact(5) {
            let mut sorted = window.to_vec();
            sorted.sort_unstable();
            assert_eq!(sorted, expected_ids, "each complete cycle is a permutation");
        }
        for boundary in [5, 10] {
            assert_ne!(
                played[boundary],
                played[boundary - 1],
                "a cycle must not start with the track that just finished"
            );
        }
    }

    #[tokio::test]
    async fn backend_errors_stop_the_run_and_are_returned() {
        let tracks = playlist(5);
        let expected = shuffled_ids(&tracks, 789, 5);
        let mut rng = StdRng::seed_from_u64(789);
        let mut queue = ShuffledQueue::new(tracks, &mut rng);
        let (mut backend, log) = FakeBackend::new(&[], &[], &[expected[2].as_str()]);

        let error = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            None::<&mut FakeSync>,
            RunLimit::Unlimited,
        )
        .await
        .unwrap_err();
        assert!(matches!(error, PlayerError::Backend(_)));
        assert_eq!(log.started.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn empty_queue_and_zero_attempt_limit_do_not_call_the_backend() {
        let mut rng = StdRng::seed_from_u64(1);
        let (mut backend, log) = FakeBackend::new(&[], &[], &[]);
        let mut empty = ShuffledQueue::new(Vec::new(), &mut rng);
        let stats = run_playback(
            &mut empty,
            &mut backend,
            &mut rng,
            None::<&mut FakeSync>,
            RunLimit::Unlimited,
        )
        .await
        .unwrap();
        assert_eq!(stats, PlaybackStats::default());

        let mut four = ShuffledQueue::new(playlist(4), &mut rng);
        let stats = run_playback(
            &mut four,
            &mut backend,
            &mut rng,
            None::<&mut FakeSync>,
            RunLimit::Attempts(0),
        )
        .await
        .unwrap();
        assert_eq!(stats, PlaybackStats::default());
        assert_eq!(four.cycle(), 1);
        assert_eq!(log.calls.load(Ordering::SeqCst), 0);
        assert!(started_ids(&log).is_empty());
    }

    struct FakeSync {
        interval: Duration,
        updates: VecDeque<Result<Option<PlaylistUpdate>, PlaylistError>>,
        checks: Arc<AtomicUsize>,
    }

    impl FakeSync {
        fn new(
            interval: Duration,
            updates: Vec<Result<Option<PlaylistUpdate>, PlaylistError>>,
        ) -> (Self, Arc<AtomicUsize>) {
            let checks = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    interval,
                    updates: updates.into(),
                    checks: Arc::clone(&checks),
                },
                checks,
            )
        }
    }

    #[async_trait]
    impl PlaylistChangeSource for FakeSync {
        fn poll_interval(&self) -> Duration {
            self.interval
        }

        async fn check_for_update(&mut self) -> Result<Option<PlaylistUpdate>, PlaylistError> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            match self.updates.pop_front() {
                Some(result) => result,
                None => Ok(None),
            }
        }
    }

    fn update(tracks: Vec<PlaylistTrack>) -> Result<Option<PlaylistUpdate>, PlaylistError> {
        Ok(Some(PlaylistUpdate {
            snapshot_id: "snapshot-new".to_owned(),
            tracks,
            pages_fetched: 1,
            skipped_items: 0,
        }))
    }

    #[tokio::test(start_paused = true)]
    async fn polling_merges_new_tracks_during_a_track_without_restarting_it() {
        let tracks = playlist(3);
        let expected = shuffled_ids(&tracks, 2024, 3);
        let first = expected[0].clone();
        let second = expected[1].clone();
        let mut durations = HashMap::new();
        durations.insert(first.clone(), Duration::from_secs(300));
        durations.insert(second.clone(), Duration::from_secs(1));
        let (backend, log) = FakeBackend::new(&[], &[], &[]);
        let mut backend = backend.with_durations(durations);
        let mut updated = tracks.clone();
        updated.push(track("new-one"));
        updated.push(track("new-two"));
        let (mut sync, checks) = FakeSync::new(Duration::from_secs(90), vec![update(updated)]);
        let mut rng = StdRng::seed_from_u64(2024);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);

        let stats = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            Some(&mut sync),
            RunLimit::Attempts(5),
        )
        .await
        .unwrap();

        let started = started_ids(&log);
        assert_eq!(started[0], first, "the current track must not be restarted");
        assert_eq!(
            started[1], second,
            "the lookahead already queued in Soloist stays first"
        );
        let unique: HashSet<&String> = started.iter().collect();
        assert_eq!(unique.len(), 5);
        assert_eq!(stats.attempted, 5);
        assert_eq!(stats.finished, 5);
        assert_eq!(
            log.started.lock().unwrap()[0].0,
            first,
            "the original current track is the first and only first attempt"
        );
        assert!(started.contains(&"new-one".to_owned()));
        assert!(started.contains(&"new-two".to_owned()));
        assert_eq!(
            checks.load(Ordering::SeqCst),
            7,
            "three timer polls during the first track (90, 180, 270 s) plus one immediate check on each of the four later tracks"
        );
        let _ = second;
    }

    #[tokio::test(start_paused = true)]
    async fn playlist_change_at_a_track_boundary_adds_tracks_to_the_remaining_queue() {
        let tracks = playlist(2);
        let first = shuffled_ids(&tracks, 42, 2)[0].clone();
        let mut updated = tracks.clone();
        updated.push(track("added-at-change"));
        let (mut sync, checks) = FakeSync::new(Duration::from_secs(90), vec![update(updated)]);
        let (mut backend, log) = FakeBackend::new(&[], &[], &[]);
        let mut rng = StdRng::seed_from_u64(42);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);

        let stats = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            Some(&mut sync),
            RunLimit::Once,
        )
        .await
        .unwrap();

        let started = started_ids(&log);
        assert_eq!(started.len(), 3);
        assert_eq!(started[0], first);
        assert!(started.contains(&"added-at-change".to_owned()));
        assert_eq!(stats.attempted, 3);
        assert_eq!(stats.finished, 3);
        assert_eq!(checks.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn quota_exhaustion_stops_polling_but_current_queue_keeps_playing() {
        let tracks = playlist(2);
        let expected = shuffled_ids(&tracks, 11, 2);
        let mut durations = HashMap::new();
        durations.insert(expected[0].clone(), Duration::from_secs(300));
        durations.insert(expected[1].clone(), Duration::from_secs(1));
        let (backend, log) = FakeBackend::new(&[], &[], &[]);
        let mut backend = backend.with_durations(durations);
        let (mut sync, checks) = FakeSync::new(
            Duration::from_secs(90),
            vec![Err(PlaylistError::QuotaExceeded(RetryAfter(Some(60))))],
        );
        let mut rng = StdRng::seed_from_u64(11);
        let mut queue = ShuffledQueue::new(tracks, &mut rng);

        let stats = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            Some(&mut sync),
            RunLimit::Attempts(2),
        )
        .await
        .unwrap();

        assert_eq!(stats.attempted, 2);
        assert_eq!(stats.finished, 2);
        assert_eq!(
            checks.load(Ordering::SeqCst),
            1,
            "after QUOTA_EXCEEDED, no further snapshot requests may be made"
        );
        assert_eq!(started_ids(&log), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn a_transient_sync_failure_is_retried_on_the_next_poll() {
        let tracks = playlist(2);
        let expected = shuffled_ids(&tracks, 311, 2);
        let mut durations = HashMap::new();
        durations.insert(expected[0].clone(), Duration::from_secs(300));
        durations.insert(expected[1].clone(), Duration::from_secs(1));
        let (backend, log) = FakeBackend::new(&[], &[], &[]);
        let mut backend = backend.with_durations(durations);
        let mut updated = tracks.clone();
        updated.push(track("after-retry"));
        let (mut sync, checks) = FakeSync::new(
            Duration::from_secs(90),
            vec![
                Err(PlaylistError::Api("temporary network failure".to_owned())),
                update(updated),
            ],
        );
        let mut rng = StdRng::seed_from_u64(311);
        let mut queue = ShuffledQueue::new(tracks, &mut rng);

        let stats = run_playback(
            &mut queue,
            &mut backend,
            &mut rng,
            Some(&mut sync),
            RunLimit::Attempts(3),
        )
        .await
        .unwrap();

        assert_eq!(stats.finished, 3);
        assert!(started_ids(&log).contains(&"after-retry".to_owned()));
        assert!(checks.load(Ordering::SeqCst) >= 2);
    }
}
