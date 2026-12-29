//! Finds the audio files of a folder and reads their tags and quality.
//!
//! The listing lives in memory only. A rescan reads again only the files
//! whose size or modification time changed.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering},
        Mutex,
    },
    time::SystemTime,
};

use lofty::{
    config::ParseOptions,
    file::{AudioFile, FileType, TaggedFile, TaggedFileExt},
    mp4::{AudioObjectType, Mp4Codec, Mp4File},
    picture::PictureType,
    probe::Probe,
    tag::{Accessor, ItemKey, Tag},
};

use super::{decode, ffmpeg, DecoderKind, FileFormat, LocalTrack, COVER_PREFIX, URI_PREFIX};
use crate::playlist::PlaylistTrack;

/// Extensions OxyTune decodes itself. Containers that normally hold video
/// (`mp4`, `mkv`, `webm`, `avi`, ...) are deliberately absent.
const NATIVE_EXTENSIONS: &[&str] = &[
    "mp3", "mp2", "mp1", "mpga", "flac", "wav", "wave", "aif", "aiff", "aifc", "caf", "ogg", "oga",
    "opus", "m4a", "m4b", "m4r", "aac", "alac", "mka", "weba", "ape", "dsf", "dff",
];
/// Audio extensions that need the user's FFmpeg.
const FFMPEG_EXTENSIONS: &[&str] = &[
    "wma", "wv", "tta", "tak", "mpc", "mp+", "mpp", "ac3", "eac3", "ec3", "dts", "dtshd", "mlp",
    "thd", "shn", "spx", "au", "snd", "amr", "awb", "oma", "aa3", "at3", "ra", "voc", "w64",
    "rf64",
];
/// Folder nesting limit.
const MAX_DEPTH: usize = 32;
const MAX_SCAN_THREADS: usize = 8;

/// The result of reading a folder.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    /// Playable files in folder order.
    pub tracks: Vec<LocalTrack>,
    /// Audio files that could not be read (damaged or protected).
    pub unreadable: usize,
    /// Audio files that would need FFmpeg, which is not installed.
    pub need_ffmpeg: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(Debug, Clone)]
enum Entry {
    Track(Box<LocalTrack>),
    Unreadable,
    NeedsFfmpeg,
}

/// One music folder and what is known about its files.
#[derive(Debug, Clone, Default)]
pub struct Library {
    root: PathBuf,
    entries: HashMap<PathBuf, (Stamp, Entry)>,
}

impl Library {
    /// Prepares a library without reading anything yet.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            entries: HashMap::new(),
        }
    }

    /// The music folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reads the folder and its subfolders. Blocking; stops early with an
    /// error when `cancel` becomes true.
    pub fn scan(&mut self, cancel: &AtomicBool) -> Result<Listing, String> {
        fs::read_dir(&self.root).map_err(|error| {
            format!(
                "Could not open the music folder {}: {error}",
                self.root.display()
            )
        })?;
        let mut found = Vec::new();
        let mut visited = HashSet::new();
        walk(&self.root, 0, &mut visited, &mut found, cancel);
        found.sort_by(|a, b| natural_path_order(&a.0, &b.0));

        let ffmpeg = ffmpeg::available();
        let fresh: Vec<&(PathBuf, Stamp)> = found
            .iter()
            .filter(|(path, stamp)| match self.entries.get(path) {
                Some((known, Entry::NeedsFfmpeg)) => ffmpeg || known != stamp,
                Some((known, _)) => known != stamp,
                None => true,
            })
            .collect();
        let read = read_all(&self.root, &fresh, ffmpeg, cancel);
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("Reading the music folder was cancelled.".to_owned());
        }
        let mut entries = HashMap::with_capacity(found.len());
        let mut listing = Listing::default();
        let mut read = read;
        for (path, stamp) in &found {
            let entry = read
                .remove(path)
                .or_else(|| self.entries.remove(path).map(|(_, entry)| entry));
            let Some(entry) = entry else { continue };
            match &entry {
                Entry::Track(track) => listing.tracks.push((**track).clone()),
                Entry::Unreadable => listing.unreadable += 1,
                Entry::NeedsFfmpeg => listing.need_ffmpeg += 1,
            }
            entries.insert(path.clone(), (*stamp, entry));
        }
        self.entries = entries;
        Ok(listing)
    }
}

fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

/// Whether the file name has a known audio extension.
pub fn is_audio_file(path: &Path) -> bool {
    extension(path).is_some_and(|extension| {
        NATIVE_EXTENSIONS.contains(&extension.as_str())
            || FFMPEG_EXTENSIONS.contains(&extension.as_str())
    })
}

fn walk(
    directory: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    found: &mut Vec<(PathBuf, Stamp)>,
    cancel: &AtomicBool,
) {
    // A linked folder can point back to one of its parents.
    let Ok(canonical) = directory.canonicalize() else {
        return;
    };
    if depth > MAX_DEPTH || !visited.insert(canonical) {
        return;
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(folder = %directory.display(), %error, "Skipping an unreadable folder");
            return;
        }
    };
    for entry in entries.flatten() {
        if cancel.load(AtomicOrdering::Relaxed) {
            return;
        }
        // Hidden entries, including macOS `._name.mp3` companions.
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            walk(&path, depth + 1, visited, found, cancel);
        } else if metadata.is_file() && is_audio_file(&path) {
            let stamp = Stamp {
                size: metadata.len(),
                modified: metadata.modified().ok(),
            };
            found.push((path, stamp));
        }
    }
}

fn read_all(
    root: &Path,
    files: &[&(PathBuf, Stamp)],
    ffmpeg: bool,
    cancel: &AtomicBool,
) -> HashMap<PathBuf, Entry> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |count| count.get())
        .min(MAX_SCAN_THREADS)
        .min(files.len());
    let position = AtomicUsize::new(0);
    let results = Mutex::new(HashMap::with_capacity(files.len()));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while !cancel.load(AtomicOrdering::Relaxed) {
                    let index = position.fetch_add(1, AtomicOrdering::Relaxed);
                    let Some((path, _)) = files.get(index) else {
                        break;
                    };
                    let entry = read_entry(root, path, ffmpeg);
                    results
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(path.clone(), entry);
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_entry(root: &Path, path: &Path, ffmpeg: bool) -> Entry {
    let extension = extension(path).unwrap_or_default();
    let native = NATIVE_EXTENSIONS.contains(&extension.as_str());
    let details = if native {
        read_with_lofty(path)
            .or_else(|| read_with_symphonia(path))
            .map(|mut details| {
                if details.needs_ffmpeg && ffmpeg {
                    details.decoder = DecoderKind::Ffmpeg;
                }
                details
            })
    } else {
        None
    };
    let details = match details {
        Some(details) => Some(details),
        None if ffmpeg => read_with_ffmpeg(path),
        None if !native => return Entry::NeedsFfmpeg,
        None => None,
    };
    match details {
        // DST-compressed DSDIFF has no built-in decoder.
        Some(details) if details.decoder == DecoderKind::Dsd && !decode::dsd_is_supported(path) => {
            Entry::NeedsFfmpeg
        }
        Some(details) => Entry::Track(Box::new(details.into_track(root, path))),
        None => {
            tracing::warn!(file = %path.display(), "Skipping an audio file that cannot be read");
            Entry::Unreadable
        }
    }
}

struct Details {
    title: Option<String>,
    artists: Vec<String>,
    album: Option<String>,
    duration_ms: u64,
    format: FileFormat,
    decoder: DecoderKind,
    /// The built-in decoder is limited for this file; prefer FFmpeg.
    needs_ffmpeg: bool,
}

impl Details {
    fn into_track(self, root: &Path, path: &Path) -> LocalTrack {
        let relative = path.strip_prefix(root).unwrap_or(path);
        let uri = format!(
            "{URI_PREFIX}{}",
            relative.to_string_lossy().replace('\\', "/")
        );
        let title = self.title.unwrap_or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        LocalTrack {
            track: PlaylistTrack {
                id: uri.clone(),
                uri,
                title,
                artists: self.artists,
                album: self.album.unwrap_or_default(),
                cover_url: path.to_str().map(|path| format!("{COVER_PREFIX}{path}")),
                duration_ms: self.duration_ms,
                is_playable: Some(true),
            },
            path: path.to_owned(),
            format: self.format,
            decoder: self.decoder,
        }
    }
}

fn clean(value: &str) -> Option<String> {
    let value = value.trim().trim_matches('\0').trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn tag_text(tag: &Tag) -> (Option<String>, Vec<String>, Option<String>) {
    let title = tag.title().and_then(|title| clean(&title));
    let collect = |key| -> Vec<String> { tag.get_strings(key).filter_map(clean).collect() };
    let mut artists = collect(ItemKey::TrackArtists);
    if artists.is_empty() {
        artists = collect(ItemKey::TrackArtist);
    }
    if artists.is_empty() {
        artists = collect(ItemKey::AlbumArtist);
    }
    artists.dedup();
    let album = tag.album().and_then(|album| clean(&album));
    (title, artists, album)
}

/// Every tag of the file, the format's usual tag first.
fn ordered_tags(file: &TaggedFile) -> impl Iterator<Item = &Tag> {
    let primary = file.primary_tag_type();
    file.primary_tag().into_iter().chain(
        file.tags()
            .iter()
            .filter(move |tag| tag.tag_type() != primary),
    )
}

fn read_with_lofty(path: &Path) -> Option<Details> {
    let options = ParseOptions::new().read_cover_art(false);
    let probe = Probe::open(path)
        .ok()?
        .options(options)
        .guess_file_type()
        .ok()?;
    let mut mp4 = None;
    let file: TaggedFile = if probe.file_type() == Some(FileType::Mp4) {
        let mut reader = BufReader::new(File::open(path).ok()?);
        let file = Mp4File::read_from(&mut reader, options).ok()?;
        let properties = file.properties();
        if properties.is_drm_protected() {
            return None;
        }
        mp4 = Some((properties.codec(), properties.audio_object_type()));
        file.into()
    } else {
        probe.read().ok()?
    };
    let properties = file.properties();
    let bit_depth = properties.bit_depth();
    let mut sample_rate = properties.sample_rate().filter(|rate| *rate > 0);
    let mut needs_ffmpeg = false;
    let mut decoder = DecoderKind::Native;
    let (codec, lossless) = match file.file_type() {
        FileType::Aac => ("AAC".to_owned(), false),
        FileType::Aiff => ("AIFF".to_owned(), true),
        FileType::Ape => {
            decoder = DecoderKind::Ape;
            ("APE".to_owned(), true)
        }
        FileType::Dff | FileType::Dsf => {
            decoder = DecoderKind::Dsd;
            (dsd_label(sample_rate), true)
        }
        FileType::Flac => ("FLAC".to_owned(), true),
        FileType::Mpeg => (mpeg_label(path), false),
        FileType::Mp4 => match mp4? {
            (Some(Mp4Codec::ALAC), _) => ("ALAC".to_owned(), true),
            (Some(Mp4Codec::FLAC), _) => ("FLAC".to_owned(), true),
            (Some(Mp4Codec::MP3), _) => ("MP3".to_owned(), false),
            (
                Some(Mp4Codec::AAC),
                Some(AudioObjectType::SpectralBandReplication | AudioObjectType::ParametricStereo),
            ) => {
                // The built-in decoder only plays the AAC-LC part of HE-AAC.
                needs_ffmpeg = true;
                ("HE-AAC".to_owned(), false)
            }
            (Some(Mp4Codec::AAC), _) => ("AAC".to_owned(), false),
            // Another codec in an MP4 container (Opus, AC-3).
            _ => return None,
        },
        FileType::Opus => {
            // Opus always decodes at 48 kHz; the header stores the input rate.
            sample_rate = Some(48_000);
            ("Opus".to_owned(), false)
        }
        FileType::Vorbis => ("Vorbis".to_owned(), false),
        // Compressed WAV (ADPCM, MP3 in WAV) has no usual bit depth.
        FileType::Wav if matches!(bit_depth, Some(8 | 16 | 24 | 32 | 64)) => {
            ("WAV".to_owned(), true)
        }
        _ => return None,
    };
    let duration_ms = u64::try_from(properties.duration().as_millis()).unwrap_or(0);
    if duration_ms == 0 {
        return None;
    }
    let format = FileFormat {
        codec,
        lossless,
        sample_rate_hz: sample_rate,
        bit_depth: bit_depth.filter(|depth| lossless && *depth > 0),
        bitrate_kbps: properties
            .audio_bitrate()
            .or(properties.overall_bitrate())
            .filter(|bitrate| *bitrate > 0),
        channels: properties.channels(),
    };
    let (mut title, mut artists, mut album) = (None, Vec::new(), None);
    for tag in ordered_tags(&file) {
        let (tag_title, tag_artists, tag_album) = tag_text(tag);
        title = title.or(tag_title);
        album = album.or(tag_album);
        if artists.is_empty() {
            artists = tag_artists;
        }
    }
    Some(Details {
        title,
        artists,
        album,
        duration_ms,
        format,
        decoder,
        needs_ffmpeg,
    })
}

fn mpeg_label(path: &Path) -> String {
    match extension(path).as_deref() {
        Some("mp2") => "MP2",
        Some("mp1") => "MP1",
        _ => "MP3",
    }
    .to_owned()
}

/// `DSD64`, `DSD128`, ... from the 1-bit sample rate.
fn dsd_label(sample_rate: Option<u32>) -> String {
    match sample_rate {
        // The 48 kHz family is named after the same multiples.
        Some(rate) if rate % 48_000 == 0 => format!("DSD{}", rate / 48_000),
        Some(rate) => format!("DSD{}", rate / 44_100),
        None => "DSD".to_owned(),
    }
}

/// CAF, Matroska audio, Ogg FLAC, and anything lofty does not recognize.
fn read_with_symphonia(path: &Path) -> Option<Details> {
    let info = decode::probe(path)?;
    Some(Details {
        title: info.title.as_deref().and_then(clean),
        artists: info.artist.as_deref().and_then(clean).into_iter().collect(),
        album: info.album.as_deref().and_then(clean),
        duration_ms: info.duration_ms,
        format: info.format,
        decoder: DecoderKind::Native,
        needs_ffmpeg: false,
    })
}

fn read_with_ffmpeg(path: &Path) -> Option<Details> {
    let probe = ffmpeg::probe(path).ok()?;
    Some(Details {
        title: probe.title,
        artists: probe.artist.into_iter().collect(),
        album: probe.album,
        duration_ms: probe.duration_ms,
        format: probe.format,
        decoder: DecoderKind::Ffmpeg,
        needs_ffmpeg: false,
    })
}

/// The cover art embedded in an audio file, as stored (JPEG, PNG, ...).
pub fn read_cover(path: &Path) -> Option<Vec<u8>> {
    let lofty = Probe::open(path)
        .ok()
        .and_then(|probe| probe.guess_file_type().ok())
        .and_then(|probe| probe.read().ok())
        .and_then(|file| {
            let pictures = || ordered_tags(&file).flat_map(|tag| tag.pictures());
            pictures()
                .find(|picture| picture.pic_type() == PictureType::CoverFront)
                .or_else(|| pictures().next())
                .map(|picture| picture.data().to_vec())
        });
    lofty
        .or_else(|| decode::probe(path).and_then(|info| info.cover))
        .or_else(|| ffmpeg::available().then(|| ffmpeg::cover(path)).flatten())
        .filter(|cover| !cover.is_empty())
}

/// Orders paths folder by folder, with numbers compared by value so that
/// `2.mp3` comes before `10.mp3`.
fn natural_path_order(a: &Path, b: &Path) -> Ordering {
    let mut left = a.components();
    let mut right = b.components();
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b)) => {
                let order = natural_order(
                    &a.as_os_str().to_string_lossy(),
                    &b.as_os_str().to_string_lossy(),
                );
                if order != Ordering::Equal {
                    return order;
                }
            }
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

fn natural_order(a: &str, b: &str) -> Ordering {
    let mut left = a.chars().flat_map(char::to_lowercase).peekable();
    let mut right = b.chars().flat_map(char::to_lowercase).peekable();
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |chars: &mut dyn FnMut() -> Option<char>| {
                    let mut digits = String::new();
                    while let Some(digit) = chars() {
                        digits.push(digit);
                    }
                    let trimmed = digits.trim_start_matches('0').to_owned();
                    (trimmed.len(), trimmed)
                };
                let x = number(&mut || left.next_if(char::is_ascii_digit));
                let y = number(&mut || right.next_if(char::is_ascii_digit));
                match x.cmp(&y) {
                    Ordering::Equal => {}
                    order => return order,
                }
            }
            (Some(x), Some(y)) if x == y => {
                left.next();
                right.next();
            }
            (Some(x), Some(y)) => return x.cmp(&y),
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::test_files::write_wav;

    fn scan(library: &mut Library) -> Listing {
        library.scan(&AtomicBool::new(false)).unwrap()
    }

    fn uris(listing: &Listing) -> Vec<&str> {
        listing
            .tracks
            .iter()
            .map(|file| file.track.uri.as_str())
            .collect()
    }

    #[test]
    fn only_audio_files_are_listed_in_natural_order() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir_all(root.join("Album/CD 2")).unwrap();
        fs::create_dir(root.join(".hidden")).unwrap();
        for name in [
            "10 b.wav",
            "2 a.WAV",
            "Album/CD 2/x.wav",
            ".hidden/no.wav",
            "._2 a.wav",
        ] {
            write_wav(&root.join(name), 8_000, &[100; 800]);
        }
        for name in [
            "film.mp4",
            "film.mkv",
            "cover.jpg",
            "list.m3u",
            "noextension",
        ] {
            fs::write(root.join(name), b"data").unwrap();
        }
        fs::write(root.join("broken.flac"), b"not a flac file").unwrap();
        let listing = scan(&mut Library::new(root));
        assert_eq!(
            uris(&listing),
            ["local:2 a.WAV", "local:10 b.wav", "local:Album/CD 2/x.wav"]
        );
        assert_eq!(listing.unreadable, 1);
        let first = &listing.tracks[0];
        assert_eq!(first.track.title, "2 a");
        assert_eq!(first.track.duration_ms, 100);
        assert_eq!(first.decoder, DecoderKind::Native);
    }

    #[test]
    fn a_rescan_follows_added_changed_and_removed_files() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        write_wav(&root.join("a.wav"), 8_000, &[100; 800]);
        write_wav(&root.join("b.wav"), 8_000, &[100; 800]);
        let mut library = Library::new(root);
        assert_eq!(scan(&mut library).tracks.len(), 2);
        fs::remove_file(root.join("a.wav")).unwrap();
        write_wav(&root.join("b.wav"), 8_000, &[100; 1600]);
        write_wav(&root.join("c.wav"), 8_000, &[100; 800]);
        let listing = scan(&mut library);
        assert_eq!(uris(&listing), ["local:b.wav", "local:c.wav"]);
        assert_eq!(listing.tracks[0].track.duration_ms, 200);
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let mut library = Library::new(folder.path().join("gone"));
        assert!(library.scan(&AtomicBool::new(false)).is_err());
    }

    #[test]
    fn numbers_are_ordered_by_value() {
        assert_eq!(natural_order("track 2", "Track 10"), Ordering::Less);
        assert_eq!(natural_order("01 a", "1 b"), Ordering::Less);
        assert_eq!(natural_order("b", "a10"), Ordering::Greater);
        assert_eq!(natural_order("same", "SAME"), Ordering::Equal);
    }

    #[test]
    fn dsd_rates_have_their_usual_names() {
        assert_eq!(dsd_label(Some(2_822_400)), "DSD64");
        assert_eq!(dsd_label(Some(5_644_800)), "DSD128");
        assert_eq!(dsd_label(Some(3_072_000)), "DSD64");
    }
}
