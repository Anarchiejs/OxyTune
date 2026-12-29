//! Playback of the user's own audio files.
//!
//! [`library`] finds the audio files of one folder and reads their tags,
//! quality, and cover art; [`decode`] turns a file into samples; [`output`]
//! plays them on the default audio device. Nothing here touches Spotify, the
//! network, or Soloist.

pub mod decode;
mod ffmpeg;
pub mod library;
pub mod output;
#[cfg(test)]
pub(crate) mod test_files;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::playlist::PlaylistTrack;

/// Prefix of the URIs that identify local files (`local:<relative path>`).
pub const URI_PREFIX: &str = "local:";
/// Prefix of the cover references of local files (`local-cover:<path>`).
pub const COVER_PREFIX: &str = "local-cover:";

/// The real format of an audio file, as stored in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFormat {
    /// Codec name, for example `FLAC`, `AAC`, or `DSD64`.
    pub codec: String,
    /// Whether the codec keeps every bit of the source.
    pub lossless: bool,
    /// Sample rate in Hz.
    pub sample_rate_hz: Option<u32>,
    /// Bits per sample; lossy codecs have none.
    pub bit_depth: Option<u8>,
    /// Average audio bitrate in kbit/s.
    pub bitrate_kbps: Option<u32>,
    /// Number of channels.
    pub channels: Option<u8>,
}

/// Which decoder reads a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecoderKind {
    /// Symphonia: MP3, FLAC, WAV, AIFF, AAC, ALAC, Ogg Vorbis, Opus, CAF, MKA.
    Native,
    /// Monkey's Audio.
    Ape,
    /// DSD (DSF and uncompressed DSDIFF), converted to PCM.
    Dsd,
    /// Any other format, through an FFmpeg installed by the user.
    Ffmpeg,
}

/// One playable audio file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTrack {
    /// The entry used by the queue and the interface.
    pub track: PlaylistTrack,
    /// Where the file is.
    pub path: PathBuf,
    /// The quality shown in the player.
    pub format: FileFormat,
    /// Which decoder reads it.
    pub decoder: DecoderKind,
}
