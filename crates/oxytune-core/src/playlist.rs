//! Loading every playable track of one Spotify playlist.
//!
//! The loader uses rspotify's manual page API so each offset is explicit. It
//! follows the `next` URL's offset rather than counting only non-null items;
//! Spotify may return null entries for removed tracks.

use std::collections::HashSet;

use rspotify::{
    clients::{BaseClient, OAuthClient},
    http::HttpError,
    model::{Page, PlayableItem, PlaylistId, PlaylistItem as ApiPlaylistItem, SimplifiedPlaylist},
    prelude::Id,
    ClientError,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::{
    auth::{AccessToken, AuthError, Authenticator},
    rate_limit::{
        from_headers, is_quota_exceeded, parse_api_error, RetryAfter, MAX_RATE_LIMIT_RETRIES,
    },
};

/// Number of playlist items requested per Web API call.
///
/// The Personal OpenAPI schema for `get-playlists-items` allows a maximum of
/// 100, so using the maximum minimizes the number of quota-consuming requests.
pub const PLAYLIST_PAGE_SIZE: u32 = 100;

/// Maximum page size for the signed-in user's playlist library.
pub const LIBRARY_PAGE_SIZE: u32 = 50;

/// The fields OxyTune needs from one regular Spotify track in a playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistTrack {
    /// The 22-character base-62 track ID.
    pub id: String,
    /// The canonical `spotify:track:<id>` URI.
    pub uri: String,
    /// Track title.
    pub title: String,
    /// Artist names in Spotify's order.
    pub artists: Vec<String>,
    /// Album name as supplied on the playlist item.
    pub album: String,
    /// Largest available album cover URL, when supplied.
    pub cover_url: Option<String>,
    /// Track duration in milliseconds.
    pub duration_ms: u64,
    /// Spotify's market-specific playability hint, when supplied.
    pub is_playable: Option<bool>,
}

impl PlaylistTrack {
    /// Artist names joined for terminal output.
    pub fn artists_display(&self) -> String {
        if self.artists.is_empty() {
            "Unknown artist".to_owned()
        } else {
            self.artists.join(", ")
        }
    }

    fn from_api(track: rspotify::model::FullTrack) -> Option<Self> {
        let id = track.id?;
        let id_text = id.id().to_owned();
        let duration_ms = u64::try_from(track.duration.num_milliseconds()).unwrap_or(0);
        let album = track.album.name;
        let cover_url = track
            .album
            .images
            .iter()
            .max_by_key(|image| image.width.unwrap_or(0))
            .map(|image| image.url.clone());
        Some(Self {
            uri: id.uri(),
            id: id_text,
            title: track.name,
            artists: track
                .artists
                .into_iter()
                .map(|artist| artist.name)
                .collect(),
            album,
            cover_url,
            duration_ms,
            is_playable: track.is_playable,
        })
    }
}

/// Result of loading every page of a playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistLoad {
    /// The normalized playlist ID.
    pub playlist_id: String,
    /// Regular Spotify tracks in playlist order, including duplicates.
    pub tracks: Vec<PlaylistTrack>,
    /// Number of Web API pages requested.
    pub pages_fetched: usize,
    /// Entries returned as objects that were not regular Spotify tracks
    /// (episodes, local files, or unknown item types). Rspotify's page model
    /// drops top-level JSON `null` slots before this loader sees them, so those
    /// slots are skipped but are not included in this count.
    pub skipped_items: usize,
}

/// One playlist entry shown by the in-app playlist picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPlaylist {
    /// Spotify playlist ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Owner display name (or ID when no display name is supplied).
    pub owner: String,
    /// Total playlist items reported by Spotify (regular tracks and other items).
    pub track_count: u32,
    /// Largest available cover URL, for optional artwork.
    pub image_url: Option<String>,
}

