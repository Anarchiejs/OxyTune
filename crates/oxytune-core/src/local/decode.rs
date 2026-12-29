//! Turns an audio file into interleaved stereo 32-bit float samples at the
//! file's own sample rate. A 32-bit float holds 24-bit audio exactly.

use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
    sync::OnceLock,
};

use ape_decoder::ApeDecoder;
use dsd_file::{dff, dsf};
use dsd_pcm::{BitOrder, Decimator, Filter};
use symphonia::core::{
    codecs::{
        audio::{
            well_known::{
                CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP1, CODEC_ID_MP2,
                CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS,
            },
            AudioCodecId, AudioCodecParameters, AudioDecoder, AudioDecoderOptions,
        },
        registry::CodecRegistry,
    },
    errors::Error,
    formats::{probe::Hint, FormatOptions, FormatReader, SeekMode, SeekTo, Track, TrackType},
    io::MediaSourceStream,
    meta::{MetadataOptions, MetadataRevision, StandardTag, StandardVisualKey},
    units::{Time, TimeBase},
};

use super::{ffmpeg, DecoderKind, FileFormat, LocalTrack};

/// Decoding restarts this long before a seek target, because lossy codecs
/// need the preceding packets to rebuild their state.
const PREROLL_MS: u64 = 120;
/// Damaged packets in a row after which the file is given up.
const MAX_BAD_PACKETS: usize = 200;

/// A stream of interleaved stereo samples.
pub trait Source: Send {
    /// Sample rate of the samples returned by [`Source::read`].
    fn sample_rate(&self) -> u32;
    /// Appends the next samples to `out`. `Ok(false)` is the end of the file.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String>;
}

/// Opens a file and positions it at `start_ms`.
pub fn open(track: &LocalTrack, start_ms: u64) -> Result<Box<dyn Source>, String> {
    Ok(match track.decoder {
        DecoderKind::Native => Box::new(SymphoniaSource::open(&track.path, start_ms)?),
        DecoderKind::Ape => Box::new(ApeSource::open(&track.path, start_ms)?),
        DecoderKind::Dsd => Box::new(DsdSource::open(&track.path, start_ms)?),
        DecoderKind::Ffmpeg => Box::new(ffmpeg::FfmpegSource::open(
            &track.path,
            track.format.sample_rate_hz,
            start_ms,
        )?),
    })
}

/// Mixes interleaved samples of any channel count down (or up) to stereo.
///
/// Surround channels follow the usual WAVE order (L, R, C, LFE, then
/// surrounds). The low-frequency channel is left out, as is customary, and
/// the result is scaled so that it can never clip.
fn mix_to_stereo(input: &[f32], channels: usize, out: &mut Vec<f32>) {
    const CENTER: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match channels {
        0 => {}
        1 => out.extend(input.iter().flat_map(|sample| [*sample, *sample])),
        2 => out.extend_from_slice(input),
        _ => {
            let has_center = channels != 4;
            let lfe = (channels >= 6).then_some(3);
            let mut left = vec![0.0_f32; channels];
            let mut right = vec![0.0_f32; channels];
            left[0] = 1.0;
            right[1] = 1.0;
            for channel in 2..channels {
                if Some(channel) == lfe {
                    continue;
                }
                if has_center && channel == 2 {
                    left[channel] = CENTER;
                    right[channel] = CENTER;
                    continue;
                }
                // Surrounds come in left/right pairs; a lone last one is
                // a rear center.
                let first_surround = match (has_center, lfe) {
                    (true, Some(_)) => 4,
                    (true, None) => 3,
                    (false, _) => 2,
                };
                let index = channel - first_surround;
                if index % 2 == 0 && channel + 1 == channels {
                    left[channel] = CENTER;
                    right[channel] = CENTER;
                } else if index % 2 == 0 {
                    left[channel] = CENTER;
                } else {
                    right[channel] = CENTER;
                }
            }
            let scale = 1.0 / left.iter().sum::<f32>().max(right.iter().sum());
            for frame in input.chunks_exact(channels) {
                let mix = |gains: &[f32]| -> f32 {
                    frame.iter().zip(gains).map(|(a, b)| a * b).sum::<f32>() * scale
                };
                out.push(mix(&left));
                out.push(mix(&right));
            }
        }
    }
}

