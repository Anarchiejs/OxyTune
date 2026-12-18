//! Persistent cover-art disk cache with data-URL delivery to the webview.
//!
//! The cache is keyed by the exact Spotify image URL. A cover already on disk
//! is never downloaded again; errors leave the UI to show its placeholder.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use sha2::{Digest, Sha256};

const MAX_COVER_BYTES: u64 = 6 * 1024 * 1024;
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
            .redirect(reqwest::redirect::Policy::limited(4))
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
        if parsed.scheme() != "https" {
            return Err("Cover URLs must use HTTPS.".to_owned());
        }
        let path = self.path_for(url);
        let bytes = if path.is_file() {
            fs::read(&path).map_err(|error| format!("Could not read cached cover: {error}"))?
        } else {
            let response = self
                .client
                .get(parsed)
                .send()
                .await
                .map_err(|error| format!("Could not download cover art: {error}"))?;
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
            let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let temporary = self
                .directory
                .join(format!("cover-{}-{nonce}.tmp", std::process::id()));
            fs::write(&temporary, &bytes)
                .map_err(|error| format!("Could not write cover cache: {error}"))?;
            fs::rename(&temporary, &path).map_err(|error| {
                let _ = fs::remove_file(&temporary);
                format!("Could not store cover cache: {error}")
            })?;
            bytes.to_vec()
        };
        let mime = sniff_mime(&bytes);
        Ok(format!("data:{mime};base64,{}", STANDARD.encode(&bytes)))
    }
}

fn sniff_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        "image/png"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_sniffing_covers_spotify_image_formats() {
        assert_eq!(sniff_mime(&[0xff, 0xd8, 0xff, 0xe0]), "image/jpeg");
        assert_eq!(
            sniff_mime(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
            "image/png"
        );
        assert_eq!(sniff_mime(b"GIF89a"), "image/gif");
        assert_eq!(sniff_mime(b"RIFF0000WEBP"), "image/webp");
        assert_eq!(sniff_mime(b"other"), "image/jpeg");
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
}