/// Errors produced while parsing a playlist reference or loading its tracks.
#[derive(Debug, Error)]
pub enum PlaylistError {
    /// Cached Spotify authorization could not be loaded or refreshed.
    #[error("{0}")]
    Auth(#[from] AuthError),
    /// The supplied playlist ID, URI, or URL could not be parsed.
    #[error("`{0}` is not a valid Spotify playlist ID, URI, or open.spotify.com playlist URL.")]
    InvalidPlaylist(String),
    /// The Web API returned HTTP 401.
    #[error("Spotify rejected the Web API access token even after one refresh (HTTP 401 Unauthorized). Sign in again with `oxytune login --force`.")]
    Unauthorized,
    /// The Web API returned HTTP 403.
    #[error("Spotify denied access (HTTP 403 Forbidden). Likely causes: this Spotify account is not on the app's User Management allowlist, the app owner does not have Spotify Premium, the playlist-read-private scope was not granted, or this account cannot access this playlist or library. Check User Management and app settings at https://developer.spotify.com/dashboard.")]
    AccessDenied,
    /// The Web API returned HTTP 404.
    #[error("Spotify could not find a readable playlist (HTTP 404 Not Found). Check the playlist ID and the signed-in account; Spotify-owned editorial playlists return 404 from this endpoint.")]
    PlaylistNotFound,
    /// A non-quota HTTP 429 persisted after the automatic retry budget.
    #[error("Spotify rate-limited the Web API request (HTTP 429), and the automatic retry budget is exhausted. Wait for the Retry-After period ({0}), then try again.")]
    RateLimited(RetryAfter),
    /// The Personal API quota for the developer account is exhausted.
    #[error("This feature is temporarily unavailable: Spotify's Personal API quota is exhausted for this developer account. Do not retry automatically; wait for the Retry-After period ({0}) and try again later.")]
    QuotaExceeded(RetryAfter),
    /// Some other Web API or rspotify error.
    #[error("Spotify Web API request failed: {0}")]
    Api(String),
    /// Spotify returned a `next` link that would not make progress.
    #[error("Spotify returned an invalid pagination response: {0}")]
    InvalidPagination(String),
}

/// Loads every page of a playlist using the cached Spotify authorization.
///
/// A Web API `401` causes one forced token refresh and one retry, as Spotify's
/// token lifecycle recommends. A second `401` is returned to the caller.
pub async fn load_playlist(
    authenticator: &Authenticator,
    playlist: &str,
) -> Result<PlaylistLoad, PlaylistError> {
    let playlist_id = parse_playlist_id(playlist)?;
    let access_token = authenticator.access_token().await?;
    match load_with_token(authenticator, &playlist_id, &access_token).await {
        Err(PlaylistError::Unauthorized) => {
            tracing::info!(
                "The Spotify Web API rejected the access token; refreshing it and retrying once."
            );
            let refreshed = authenticator.refresh_after_unauthorized().await?;
            load_with_token(authenticator, &playlist_id, &refreshed).await
        }
        result => result,
    }
}

/// Lists every playlist visible in the signed-in user's Spotify library.
///
/// Used on demand by the in-app picker; it is never called during startup.
/// Pagination follows Spotify's `next` offsets so large libraries are safe.
pub async fn list_user_playlists(
    authenticator: &Authenticator,
) -> Result<Vec<UserPlaylist>, PlaylistError> {
    let access_token = authenticator.access_token().await?;
    match list_user_playlists_with_token(authenticator, &access_token).await {
        Err(PlaylistError::Unauthorized) => {
            tracing::info!(
                "The Spotify Web API rejected the access token while listing the user's playlists; refreshing it and retrying once."
            );
            let refreshed = authenticator.refresh_after_unauthorized().await?;
            list_user_playlists_with_token(authenticator, &refreshed).await
        }
        result => result,
    }
}

async fn list_user_playlists_with_token(
    authenticator: &Authenticator,
    access_token: &AccessToken,
) -> Result<Vec<UserPlaylist>, PlaylistError> {
    let client = authenticator.api_client(access_token);
    let mut offset = 0_u32;
    let mut seen_offsets = HashSet::new();
    seen_offsets.insert(offset);
    let mut playlists = Vec::new();
    loop {
        let page = fetch_user_playlists_page_with_retries(&client, offset).await?;
        for playlist in page.items {
            playlists.push(user_playlist_from_api(playlist));
        }
        let Some(next_url) = page.next else {
            break;
        };
        let next_offset = offset_from_next_url(&next_url)
            .unwrap_or_else(|| offset.saturating_add(page.limit.max(1)));
        if next_offset <= offset || !seen_offsets.insert(next_offset) {
            return Err(PlaylistError::InvalidPagination(format!(
                "the next-page offset {next_offset} does not advance past {offset}"
            )));
        }
        offset = next_offset;
    }
    Ok(playlists)
}

fn user_playlist_from_api(playlist: SimplifiedPlaylist) -> UserPlaylist {
    let id = playlist.id.id().to_owned();
    let image_url = playlist
        .images
        .into_iter()
        .max_by_key(|image| image.width.unwrap_or(0))
        .map(|image| image.url);
    let owner = playlist
        .owner
        .display_name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| playlist.owner.id.id().to_owned());
    let name = if playlist.name.trim().is_empty() {
        "Untitled playlist".to_owned()
    } else {
        playlist.name
    };
    UserPlaylist {
        id,
        name,
        owner,
        track_count: playlist.items.total,
        image_url,
    }
}

async fn fetch_user_playlists_page_with_retries(
    client: &rspotify::AuthCodePkceSpotify,
    offset: u32,
) -> Result<Page<SimplifiedPlaylist>, PlaylistError> {
    let mut rate_limit_retries = 0_u32;
    loop {
        let error = match client
            .current_user_playlists_manual(Some(LIBRARY_PAGE_SIZE), Some(offset))
            .await
        {
            Ok(page) => return Ok(page),
            Err(error) => error,
        };
        let ClientError::Http(http_error) = error else {
            return Err(PlaylistError::Api(error.to_string()));
        };
        let response = match *http_error {
            HttpError::StatusCode(response) => response,
            HttpError::Client(client_error) => {
                return Err(PlaylistError::Api(format!(
                    "HTTP transport error: {client_error}"
                )))
            }
        };
        let status = response.status();
        let retry_after = from_headers(response.headers());
        let body = response.text().await.unwrap_or_default();
        let parsed_error = parse_api_error(&body);
        match status.as_u16() {
            401 => return Err(PlaylistError::Unauthorized),
            403 => return Err(PlaylistError::AccessDenied),
            404 => return Err(PlaylistError::PlaylistNotFound),
            429 if is_quota_exceeded(&parsed_error) => {
                return Err(PlaylistError::QuotaExceeded(retry_after));
            }
            429 => {
                if rate_limit_retries < MAX_RATE_LIMIT_RETRIES {
                    let delay = retry_after.delay();
                    rate_limit_retries += 1;
                    tracing::warn!(
                        retry = rate_limit_retries,
                        delay_seconds = delay.as_secs(),
                        "Spotify rate-limited the playlist-library request; waiting before retrying"
                    );
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(PlaylistError::RateLimited(retry_after));
            }
            _ => {
                let detail = parsed_error
                    .message
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| {
                        status
                            .canonical_reason()
                            .unwrap_or("request failed")
                            .to_owned()
                    });
                return Err(PlaylistError::Api(format!(
                    "HTTP {} {detail}",
                    status.as_u16()
                )));
            }
        }
    }
}

/// Fetches only the playlist's current `snapshot_id`.
///
/// The Personal OpenAPI `get-playlist` operation supports `fields`, so this
/// lightweight request asks for just `snapshot_id` instead of downloading the
/// full playlist object every polling interval. The items themselves are still
/// loaded through `get-playlists-items` by [`load_playlist`].
pub async fn load_playlist_snapshot(
    authenticator: &Authenticator,
    playlist: &str,
) -> Result<String, PlaylistError> {
    let playlist_id = parse_playlist_id(playlist)?;
    let access_token = authenticator.access_token().await?;
    match load_snapshot_with_token(authenticator, &playlist_id, &access_token).await {
        Err(PlaylistError::Unauthorized) => {
            tracing::info!(
                "The Spotify Web API rejected the access token while checking the playlist snapshot; refreshing it and retrying once."
            );
            let refreshed = authenticator.refresh_after_unauthorized().await?;
            load_snapshot_with_token(authenticator, &playlist_id, &refreshed).await
        }
        result => result,
    }
}