// Symphonia -----------------------------------------------------------------

fn codecs() -> &'static CodecRegistry {
    static CODECS: OnceLock<CodecRegistry> = OnceLock::new();
    CODECS.get_or_init(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_audio_decoder::<symphonia_opus::OpusDecoder>();
        registry
    })
}

fn open_format(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(extension);
    }
    symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| error.to_string())
}

fn audio_track(format: &dyn FormatReader) -> Option<(&Track, &AudioCodecParameters)> {
    let track = format
        .first_track_known_codec(TrackType::Audio)
        .or_else(|| format.default_track(TrackType::Audio))?;
    Some((track, track.codec_params.as_ref()?.audio()?))
}

struct SymphoniaSource {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    rate: u32,
    /// Samples decoded while opening.
    first: Vec<f32>,
    /// Drop everything before this time.
    skip_until_ms: Option<u64>,
    scratch: Vec<f32>,
}

impl SymphoniaSource {
    fn open(path: &Path, start_ms: u64) -> Result<Self, String> {
        let mut format = open_format(path)?;
        let (track, params) =
            audio_track(format.as_ref()).ok_or_else(|| "The file has no audio.".to_owned())?;
        let decoder = codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|error| error.to_string())?;
        let track_id = track.id;
        let time_base = track.time_base;
        let rate = params.sample_rate.unwrap_or(44_100);
        if start_ms > 0 {
            let target = start_ms.saturating_sub(PREROLL_MS);
            format
                .seek(
                    SeekMode::Accurate,
                    SeekTo::Time {
                        time: Time::from_millis(i64::try_from(target).unwrap_or(0)),
                        track_id: Some(track_id),
                    },
                )
                .map_err(|error| error.to_string())?;
        }
        let mut source = Self {
            format,
            decoder,
            track_id,
            time_base,
            rate,
            first: Vec::new(),
            skip_until_ms: (start_ms > 0).then_some(start_ms),
            scratch: Vec::new(),
        };
        // The decoder is the only reliable source of the real output rate.
        let mut first = Vec::new();
        while first.is_empty() && source.decode_packet(&mut first)? {}
        source.first = first;
        Ok(source)
    }

    /// Decodes one packet. `Ok(true)` can come without samples.
    fn decode_packet(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let mut bad_packets = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(false),
                // Many files simply stop in the middle of a packet.
                Err(Error::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false)
                }
                Err(Error::ResetRequired) => return Ok(false),
                Err(error) => return Err(error.to_string()),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let packet_ms = self.time_base.and_then(|base| {
                let start = packet.pts.checked_add(packet.trim_start)?;
                Some(base.calc_time(start)?.as_secs_f64() * 1000.0)
            });
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(Error::DecodeError(reason)) => {
                    bad_packets += 1;
                    if bad_packets > MAX_BAD_PACKETS {
                        return Err(format!("The file is damaged: {reason}"));
                    }
                    continue;
                }
                Err(error) => return Err(error.to_string()),
            };
            self.rate = decoded.spec().rate();
            let channels = decoded.num_planes();
            self.scratch.clear();
            decoded.copy_to_vec_interleaved(&mut self.scratch);
            let mut samples = self.scratch.as_slice();
            if let Some(target) = self.skip_until_ms {
                let frames = samples.len() / channels.max(1);
                let ahead = packet_ms.map_or(0.0, |start| target as f64 - start);
                let skip = (ahead * f64::from(self.rate) / 1000.0).round().max(0.0) as usize;
                if skip >= frames {
                    return Ok(true);
                }
                samples = &samples[skip * channels..];
                self.skip_until_ms = None;
            }
            mix_to_stereo(samples, channels, out);
            return Ok(true);
        }
    }
}

