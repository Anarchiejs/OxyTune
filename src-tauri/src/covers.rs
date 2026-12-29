//! Persistent cover-art disk cache with data-URL delivery to the webview.
//!
//! The cache is keyed by the exact Spotify image URL. A cover already on disk
//! is never downloaded again; errors leave the UI to show its placeholder.
//! The art embedded in local audio files is extracted into the same cache.

use std::{
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use oxytune_core::local::{
    library::{is_audio_file, read_cover},
    COVER_PREFIX,
};
use sha2::{Digest, Sha256};

const MAX_COVER_BYTES: u64 = 6 * 1024 * 1024;
/// Art embedded in the user's own files can be a large scan.
const MAX_LOCAL_COVER_BYTES: u64 = 24 * 1024 * 1024;
const MAX_CACHE_FILES: usize = 400;
const MAX_CACHE_BYTES: u64 = 80 * 1024 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Disk cache and HTTP client for album cover images.
pub struct CoverCache {
    directory: PathBuf,
    client: reqwest::Client,
}

impl CoverCache {
    /// Creates the cache under `<config>/covers`.
    pub fn new(config_dir: &Path) -> Result<Self, String> {
        let directory = config_dir.join("covers");
        fs::create_dir_all(&directory)
            .map_err(|error| format!("Could not create the cover cache: {error}"))?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 4 {
                    attempt.error("too many cover redirects")
                } else if allowed_cover_url(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|error| format!("Could not create the cover HTTP client: {error}"))?;
        Ok(Self { directory, client })
    }

    fn path_for(&self, url: &str) -> PathBuf {
        let digest = Sha256::digest(url.as_bytes());
        self.directory.join(format!("{digest:x}.img"))
    }

    /// Returns a cached or freshly downloaded cover as a data URL.
    pub async fn data_url(&self, url: &str) -> Result<String, String> {
        let parsed =
            reqwest::Url::parse(url).map_err(|error| format!("Invalid cover URL: {error}"))?;
        if !allowed_cover_url(&parsed) {
            return Err("Cover URLs must be HTTPS Spotify image addresses.".to_owned());
        }
        reject_private_host(&parsed).await?;
        let path = self.path_for(url);
        let bytes = if path.is_file() {
            let metadata = fs::metadata(&path)
                .map_err(|error| format!("Could not read cached cover: {error}"))?;
            if metadata.len() > MAX_COVER_BYTES {
                return Err("Cover art is larger than the allowed limit.".to_owned());
            }
            fs::read(&path).map_err(|error| format!("Could not read cached cover: {error}"))?
        } else {
            let response = self
                .client
                .get(parsed)
                .send()
                .await
                .map_err(|error| format!("Could not download cover art: {error}"))?;
            if !allowed_cover_url(response.url()) {
                return Err("Cover art redirected away from Spotify's image servers.".to_owned());
            }
            if !response.status().is_success() {
                return Err(format!(
                    "Spotify's image server returned HTTP {}.",
                    response.status().as_u16()
                ));
            }
            if response
                .content_length()
                .is_some_and(|length| length > MAX_COVER_BYTES)
            {
                return Err("Cover art is larger than the allowed limit.".to_owned());
            }
            let bytes = response
                .bytes()
                .await
                .map_err(|error| format!("Could not read cover art: {error}"))?;
            if bytes.is_empty() || bytes.len() as u64 > MAX_COVER_BYTES {
                return Err("Cover art was empty or larger than the allowed limit.".to_owned());
            }
            if sniff_mime(&bytes).is_none() {
                return Err("Cover art was not a recognized image.".to_owned());
            }
            self.evict_if_needed(bytes.len() as u64)?;
            self.store(&path, &bytes)?;
            bytes.to_vec()
        };
        if bytes.len() as u64 > MAX_COVER_BYTES {
            return Err("Cover art is larger than the allowed limit.".to_owned());
        }
        to_data_url(&bytes)
    }

    /// The cached image file with the art embedded in a local audio file.
    ///
    /// `reference` must name an audio file inside `folder`, the configured
    /// music folder. Blocking.
    pub fn local_file(&self, reference: &str, folder: &Path) -> Result<PathBuf, String> {
        let audio = local_audio_path(reference, folder)
            .ok_or_else(|| "The cover is not in the music folder.".to_owned())?;
        let metadata = fs::metadata(&audio)
            .map_err(|error| format!("Could not read the audio file: {error}"))?;
        // A retagged file gets a new cache entry.
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |time| time.as_nanos());
        let key = format!("{reference}|{}|{modified}", metadata.len());
        let stem = self.path_for(&key);
        for (_, extension) in LOCAL_IMAGE_TYPES {
            let cached = stem.with_extension(extension);
            if cached.is_file() {
                return Ok(cached);
            }
        }
        let bytes = read_cover(&audio).ok_or_else(|| "The file has no cover art.".to_owned())?;
        if bytes.len() as u64 > MAX_LOCAL_COVER_BYTES {
            return Err("Cover art is larger than the allowed limit.".to_owned());
        }
        let extension = sniff_mime(&bytes)
            .and_then(|mime| LOCAL_IMAGE_TYPES.iter().find(|(known, _)| *known == mime))
            .map(|(_, extension)| *extension)
            .ok_or_else(|| "Cover art was not a recognized image.".to_owned())?;
        self.evict_if_needed(bytes.len() as u64)?;
        let path = stem.with_extension(extension);
        self.store(&path, &bytes)?;
        Ok(path)
    }

    /// Like [`CoverCache::local_file`], as a data URL for the webview.
    pub fn local_data_url(&self, reference: &str, folder: &Path) -> Result<String, String> {
        let path = self.local_file(reference, folder)?;
        let bytes =
            fs::read(path).map_err(|error| format!("Could not read cached cover: {error}"))?;
        to_data_url(&bytes)
    }

    fn store(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temporary = self
            .directory
            .join(format!("cover-{}-{nonce}.tmp", std::process::id()));
        fs::write(&temporary, bytes)
            .map_err(|error| format!("Could not write cover cache: {error}"))?;
        fs::rename(&temporary, path).map_err(|error| {
            let _ = fs::remove_file(&temporary);
            format!("Could not store cover cache: {error}")
        })
    }

    fn evict_if_needed(&self, incoming: u64) -> Result<(), String> {
        let mut files = Vec::new();
        let mut total = 0_u64;
        let entries = fs::read_dir(&self.directory)
            .map_err(|error| format!("Could not read the cover cache: {error}"))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_cached_cover(&path) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            total = total.saturating_add(metadata.len());
            files.push((metadata.modified().ok(), path, metadata.len()));
        }
        if files.len() < MAX_CACHE_FILES && total.saturating_add(incoming) <= MAX_CACHE_BYTES {
            return Ok(());
        }
        files.sort_by_key(|(modified, _, _)| *modified);
        for (_, path, length) in files {
            if fs::read_dir(&self.directory)
                .map(|entries| {
                    entries
                        .flatten()
                        .filter(|entry| is_cached_cover(&entry.path()))
                        .count()
                })
                .unwrap_or(0)
                < MAX_CACHE_FILES
                && total.saturating_add(incoming) <= MAX_CACHE_BYTES
            {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(length);
            }
        }
        Ok(())
    }
}