#[derive(Deserialize)]
struct SnapshotResponse {
    snapshot_id: String,
}

async fn load_snapshot_with_token(
    authenticator: &Authenticator,
    playlist_id: &str,
    access_token: &AccessToken,
) -> Result<String, PlaylistError> {
    let client = authenticator.http_client();
    let url = format!(
        "{}playlists/{playlist_id}?fields=snapshot_id",
        authenticator.api_base_url()
    );
    let mut rate_limit_retries = 0_u32;

    loop {
        let response = client
            .get(&url)
            .bearer_auth(access_token.expose())
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| PlaylistError::Api(format!("HTTP transport error: {error}")))?;
        let status = response.status();
        let retry_after = from_headers(response.headers());
        let body = response.text().await.unwrap_or_default();
        let parsed_error = parse_api_error(&body);

        match status.as_u16() {
            200 => {
                let parsed: SnapshotResponse = serde_json::from_str(&body).map_err(|error| {
                    PlaylistError::Api(format!("invalid playlist snapshot response: {error}"))
                })?;
                if parsed.snapshot_id.is_empty() {
                    return Err(PlaylistError::Api(
                        "Spotify returned an empty playlist snapshot_id".to_owned(),
                    ));
                }
                return Ok(parsed.snapshot_id);
            }
            401 => return Err(PlaylistError::Unauthorized),
            403 => return Err(PlaylistError::AccessDenied),
            404 => return Err(PlaylistError::PlaylistNotFound),
            429 if is_quota_exceeded(&parsed_error) => {
                return Err(PlaylistError::QuotaExceeded(retry_after));
            }
            429 => {
                if rate_limit_retries < MAX_RATE_LIMIT_RETRIES {
                    let delay = retry_after.delay();
                    rate_limit_retries += 1;
                    tracing::warn!(
                        retry = rate_limit_retries,
                        delay_seconds = delay.as_secs(),
                        "Spotify rate-limited the playlist snapshot request; waiting before retrying"
                    );
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(PlaylistError::RateLimited(retry_after));
            }
            _ => {
                let detail = parsed_error
                    .message
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| {
                        status
                            .canonical_reason()
                            .unwrap_or("request failed")
                            .to_owned()
                    });
                return Err(PlaylistError::Api(format!(
                    "HTTP {} {detail}",
                    status.as_u16()
                )));
            }
        }
    }
}

/// Fetches one track's display metadata with the Personal `get-track`
/// operation (`GET /tracks/{id}`, no extra OAuth scope).
///
/// Used only on demand, for a track another Spotify app started on the
/// OxyTune device when Soloist does not report its artists or duration. The
/// result is kept in memory for display only.
pub async fn load_track(
    authenticator: &Authenticator,
    track_id: &str,
) -> Result<PlaylistTrack, PlaylistError> {
    if track_id.is_empty() || !track_id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(PlaylistError::Api(format!(
            "`{track_id}` is not a valid Spotify track ID"
        )));
    }
    let access_token = authenticator.access_token().await?;
    match load_track_with_token(authenticator, track_id, &access_token).await {
        Err(PlaylistError::Unauthorized) => {
            let refreshed = authenticator.refresh_after_unauthorized().await?;
            load_track_with_token(authenticator, track_id, &refreshed).await
        }
        result => result,
    }
}

#[derive(Deserialize)]
struct TrackResponse {
    id: String,
    uri: String,
    name: String,
    #[serde(default)]
    artists: Vec<NamedObject>,
    album: Option<TrackAlbum>,
    #[serde(default)]
    duration_ms: u64,
    is_playable: Option<bool>,
}

#[derive(Deserialize)]
struct NamedObject {
    name: String,
}

#[derive(Deserialize)]
struct TrackAlbum {
    name: String,
    #[serde(default)]
    images: Vec<TrackImage>,
}

#[derive(Deserialize)]
struct TrackImage {
    url: String,
    width: Option<u32>,
}

fn track_from_response(track: TrackResponse) -> PlaylistTrack {
    let (album, cover_url) = match track.album {
        Some(album) => {
            let cover = album
                .images
                .iter()
                .max_by_key(|image| image.width.unwrap_or(0))
                .map(|image| image.url.clone());
            (album.name, cover)
        }
        None => (String::new(), None),
    };
    PlaylistTrack {
        id: track.id,
        uri: track.uri,
        title: track.name,
        artists: track
            .artists
            .into_iter()
            .map(|artist| artist.name)
            .collect(),
        album,
        cover_url,
        duration_ms: track.duration_ms,
        is_playable: track.is_playable,
    }
}

async fn load_track_with_token(
    authenticator: &Authenticator,
    track_id: &str,
    access_token: &AccessToken,
) -> Result<PlaylistTrack, PlaylistError> {
    let client = authenticator.http_client();
    let url = format!("{}tracks/{track_id}", authenticator.api_base_url());
    let mut rate_limit_retries = 0_u32;
    loop {
        let response = client
            .get(&url)
            .bearer_auth(access_token.expose())
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| PlaylistError::Api(format!("HTTP transport error: {error}")))?;
        let status = response.status();
        let retry_after = from_headers(response.headers());
        let body = response.text().await.unwrap_or_default();
        let parsed_error = parse_api_error(&body);
        match status.as_u16() {
            200 => {
                let parsed: TrackResponse = serde_json::from_str(&body).map_err(|error| {
                    PlaylistError::Api(format!("invalid track response: {error}"))
                })?;
                return Ok(track_from_response(parsed));
            }
            401 => return Err(PlaylistError::Unauthorized),
            403 => return Err(PlaylistError::AccessDenied),
            404 => {
                return Err(PlaylistError::Api(
                    "Spotify could not find this track (HTTP 404 Not Found)".to_owned(),
                ))
            }
            429 if is_quota_exceeded(&parsed_error) => {
                return Err(PlaylistError::QuotaExceeded(retry_after));
            }
            429 => {
                if rate_limit_retries < MAX_RATE_LIMIT_RETRIES {
                    rate_limit_retries += 1;
                    tokio::time::sleep(retry_after.delay()).await;
                    continue;
                }
                return Err(PlaylistError::RateLimited(retry_after));
            }
            _ => {
                let detail = parsed_error
                    .message
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| {
                        status
                            .canonical_reason()
                            .unwrap_or("request failed")
                            .to_owned()
                    });
                return Err(PlaylistError::Api(format!(
                    "HTTP {} {detail}",
                    status.as_u16()
                )));
            }
        }
    }
}