impl Source for SymphoniaSource {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        if !self.first.is_empty() {
            out.append(&mut self.first);
            return Ok(true);
        }
        self.decode_packet(out)
    }
}

/// What Symphonia knows about a file.
pub(super) struct Info {
    pub format: FileFormat,
    pub duration_ms: u64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover: Option<Vec<u8>>,
}

pub(super) fn probe(path: &Path) -> Option<Info> {
    let mut format = open_format(path).ok()?;
    let (track, params) = audio_track(format.as_ref())?;
    codecs().get_audio_decoder(params.codec)?;
    let rate = params.sample_rate;
    let duration_ms = track
        .time_base
        .zip(track.duration)
        .and_then(|(base, duration)| base.calc_duration(duration))
        .map(|time| time.as_millis())
        .or_else(|| {
            let frames = i128::from(track.num_frames?);
            Some(frames * 1000 / i128::from(rate.filter(|rate| *rate > 0)?))
        })
        .or_else(|| {
            let media = format.media_info();
            Some(media.time_base?.calc_duration(media.duration?)?.as_millis())
        })
        .and_then(|millis| u64::try_from(millis).ok())
        .unwrap_or(0);
    let (codec, lossless) = codec_label(params.codec);
    let size = std::fs::metadata(path).map_or(0, |metadata| metadata.len());
    let file_format = FileFormat {
        codec: codec.to_owned(),
        lossless,
        sample_rate_hz: if params.codec == CODEC_ID_OPUS {
            Some(48_000)
        } else {
            rate
        },
        bit_depth: params
            .bits_per_sample
            .filter(|_| lossless)
            .and_then(|bits| u8::try_from(bits).ok()),
        bitrate_kbps: (duration_ms > 0)
            .then(|| u32::try_from(size * 8 / duration_ms).ok())
            .flatten(),
        channels: params
            .channels
            .as_ref()
            .and_then(|channels| u8::try_from(channels.count()).ok()),
    };
    let mut info = Info {
        format: file_format,
        duration_ms,
        title: None,
        artist: None,
        album: None,
        cover: None,
    };
    let mut metadata = format.metadata();
    if let Some(revision) = metadata.skip_to_latest() {
        read_tags(revision, &mut info);
    }
    Some(info)
}

fn read_tags(revision: &MetadataRevision, info: &mut Info) {
    let containers = std::iter::once(&revision.media)
        .chain(revision.per_track.iter().map(|track| &track.metadata));
    for container in containers {
        for tag in &container.tags {
            match &tag.std {
                Some(StandardTag::TrackTitle(value)) if info.title.is_none() => {
                    info.title = Some(value.to_string());
                }
                Some(StandardTag::Artist(value)) if info.artist.is_none() => {
                    info.artist = Some(value.to_string());
                }
                Some(StandardTag::Album(value)) if info.album.is_none() => {
                    info.album = Some(value.to_string());
                }
                _ => {}
            }
        }
        let front = container
            .visuals
            .iter()
            .find(|visual| visual.usage == Some(StandardVisualKey::FrontCover))
            .or_else(|| container.visuals.first());
        if let Some(visual) = front.filter(|_| info.cover.is_none()) {
            info.cover = Some(visual.data.to_vec());
        }
    }
}

fn codec_label(codec: AudioCodecId) -> (&'static str, bool) {
    match codec {
        CODEC_ID_FLAC => ("FLAC", true),
        CODEC_ID_ALAC => ("ALAC", true),
        CODEC_ID_AAC => ("AAC", false),
        CODEC_ID_MP3 => ("MP3", false),
        CODEC_ID_MP2 => ("MP2", false),
        CODEC_ID_MP1 => ("MP1", false),
        CODEC_ID_VORBIS => ("Vorbis", false),
        CODEC_ID_OPUS => ("Opus", false),
        codec => {
            let name = codecs()
                .get_audio_decoder(codec)
                .map_or("", |decoder| decoder.codec.info.short_name);
            if name.starts_with("adpcm") {
                ("ADPCM", false)
            } else {
                ("PCM", true)
            }
        }
    }
}