/// Image types accepted for local covers. The file extension matters to the
/// system media controls, which read the cached file themselves.
const LOCAL_IMAGE_TYPES: [(&str, &str); 5] = [
    ("image/jpeg", "jpg"),
    ("image/png", "png"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
    ("image/bmp", "bmp"),
];

fn is_cached_cover(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension == "img"
                || LOCAL_IMAGE_TYPES
                    .iter()
                    .any(|(_, known)| *known == extension)
        })
}

fn to_data_url(bytes: &[u8]) -> Result<String, String> {
    let mime =
        sniff_mime(bytes).ok_or_else(|| "Cover art was not a recognized image.".to_owned())?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

/// Resolves a `local-cover:` reference to an audio file of the music folder.
fn local_audio_path(reference: &str, folder: &Path) -> Option<PathBuf> {
    let path = PathBuf::from(reference.strip_prefix(COVER_PREFIX)?);
    let inside = !folder.as_os_str().is_empty()
        && path.starts_with(folder)
        && !path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir));
    (inside && is_audio_file(&path)).then_some(path)
}

/// Whether a cover reference belongs to a local audio file.
pub fn is_local_cover(reference: &str) -> bool {
    reference.starts_with(COVER_PREFIX)
}

pub fn allowed_cover_url_str(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .is_some_and(|parsed| allowed_cover_url(&parsed))
}