async fn load_with_token(
    authenticator: &Authenticator,
    playlist_id: &str,
    access_token: &AccessToken,
) -> Result<PlaylistLoad, PlaylistError> {
    let client = authenticator.api_client(access_token);
    let id = PlaylistId::from_id(playlist_id)
        .map_err(|_| PlaylistError::InvalidPlaylist(playlist_id.to_owned()))?;

    let mut offset = 0_u32;
    let mut pages_fetched = 0_usize;
    let mut skipped_items = 0_usize;
    let mut tracks = Vec::new();
    let mut seen_offsets = HashSet::new();
    seen_offsets.insert(offset);

    loop {
        let page = fetch_page_with_retries(&client, &id, offset).await?;
        pages_fetched += 1;
        tracing::debug!(
            offset = page.offset,
            returned = page.items.len(),
            total = page.total,
            "Fetched playlist page"
        );

        for item in page.items {
            match playlist_track_from_item(item) {
                Some(track) => tracks.push(track),
                None => skipped_items += 1,
            }
        }

        let Some(next_url) = page.next else {
            break;
        };
        let next_offset = offset_from_next_url(&next_url)
            .unwrap_or_else(|| offset.saturating_add(page.limit.max(1)));
        if next_offset <= offset || !seen_offsets.insert(next_offset) {
            return Err(PlaylistError::InvalidPagination(format!(
                "the next-page offset {next_offset} does not advance past {offset}"
            )));
        }
        offset = next_offset;
    }

    Ok(PlaylistLoad {
        playlist_id: playlist_id.to_owned(),
        tracks,
        pages_fetched,
        skipped_items,
    })
}

fn playlist_track_from_item(item: ApiPlaylistItem) -> Option<PlaylistTrack> {
    if item.is_local {
        return None;
    }
    match item.item? {
        PlayableItem::Track(track) if !track.is_local => PlaylistTrack::from_api(track),
        PlayableItem::Track(_) | PlayableItem::Episode(_) | PlayableItem::Unknown(_) => None,
    }
}

fn offset_from_next_url(next_url: &str) -> Option<u32> {
    let url = Url::parse(next_url).ok()?;
    url.query_pairs()
        .find(|(name, _)| name == "offset")
        .and_then(|(_, value)| value.parse::<u32>().ok())
}

async fn fetch_page_with_retries(
    client: &rspotify::AuthCodePkceSpotify,
    playlist_id: &PlaylistId<'_>,
    offset: u32,
) -> Result<Page<ApiPlaylistItem>, PlaylistError> {
    let mut rate_limit_retries = 0_u32;

    loop {
        let error = match client
            .playlist_items_manual(
                playlist_id.clone(),
                None,
                // A user access token already gives Spotify the account's
                // country. The /items schema accepts only an ISO country code
                // for `market`, not the legacy `from_token` value.
                None,
                Some(PLAYLIST_PAGE_SIZE),
                Some(offset),
            )
            .await
        {
            Ok(page) => return Ok(page),
            Err(error) => error,
        };

        let ClientError::Http(http_error) = error else {
            return Err(PlaylistError::Api(error.to_string()));
        };
        let response = match *http_error {
            HttpError::StatusCode(response) => response,
            HttpError::Client(client_error) => {
                return Err(PlaylistError::Api(format!(
                    "HTTP transport error: {client_error}"
                )))
            }
        };

        let status = response.status();
        let retry_after = from_headers(response.headers());
        let body = response.text().await.unwrap_or_default();
        let parsed_error = parse_api_error(&body);

        match status.as_u16() {
            401 => return Err(PlaylistError::Unauthorized),
            403 => return Err(PlaylistError::AccessDenied),
            404 => return Err(PlaylistError::PlaylistNotFound),
            429 if is_quota_exceeded(&parsed_error) => {
                // Quota exhaustion is account-wide and long-lived. Retrying
                // automatically would make the situation worse.
                return Err(PlaylistError::QuotaExceeded(retry_after));
            }
            429 => {
                if rate_limit_retries < MAX_RATE_LIMIT_RETRIES {
                    let delay = retry_after.delay();
                    rate_limit_retries += 1;
                    tracing::warn!(
                        retry = rate_limit_retries,
                        delay_seconds = delay.as_secs(),
                        "Spotify rate-limited the playlist request; waiting before retrying"
                    );
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(PlaylistError::RateLimited(retry_after));
            }
            _ => {
                let detail = parsed_error
                    .message
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| {
                        status
                            .canonical_reason()
                            .unwrap_or("request failed")
                            .to_owned()
                    });
                return Err(PlaylistError::Api(format!(
                    "HTTP {} {detail}",
                    status.as_u16()
                )));
            }
        }
    }
}