// Monkey's Audio --------------------------------------------------------------

struct ApeSource {
    decoder: ApeDecoder<BufReader<File>>,
    next_frame: u32,
    skip_frames: usize,
}

impl ApeSource {
    fn open(path: &Path, start_ms: u64) -> Result<Self, String> {
        let file = File::open(path).map_err(|error| error.to_string())?;
        let mut decoder =
            ApeDecoder::new(BufReader::new(file)).map_err(|error| error.to_string())?;
        if decoder.info().is_floating_point {
            return Err("Floating-point APE files are not supported.".to_owned());
        }
        let sample = start_ms * u64::from(decoder.info().sample_rate) / 1000;
        let position = decoder.seek(sample).map_err(|error| error.to_string())?;
        Ok(Self {
            decoder,
            next_frame: position.frame_index,
            skip_frames: position.skip_samples as usize,
        })
    }
}

impl Source for ApeSource {
    fn sample_rate(&self) -> u32 {
        self.decoder.info().sample_rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        if self.next_frame >= self.decoder.total_frames() {
            return Ok(false);
        }
        let bytes = self
            .decoder
            .decode_frame(self.next_frame)
            .map_err(|error| error.to_string())?;
        self.next_frame += 1;
        let info = self.decoder.info();
        let channels = usize::from(info.channels);
        let samples = pcm_to_float(
            &bytes,
            info.bits_per_sample,
            info.is_big_endian,
            info.is_signed_8bit,
        )?;
        let skip = std::mem::take(&mut self.skip_frames) * channels;
        mix_to_stereo(samples.get(skip..).unwrap_or(&[]), channels, out);
        Ok(true)
    }
}

fn pcm_to_float(
    bytes: &[u8],
    bits: u16,
    big_endian: bool,
    signed_8bit: bool,
) -> Result<Vec<f32>, String> {
    let width = usize::from(bits / 8);
    if !matches!(bits, 8 | 16 | 24 | 32) {
        return Err(format!("{bits}-bit audio is not supported."));
    }
    let scale = 1.0 / (1_u64 << (bits - 1)) as f64;
    Ok(bytes
        .chunks_exact(width)
        .map(|sample| {
            if width == 1 {
                let value = if signed_8bit {
                    i32::from(sample[0] as i8)
                } else {
                    i32::from(sample[0]) - 128
                };
                return (f64::from(value) * scale) as f32;
            }
            // Left-align in 32 bits, then shift back to extend the sign.
            let mut word = [0_u8; 4];
            if big_endian {
                word[..width].copy_from_slice(sample);
            } else {
                for (target, byte) in word.iter_mut().zip(sample.iter().rev()) {
                    *target = *byte;
                }
            }
            let value = i32::from_be_bytes(word) >> (32 - u32::from(bits));
            (f64::from(value) * scale) as f32
        })
        .collect())
}

// DSD -------------------------------------------------------------------------

enum DsdLayout {
    /// DSF: one block per channel after another; the last one is padded.
    Blocks { size: usize },
    /// DSDIFF: channels interleaved byte by byte.
    Interleaved,
}

struct DsdSource {
    file: BufReader<File>,
    layout: DsdLayout,
    channels: usize,
    decimator: Decimator,
    /// Bytes per channel left in the file.
    remaining: u64,
    /// Bytes per channel to skip in the next block (DSF seeks).
    skip_bytes: usize,
    finished: bool,
}

/// Whether the built-in DSD decoder can play the file (DST-compressed DSDIFF
/// cannot).
pub(super) fn dsd_is_supported(path: &Path) -> bool {
    DsdSource::open(path, 0).is_ok()
}

