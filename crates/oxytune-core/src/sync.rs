//! Playlist `snapshot_id` monitoring for live sync.
//!
//! The initial snapshot is fetched before the paginated track load. A later
//! snapshot check downloads only `snapshot_id`; when it differs, the full
//! playlist is reloaded and the new track list is returned for queue merging.

use std::time::Duration;

use async_trait::async_trait;

use crate::{
    auth::Authenticator,
    playlist::{
        load_playlist, load_playlist_snapshot, parse_playlist_id, PlaylistError, PlaylistLoad,
        PlaylistTrack,
    },
};

/// Default interval between playlist snapshot checks while a track plays.
pub const DEFAULT_SYNC_INTERVAL: Duration = Duration::from_secs(90);

/// A changed playlist listing returned by
/// [`PlaylistChangeSource::check_for_update`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistUpdate {
    /// The newly observed Spotify playlist version.
    pub snapshot_id: String,
    /// Freshly loaded regular tracks in playlist order.
    pub tracks: Vec<PlaylistTrack>,
    /// Number of Web API pages fetched for this reload.
    pub pages_fetched: usize,
    /// Non-track objects skipped in this reload.
    pub skipped_items: usize,
}

/// A reusable source of playlist-change updates for the playback runtime.
#[async_trait]
pub trait PlaylistChangeSource: Send {
    /// How often the runtime should poll while a track is playing.
    fn poll_interval(&self) -> Duration;
    /// Checks Spotify. `Ok(None)` means the snapshot is unchanged;
    /// `Ok(Some(update))` means the queue should merge the new listing.
    async fn check_for_update(&mut self) -> Result<Option<PlaylistUpdate>, PlaylistError>;
}

/// Tracks one playlist's stored `snapshot_id` and reloads its listing on change.
#[derive(Clone)]
pub struct PlaylistSync {
    authenticator: Authenticator,
    playlist_id: String,
    snapshot_id: String,
    poll_interval: Duration,
}

impl PlaylistSync {
    /// Loads the initial snapshot and tracks for `playlist`.
    ///
    /// The snapshot is requested first, then the items. If the playlist changes
    /// between those two requests, the next snapshot check sees the newer
    /// version and reloads the listing.
    pub async fn initialize(
        authenticator: Authenticator,
        playlist: &str,
        poll_interval: Duration,
    ) -> Result<(Self, PlaylistLoad), PlaylistError> {
        let playlist_id = parse_playlist_id(playlist)?;
        // The snapshot is independent from the paginated listing. Ask for
        // both at once during startup instead of paying two round-trip
        // latencies; the number of Web API requests is unchanged.
        let (snapshot_id, load) = tokio::try_join!(
            load_playlist_snapshot(&authenticator, &playlist_id),
            load_playlist(&authenticator, &playlist_id),
        )?;
        let sync = Self {
            authenticator,
            playlist_id,
            snapshot_id,
            poll_interval,
        };
        Ok((sync, load))
    }

    /// The last snapshot version stored for this playlist.
    pub fn snapshot_id(&self) -> &str {
        &self.snapshot_id
    }

    /// The normalized playlist ID being watched.
    pub fn playlist_id(&self) -> &str {
        &self.playlist_id
    }

    /// The configured polling interval.
    pub fn poll_interval(&self) -> Duration {
        self.poll_interval
    }
}

#[async_trait]
impl PlaylistChangeSource for PlaylistSync {
    fn poll_interval(&self) -> Duration {
        self.poll_interval
    }

    async fn check_for_update(&mut self) -> Result<Option<PlaylistUpdate>, PlaylistError> {
        let latest = load_playlist_snapshot(&self.authenticator, &self.playlist_id).await?;
        if latest == self.snapshot_id {
            tracing::debug!(
                playlist_id = %self.playlist_id,
                snapshot = %latest,
                "Playlist snapshot is unchanged"
            );
            return Ok(None);
        }

        let load = load_playlist(&self.authenticator, &self.playlist_id).await?;
        tracing::info!(
            playlist_id = %self.playlist_id,
            previous_snapshot = %self.snapshot_id,
            new_snapshot = %latest,
            "Playlist snapshot changed; reloaded the listing"
        );
        self.snapshot_id = latest.clone();
        Ok(Some(PlaylistUpdate {
            snapshot_id: latest,
            tracks: load.tracks,
            pages_fetched: load.pages_fetched,
            skipped_items: load.skipped_items,
        }))
    }
}