/// Accepts a raw playlist ID, a `spotify:playlist:` URI, or an
/// `open.spotify.com/playlist/...` URL and returns its validated ID.
pub fn parse_playlist_id(input: &str) -> Result<String, PlaylistError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(PlaylistError::InvalidPlaylist(trimmed.to_owned()));
    }

    let extracted: String = match Url::parse(trimmed) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => {
            if url.host_str() != Some("open.spotify.com") {
                return Err(PlaylistError::InvalidPlaylist(trimmed.to_owned()));
            }
            let segments: Vec<&str> = url.path_segments().into_iter().flatten().collect();
            let playlist_position = segments
                .iter()
                .position(|segment| *segment == "playlist")
                .ok_or_else(|| PlaylistError::InvalidPlaylist(trimmed.to_owned()))?;
            segments
                .get(playlist_position + 1)
                .copied()
                .ok_or_else(|| PlaylistError::InvalidPlaylist(trimmed.to_owned()))?
                .to_owned()
        }
        Ok(url) if url.scheme() == "spotify" => trimmed
            .strip_prefix("spotify:playlist:")
            .ok_or_else(|| PlaylistError::InvalidPlaylist(trimmed.to_owned()))?
            .to_owned(),
        _ => trimmed
            .strip_prefix("spotify/playlist/")
            .or_else(|| trimmed.strip_prefix("spotify:playlist:"))
            .unwrap_or(trimmed)
            .to_owned(),
    };

    let candidate = extracted.split(['?', '#']).next().unwrap_or(&extracted);
    let id = PlaylistId::from_id(candidate)
        .map_err(|_| PlaylistError::InvalidPlaylist(trimmed.to_owned()))?;
    Ok(id.id().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{MockResponse, MockServer};
    use rspotify::model::Page;
    use serde_json::{json, Value};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    };
    use tempfile::TempDir;
    use url::form_urlencoded;

    const PLAYLIST_ID: &str = "37i9dQZF1DXcBWIGoYBM5M";
    const AUTH_BASE: &str = "https://accounts.spotify.com/";

    fn track_json(id: &str, title: &str, duration_ms: i64, playable: Option<bool>) -> Value {
        let mut track = json!({
            "album": {
                "album_type": "album",
                "artists": [],
                "external_urls": {},
                "href": null,
                "id": "4aawyAB9vmqN3uQ7FjRGTy",
                "images": [
                    {"height": 64, "width": 64, "url": "https://i.scdn.co/image/small"},
                    {"height": 640, "width": 640, "url": "https://i.scdn.co/image/large"},
                    {"height": 300, "width": 300, "url": "https://i.scdn.co/image/medium"}
                ],
                "name": "Test Album",
                "release_date": "2020-01-01",
                "release_date_precision": "day",
                "total_tracks": 10,
                "type": "album",
                "uri": "spotify:album:4aawyAB9vmqN3uQ7FjRGTy"
            },
            "artists": [
                {
                    "external_urls": {},
                    "href": null,
                    "id": "0TnOYISbd1XYRBk9myaseg",
                    "name": "Test Artist",
                    "type": "artist",
                    "uri": "spotify:artist:0TnOYISbd1XYRBk9myaseg"
                }
            ],
            "available_markets": [],
            "disc_number": 1,
            "duration_ms": duration_ms,
            "explicit": false,
            "external_ids": {},
            "external_urls": {},
            "href": null,
            "id": id,
            "is_local": false,
            "name": title,
            "popularity": 0,
            "preview_url": null,
            "track_number": 1,
            "type": "track",
            "uri": format!("spotify:track:{id}")
        });
        if let Some(playable) = playable {
            track["is_playable"] = json!(playable);
        }
        track
    }

    fn item_json(id: &str, title: &str) -> Value {
        json!({
            "added_at": "2024-01-01T00:00:00Z",
            "added_by": null,
            "is_local": false,
            "item": track_json(id, title, 123_456, Some(true)),
            "track": track_json(id, title, 123_456, Some(true))
        })
    }

    fn unavailable_item_json() -> Value {
        json!({
            "added_at": null,
            "added_by": null,
            "is_local": false,
            "item": {
                "id": "episode-id",
                "name": "An episode",
                "type": "episode"
            }
        })
    }

    fn local_item_json() -> Value {
        json!({
            "added_at": null,
            "added_by": null,
            "is_local": true,
            "item": null,
            "track": null
        })
    }

    fn track_id(index: usize) -> String {
        format!("{index:022}")
    }

    fn page_json(
        items: Vec<Value>,
        offset: u32,
        limit: u32,
        total: u32,
        next_offset: Option<u32>,
    ) -> Value {
        json!({
            "href": format!("https://api.spotify.com/v1/playlists/{PLAYLIST_ID}/items?offset={offset}&limit={limit}"),
            "items": items,
            "limit": limit,
            "next": next_offset.map(|next| format!("https://api.spotify.com/v1/playlists/{PLAYLIST_ID}/items?offset={next}&limit={limit}")),
            "offset": offset,
            "previous": null,
            "total": total
        })
    }

    fn playlist_fixture() -> TempDir {
        let temp = tempfile::tempdir().expect("temporary directory");
        let cache_path = temp.path().join("token.json");
        let token = json!({
            "version": 1,
            "client_id": "test-client-id",
            "access_token": "initial-access-token",
            "refresh_token": "stored-refresh-token",
            "expires_at_unix_secs": u64::MAX / 2000,
            "scopes": ["playlist-read-private", "streaming"]
        });
        std::fs::write(&cache_path, serde_json::to_vec(&token).unwrap()).unwrap();
        temp
    }

    fn authenticator_for(
        temp: &TempDir,
        api_base_url: String,
        auth_base_url: String,
    ) -> Authenticator {
        let config = crate::auth::AuthConfig::new(
            "test-client-id",
            "http://127.0.0.1:8888/callback",
            temp.path().join("token.json"),
        )
        .with_endpoints(auth_base_url, api_base_url);
        Authenticator::new(config).unwrap()
    }

    #[test]
    fn playlist_references_parse_from_ids_uris_and_urls() {
        for input in [
            PLAYLIST_ID.to_owned(),
            format!("spotify:playlist:{PLAYLIST_ID}"),
            format!("spotify/playlist/{PLAYLIST_ID}"),
            format!("https://open.spotify.com/playlist/{PLAYLIST_ID}?si=abc123"),
            format!("https://open.spotify.com/intl-fr/playlist/{PLAYLIST_ID}?si=abc123"),
            format!("  {PLAYLIST_ID}  "),
        ] {
            assert_eq!(parse_playlist_id(&input).unwrap(), PLAYLIST_ID, "{input}");
        }
        for invalid in [
            "",
            "not a playlist",
            "spotify:album:4aawyAB9vmqN3uQ7FjRGTy",
            "https://example.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
            "https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy",
        ] {
            assert!(parse_playlist_id(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn get_track_responses_become_display_tracks() {
        let parsed: TrackResponse = serde_json::from_str(
            r#"{"id":"abc","uri":"spotify:track:abc","name":"Song","duration_ms":1234,
                "artists":[{"name":"One"},{"name":"Two"}],
                "album":{"name":"Album","images":[{"url":"https://i.scdn.co/image/s","width":64},
                {"url":"https://i.scdn.co/image/l","width":640}]}}"#,
        )
        .unwrap();
        let track = track_from_response(parsed);
        assert_eq!(track.title, "Song");
        assert_eq!(track.artists, vec!["One".to_owned(), "Two".to_owned()]);
        assert_eq!(track.album, "Album");
        assert_eq!(
            track.cover_url.as_deref(),
            Some("https://i.scdn.co/image/l")
        );
        assert_eq!(track.duration_ms, 1234);
    }

    #[tokio::test]
    async fn loads_every_page_in_order_and_skips_non_tracks() {
        let temp = playlist_fixture();
        let server = MockServer::start(|request| {
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, format!("/v1/playlists/{PLAYLIST_ID}/items"));
            assert!(!request.query.contains("market="), "{}", request.query);
            assert!(request.query.contains("limit=100"), "{}", request.query);
            if request.query.contains("offset=0") {
                let mut items = vec![
                    item_json(&track_id(0), "First"),
                    item_json(&track_id(1), "Second"),
                    unavailable_item_json(),
                    local_item_json(),
                ];
                for index in 4..100 {
                    items.push(item_json(&track_id(index), &format!("Track {index}")));
                }
                assert_eq!(items.len(), 100);
                MockResponse::json(200, page_json(items, 0, 100, 103, Some(100)))
            } else if request.query.contains("offset=100") {
                MockResponse::json(
                    200,
                    page_json(
                        vec![
                            local_item_json(),
                            item_json(&track_id(100), "Final"),
                            unavailable_item_json(),
                        ],
                        100,
                        100,
                        103,
                        None,
                    ),
                )
            } else {
                panic!("unexpected query: {}", request.query);
            }
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let loaded = load_playlist(&auth, PLAYLIST_ID).await.unwrap();
        assert_eq!(loaded.playlist_id, PLAYLIST_ID);
        assert_eq!(loaded.pages_fetched, 2);
        assert_eq!(loaded.skipped_items, 4);
        let titles: Vec<&str> = loaded
            .tracks
            .iter()
            .map(|track| track.title.as_str())
            .collect();
        assert_eq!(titles.len(), 99);
        assert_eq!(&titles[..3], ["First", "Second", "Track 4"]);
        assert_eq!(titles.last().copied(), Some("Final"));
        let first_id = track_id(0);
        assert_eq!(loaded.tracks[0].id, first_id);
        assert_eq!(loaded.tracks[0].uri, format!("spotify:track:{first_id}"));
        assert_eq!(loaded.tracks[0].artists_display(), "Test Artist");
        assert_eq!(loaded.tracks[0].album, "Test Album");
        assert_eq!(
            loaded.tracks[0].cover_url.as_deref(),
            Some("https://i.scdn.co/image/large"),
            "the largest available album cover should be selected"
        );
        assert_eq!(loaded.tracks[0].duration_ms, 123_456);
        assert_eq!(loaded.tracks[0].is_playable, Some(true));

        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].headers.get("authorization").map(String::as_str),
            Some("Bearer initial-access-token")
        );
    }

    #[tokio::test]
    async fn follows_next_url_offset_instead_of_the_filtered_item_count() {
        let temp = playlist_fixture();
        // `Page.items` filters top-level JSON nulls. This page has 100 slots but
        // only 98 non-null entries; counting `items.len()` would retry at
        // offset 98 instead of following the next URL's offset=100.
        let server = MockServer::start(|request| {
            if request.query.contains("offset=0") {
                let mut items = vec![Value::Null, Value::Null];
                for index in 2..100 {
                    items.push(item_json(&track_id(index), &format!("Track {index:03}")));
                }
                assert_eq!(items.len(), 100);
                MockResponse::json(200, page_json(items, 0, 100, 101, Some(100)))
            } else if request.query.contains("offset=100") {
                MockResponse::json(
                    200,
                    page_json(vec![item_json(&track_id(100), "Last")], 100, 100, 101, None),
                )
            } else {
                panic!("pagination used the wrong offset: {}", request.query);
            }
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let loaded = load_playlist(&auth, PLAYLIST_ID).await.unwrap();
        let titles: Vec<&str> = loaded
            .tracks
            .iter()
            .map(|track| track.title.as_str())
            .collect();
        assert_eq!(titles.len(), 99);
        assert_eq!(titles[0], "Track 002");
        assert_eq!(titles.last().copied(), Some("Last"));
        assert_eq!(loaded.skipped_items, 0);
        assert_eq!(server.requests().len(), 2);
        assert!(server.requests()[0].query.contains("offset=0"));
        assert!(server.requests()[1].query.contains("offset=100"));
    }

    #[tokio::test]
    async fn permission_errors_are_reported_clearly() {
        let temp = playlist_fixture();
        let server = MockServer::start(|_| {
            MockResponse::json(
                403,
                json!({"error": {"status": 403, "message": "Forbidden"}}),
            )
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );
        let error = load_playlist(&auth, PLAYLIST_ID).await.unwrap_err();
        assert!(matches!(error, PlaylistError::AccessDenied));
        let message = error.to_string();
        assert!(message.contains("User Management allowlist"), "{message}");
        assert!(message.contains("Spotify Premium"), "{message}");
        assert!(message.contains("playlist-read-private"), "{message}");
    }

    #[tokio::test]
    async fn unauthorized_response_refreshes_once_and_retries() {
        let temp = playlist_fixture();
        let attempts = Arc::new(Mutex::new(0_u32));
        let attempts_for_server = Arc::clone(&attempts);
        let server = MockServer::start(move |request| {
            if request.path == "/api/token" {
                let form: std::collections::HashMap<String, String> =
                    form_urlencoded::parse(request.body.as_bytes())
                        .into_owned()
                        .collect();
                assert_eq!(
                    form.get("grant_type").map(String::as_str),
                    Some("refresh_token")
                );
                assert_eq!(
                    form.get("refresh_token").map(String::as_str),
                    Some("stored-refresh-token")
                );
                assert!(!form.contains_key("client_secret"));
                return MockResponse::json(
                    200,
                    json!({
                        "access_token": "refreshed-access-token",
                        "token_type": "Bearer",
                        "expires_in": 3600,
                        "scope": "playlist-read-private streaming"
                    }),
                );
            }

            assert_eq!(request.path, format!("/v1/playlists/{PLAYLIST_ID}/items"));
            let mut attempt = attempts_for_server.lock().unwrap();
            *attempt += 1;
            if *attempt == 1 {
                assert_eq!(
                    request.headers.get("authorization").map(String::as_str),
                    Some("Bearer initial-access-token")
                );
                MockResponse::json(
                    401,
                    json!({"error": {"status": 401, "message": "The access token expired"}}),
                )
            } else {
                assert_eq!(
                    request.headers.get("authorization").map(String::as_str),
                    Some("Bearer refreshed-access-token")
                );
                MockResponse::json(
                    200,
                    page_json(
                        vec![item_json("4iV5W9uYEdYUVa79Axb7Rh", "Recovered")],
                        0,
                        100,
                        1,
                        None,
                    ),
                )
            }
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            server.base_url(),
        );

        let loaded = load_playlist(&auth, PLAYLIST_ID).await.unwrap();
        assert_eq!(loaded.tracks.len(), 1);
        assert_eq!(loaded.tracks[0].title, "Recovered");
        assert_eq!(*attempts.lock().unwrap(), 2);
        let requests = server.requests();
        let paths: Vec<&str> = requests
            .iter()
            .map(|request| request.path.as_str())
            .collect();
        assert_eq!(
            paths,
            [
                "/v1/playlists/37i9dQZF1DXcBWIGoYBM5M/items",
                "/api/token",
                "/v1/playlists/37i9dQZF1DXcBWIGoYBM5M/items"
            ]
        );
    }

    #[tokio::test]
    async fn a_second_unauthorized_response_stops_retrying() {
        let temp = playlist_fixture();
        let server = MockServer::start(|request| {
            if request.path == "/api/token" {
                MockResponse::json(200, json!({"access_token": "refreshed", "expires_in": 3600, "token_type": "Bearer"}))
            } else {
                MockResponse::json(401, json!({"error": {"status": 401, "message": "Still unauthorized"}}))
            }
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            server.base_url(),
        );
        let error = load_playlist(&auth, PLAYLIST_ID).await.unwrap_err();
        assert!(matches!(error, PlaylistError::Unauthorized));
        assert_eq!(
            server
                .requests()
                .iter()
                .filter(|request| request.path == "/api/token")
                .count(),
            1
        );
        assert_eq!(
            server
                .requests()
                .iter()
                .filter(|request| request.path.ends_with("/items"))
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn not_found_explains_the_spotify_editorial_playlist_case() {
        let temp = playlist_fixture();
        let server = MockServer::start(|_| {
            MockResponse::json(
                404,
                json!({"error": {"status": 404, "message": "Playlist not found"}}),
            )
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let error = load_playlist(&auth, PLAYLIST_ID).await.unwrap_err();
        assert!(matches!(error, PlaylistError::PlaylistNotFound));
        assert!(error.to_string().contains("editorial playlists"));
    }

    #[tokio::test]
    async fn rate_limited_playlist_request_honors_retry_after_and_retries() {
        let temp = playlist_fixture();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_for_server = Arc::clone(&attempts);
        let server = MockServer::start(move |request| {
            assert_eq!(request.path, format!("/v1/playlists/{PLAYLIST_ID}/items"));
            let attempt = attempts_for_server.fetch_add(1, Ordering::SeqCst);
            if attempt == 0 {
                MockResponse::json(
                    429,
                    json!({"error": {"status": 429, "message": "Too many requests"}}),
                )
                .header("Retry-After", "0")
            } else {
                MockResponse::json(
                    200,
                    page_json(
                        vec![item_json("4iV5W9uYEdYUVa79Axb7Rh", "After retry")],
                        0,
                        100,
                        1,
                        None,
                    ),
                )
            }
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let loaded = load_playlist(&auth, PLAYLIST_ID).await.unwrap();
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(loaded.tracks.len(), 1);
        assert_eq!(loaded.tracks[0].title, "After retry");
    }

    #[tokio::test]
    async fn quota_exceeded_stops_immediately_without_an_automatic_retry() {
        let temp = playlist_fixture();
        let server = MockServer::start(|_| {
            MockResponse::json(
                429,
                json!({
                    "error": {
                        "status": 429,
                        "message": "Too many requests",
                        "reason": "QUOTA_EXCEEDED"
                    }
                }),
            )
            .header("Retry-After", "120")
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let error = load_playlist(&auth, PLAYLIST_ID).await.unwrap_err();
        assert!(
            matches!(error, PlaylistError::QuotaExceeded(RetryAfter(Some(120)))),
            "unexpected error: {error}"
        );
        let message = error.to_string();
        assert!(message.contains("temporarily unavailable"), "{message}");
        assert!(message.contains("120 second(s)"), "{message}");
        assert_eq!(
            server.requests().len(),
            1,
            "QUOTA_EXCEEDED must never be retried automatically"
        );
    }

    #[tokio::test]
    async fn rate_limit_retries_are_bounded_to_three_retries() {
        let temp = playlist_fixture();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_for_server = Arc::clone(&attempts);
        let server = MockServer::start(move |_| {
            attempts_for_server.fetch_add(1, Ordering::SeqCst);
            MockResponse::json(
                429,
                json!({"error": {"status": 429, "message": "Too many requests"}}),
            )
            .header("Retry-After", "0")
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let error = load_playlist(&auth, PLAYLIST_ID).await.unwrap_err();
        assert!(matches!(
            error,
            PlaylistError::RateLimited(RetryAfter(Some(0)))
        ));
        assert_eq!(
            attempts.load(Ordering::SeqCst),
            4,
            "one initial request plus at most three retries"
        );
    }

    #[test]
    fn next_offset_parser_requires_an_offset_parameter() {
        assert_eq!(
            offset_from_next_url(
                "https://api.spotify.com/v1/playlists/x/items?offset=100&limit=100"
            ),
            Some(100)
        );
        assert_eq!(
            offset_from_next_url("https://api.spotify.com/v1/playlists/x/items?limit=100"),
            None
        );
        assert_eq!(offset_from_next_url("not a url"), None);
    }

    #[test]
    fn page_deserialization_exposes_renamed_item_field() {
        let page: Page<ApiPlaylistItem> = serde_json::from_value(page_json(
            vec![item_json("4iV5W9uYEdYUVa79Axb7Rh", "Present")],
            0,
            100,
            1,
            None,
        ))
        .unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(page.items[0].item.is_some());
    }

    #[tokio::test]
    async fn snapshot_fetch_is_a_single_minimal_fields_request() {
        let temp = playlist_fixture();
        let server = MockServer::start(|request| {
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, format!("/v1/playlists/{PLAYLIST_ID}"));
            assert!(
                request.query.contains("fields=snapshot_id"),
                "{}",
                request.query
            );
            assert_eq!(
                request.headers.get("authorization").map(String::as_str),
                Some("Bearer initial-access-token")
            );
            MockResponse::json(200, json!({"snapshot_id": "snapshot-abc"}))
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let snapshot = load_playlist_snapshot(&auth, PLAYLIST_ID).await.unwrap();
        assert_eq!(snapshot, "snapshot-abc");
        assert_eq!(server.requests().len(), 1);
    }

    #[tokio::test]
    async fn snapshot_quota_exhaustion_stops_without_retrying() {
        let temp = playlist_fixture();
        let server = MockServer::start(|_| {
            MockResponse::json(
                429,
                json!({
                    "error": {
                        "status": 429,
                        "message": "API rate limit exceeded",
                        "reason": "QUOTA_EXCEEDED"
                    }
                }),
            )
            .header("Retry-After", "120")
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );

        let error = load_playlist_snapshot(&auth, PLAYLIST_ID)
            .await
            .unwrap_err();
        assert!(
            matches!(error, PlaylistError::QuotaExceeded(RetryAfter(Some(120)))),
            "unexpected error: {error}"
        );
        assert_eq!(
            server.requests().len(),
            1,
            "a snapshot quota error must never be retried automatically"
        );
    }

    #[tokio::test]
    async fn lists_user_playlists_across_pages_with_display_metadata() {
        let temp = playlist_fixture();
        let server = MockServer::start(|request| {
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, "/v1/me/playlists");
            assert!(request.query.contains("limit=50"), "{}", request.query);
            let item = |id: &str, name: &str, owner: &str, count: u32, images: Value| {
                json!({
                    "collaborative": false,
                    "external_urls": {},
                    "href": format!("https://api.spotify.com/v1/playlists/{id}"),
                    "id": id,
                    "images": images,
                    "name": name,
                    "owner": {
                        "display_name": owner,
                        "external_urls": {},
                        "href": "https://api.spotify.com/v1/users/0000000000000000000000",
                        "id": "0000000000000000000000",
                        "type": "user",
                        "uri": "spotify:user:owner"
                    },
                    "public": true,
                    "snapshot_id": "snapshot",
                    "items": {"href": "https://api.spotify.com/v1/playlists/id/items", "total": count}
                })
            };
            if request.query.contains("offset=0") {
                let items = vec![
                    item(
                        "0000000000000000000001",
                        "Private mix",
                        "Alice",
                        12,
                        json!([
                            {"height": 640, "width": 640, "url": "https://i.scdn.co/image/large"},
                            {"height": 300, "width": 300, "url": "https://i.scdn.co/image/small"}
                        ]),
                    ),
                    item("0000000000000000000002", "   ", "Bob", 1, json!([])),
                ];
                MockResponse::json(
                    200,
                    json!({
                        "href": "https://api.spotify.com/v1/me/playlists",
                        "items": items,
                        "limit": 50,
                        "next": "https://api.spotify.com/v1/me/playlists?offset=50&limit=50",
                        "offset": 0,
                        "previous": null,
                        "total": 3
                    }),
                )
            } else if request.query.contains("offset=50") {
                MockResponse::json(
                    200,
                    json!({
                        "href": "https://api.spotify.com/v1/me/playlists",
                        "items": [item("0000000000000000000003", "Third", "Carol", 7, json!([]))],
                        "limit": 50,
                        "next": null,
                        "offset": 50,
                        "previous": null,
                        "total": 3
                    }),
                )
            } else {
                panic!("unexpected query: {}", request.query);
            }
        })
        .await;
        let auth = authenticator_for(
            &temp,
            format!("{}v1/", server.base_url()),
            AUTH_BASE.to_owned(),
        );
        let playlists = list_user_playlists(&auth).await.unwrap();
        assert_eq!(playlists.len(), 3);
        assert_eq!(playlists[0].id, "0000000000000000000001");
        assert_eq!(playlists[0].name, "Private mix");
        assert_eq!(playlists[0].owner, "Alice");
        assert_eq!(playlists[0].track_count, 12);
        assert_eq!(
            playlists[0].image_url.as_deref(),
            Some("https://i.scdn.co/image/large")
        );
        assert_eq!(playlists[1].name, "Untitled playlist");
        assert_eq!(playlists[2].id, "0000000000000000000003");
        assert_eq!(playlists[2].owner, "Carol");
        assert!(playlists[2].image_url.is_none());
        assert_eq!(server.requests().len(), 2);
    }
}