impl DsdSource {
    fn open(path: &Path, start_ms: u64) -> Result<Self, String> {
        let mut file = BufReader::new(File::open(path).map_err(|error| error.to_string())?);
        let mut magic = [0_u8; 4];
        file.read_exact(&mut magic)
            .and_then(|()| file.seek(SeekFrom::Start(0)))
            .map_err(|error| error.to_string())?;
        let (layout, order, channels, rate, total, data_offset) = if &magic == b"DSD " {
            let header = dsf::read_header(&mut file).map_err(|error| error.to_string())?;
            let order = if header.bits_per_sample == 8 {
                BitOrder::MsbFirst
            } else {
                BitOrder::LsbFirst
            };
            (
                DsdLayout::Blocks {
                    size: header.block_size as usize,
                },
                order,
                header.channels as usize,
                header.sample_rate,
                header.payload_bytes_per_channel(),
                dsf::DATA_OFFSET,
            )
        } else {
            let header = dff::read_header(&mut file).map_err(|error| error.to_string())?;
            if header.dst_frames.is_some() {
                return Err("DST-compressed DSD needs FFmpeg.".to_owned());
            }
            (
                DsdLayout::Interleaved,
                BitOrder::MsbFirst,
                usize::from(header.channels),
                header.sample_rate,
                header.bytes_per_channel(),
                header.data_offset,
            )
        };
        let decimator = Decimator::new(rate, channels)
            .map_err(|error| error.to_string())?
            .with_filter(Filter::Audio)
            .with_bit_order(order);
        let start = (start_ms * u64::from(rate) / 8000).min(total);
        let (offset, skip_bytes) = match layout {
            DsdLayout::Blocks { size } => {
                let block = start / size as u64;
                (
                    block * size as u64 * channels as u64,
                    (start % size as u64) as usize,
                )
            }
            DsdLayout::Interleaved => (start * channels as u64, 0),
        };
        file.seek(SeekFrom::Start(data_offset + offset))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            file,
            layout,
            channels,
            decimator,
            remaining: total - start,
            skip_bytes,
            finished: false,
        })
    }

    /// Feeds the next bytes to the decimator; false at the end of the data.
    fn feed(&mut self, pcm: &mut Vec<f64>) -> Result<bool, String> {
        if self.remaining == 0 {
            return Ok(false);
        }
        let per_channel = match self.layout {
            DsdLayout::Blocks { size } => size,
            DsdLayout::Interleaved => 4096_u64.min(self.remaining) as usize,
        };
        let mut buffer = vec![0_u8; per_channel * self.channels];
        if self.file.read_exact(&mut buffer).is_err() {
            // A truncated file ends here.
            self.remaining = 0;
            return Ok(false);
        }
        let used = match self.layout {
            DsdLayout::Blocks { size } => {
                let skip = std::mem::take(&mut self.skip_bytes);
                let end = (skip as u64 + self.remaining).min(size as u64) as usize;
                let planes: Vec<&[u8]> = buffer
                    .chunks_exact(size)
                    .map(|plane| &plane[skip..end])
                    .collect();
                self.decimator
                    .process_planar(&planes, pcm)
                    .map_err(|error| error.to_string())?;
                end - skip
            }
            DsdLayout::Interleaved => {
                self.decimator
                    .process_interleaved(&buffer, pcm)
                    .map_err(|error| error.to_string())?;
                per_channel
            }
        };
        self.remaining -= used as u64;
        Ok(true)
    }
}

impl Source for DsdSource {
    fn sample_rate(&self) -> u32 {
        self.decimator.output_rate()
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        if self.finished {
            return Ok(false);
        }
        let mut pcm = Vec::new();
        if !self.feed(&mut pcm)? {
            self.finished = true;
            self.decimator.finish(&mut pcm);
        }
        let samples: Vec<f32> = pcm.iter().map(|sample| *sample as f32).collect();
        mix_to_stereo(&samples, self.channels, out);
        Ok(true)
    }
}