pub fn allowed_cover_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "i.scdn.co"
        || host == "scdn.co"
        || host.ends_with(".scdn.co")
        || host == "spotifycdn.com"
        || host.ends_with(".spotifycdn.com")
}

async fn reject_private_host(url: &reqwest::Url) -> Result<(), String> {
    let Some(host) = url.host_str() else {
        return Err("Cover URLs must include a host.".to_owned());
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !is_public_ip(ip) {
            return Err("Cover URLs must not target a private address.".to_owned());
        }
        return Ok(());
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let addresses = tokio::net::lookup_host((host, port))
        .await
        .map_err(|error| format!("Could not resolve the cover host: {error}"))?;
    for address in addresses {
        if !is_public_ip(address.ip()) {
            return Err("Cover URLs must not resolve to a private address.".to_owned());
        }
    }
    Ok(())
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.octets()[0] == 0)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    !(ip.is_loopback() || ip.is_unspecified() || ip.is_unique_local() || ip.is_unicast_link_local())
}

fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_sniffing_covers_spotify_image_formats() {
        assert_eq!(sniff_mime(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(
            sniff_mime(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
            Some("image/png")
        );
        assert_eq!(sniff_mime(b"GIF89a"), Some("image/gif"));
        assert_eq!(sniff_mime(b"RIFF0000WEBP"), Some("image/webp"));
        assert_eq!(sniff_mime(b"other"), None);
    }

    #[test]
    fn cache_key_is_a_stable_sha256_file_name() {
        let cache = CoverCache {
            directory: PathBuf::from("covers"),
            client: reqwest::Client::new(),
        };
        let first = cache.path_for("https://i.scdn.co/image/example");
        let second = cache.path_for("https://i.scdn.co/image/example");
        assert_eq!(first, second);
        assert_eq!(
            first.file_name().unwrap().to_string_lossy().len(),
            64 + ".img".len()
        );
        assert_ne!(
            first,
            cache.path_for("https://image-cdn-ak.spotifycdn.com/image/example")
        );
    }

    #[test]
    fn only_https_spotify_image_hosts_are_accepted() {
        assert!(allowed_cover_url(
            &reqwest::Url::parse("https://i.scdn.co/image/example").unwrap()
        ));
        assert!(allowed_cover_url(
            &reqwest::Url::parse("https://image-cdn-ak.spotifycdn.com/image/example").unwrap()
        ));
        assert!(!allowed_cover_url(
            &reqwest::Url::parse("http://i.scdn.co/image/example").unwrap()
        ));
        assert!(!allowed_cover_url(
            &reqwest::Url::parse("https://example.com/image.jpg").unwrap()
        ));
        assert!(!allowed_cover_url(
            &reqwest::Url::parse("https://127.0.0.1/image.jpg").unwrap()
        ));
    }

    #[test]
    fn local_covers_only_come_from_audio_files_in_the_music_folder() {
        let folder = std::env::temp_dir().join("oxytune-music");
        let reference = |path: &Path| format!("{COVER_PREFIX}{}", path.display());
        let song = folder.join("Album/song.flac");
        assert_eq!(
            local_audio_path(&reference(&song), &folder),
            Some(song.clone())
        );
        assert!(local_audio_path(&reference(&folder.join("secret.txt")), &folder).is_none());
        assert!(local_audio_path(&reference(&folder.join("../other/song.mp3")), &folder).is_none());
        assert!(local_audio_path(&reference(&song), &folder.join("Other")).is_none());
        assert!(local_audio_path(&reference(&song), Path::new("")).is_none());
        assert!(local_audio_path(&song.to_string_lossy(), &folder).is_none());
    }
}
