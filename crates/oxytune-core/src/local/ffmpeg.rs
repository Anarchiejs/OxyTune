//! Optional support for less common formats through the user's own FFmpeg.
//!
//! OxyTune does not bundle FFmpeg. When `ffmpeg` and `ffprobe` are on the
//! `PATH`, files such as WMA, WavPack, Musepack, or DTS can be played too.

use std::{
    env,
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};

use serde_json::Value;

use super::{decode::Source, FileFormat};

/// Highest sample rate requested from FFmpeg.
const MAX_RATE: u32 = 192_000;

fn find(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&env::var_os("PATH")?)
        // An empty or relative entry would run a program from the current folder.
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&file))
        .find(|candidate| candidate.is_file())
}

/// Whether both FFmpeg programs are installed.
pub(super) fn available() -> bool {
    find("ffmpeg").is_some() && find("ffprobe").is_some()
}

fn command(name: &str) -> Result<Command, String> {
    let program = find(name).ok_or_else(|| format!("{name} is not installed."))?;
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: a short helper must not flash a console.
        command.creation_flags(0x0800_0000);
    }
    Ok(command)
}

/// An `-i` argument that FFmpeg cannot read as a protocol or an option.
fn input(path: &Path) -> OsString {
    let mut argument = OsString::from("file:");
    argument.push(path);
    argument
}

/// What `ffprobe` reports about a file.
pub(super) struct Probe {
    pub format: FileFormat,
    pub duration_ms: u64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

pub(super) fn probe(path: &Path) -> Result<Probe, String> {
    let output = command("ffprobe")?
        .args(["-v", "error", "-print_format", "json"])
        .args(["-show_format", "-show_streams", "-select_streams", "a:0"])
        .arg("-i")
        .arg(input(path))
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err("FFmpeg could not read this file.".to_owned());
    }
    let json: Value = serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    parse_probe(&json).ok_or_else(|| "The file has no audio.".to_owned())
}

fn parse_probe(json: &Value) -> Option<Probe> {
    let stream = json.get("streams")?.get(0)?;
    let container = json.get("format");
    let text = |value: Option<&Value>, key: &str| -> Option<String> {
        value?.get(key)?.as_str().map(str::to_owned)
    };
    let number = |value: Option<&Value>, key: &str| -> Option<f64> {
        let field = value?.get(key)?;
        field
            .as_f64()
            .or_else(|| field.as_str()?.parse::<f64>().ok())
    };
    let tag = |name: &str| {
        [container, Some(stream)]
            .into_iter()
            .flatten()
            .filter_map(|holder| holder.get("tags")?.as_object())
            .flatten()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let codec = text(Some(stream), "codec_name")?;
    let (label, lossless) = codec_label(&codec);
    let bits = ["bits_per_raw_sample", "bits_per_sample"]
        .into_iter()
        .filter_map(|key| number(Some(stream), key))
        .find(|bits| *bits > 0.0)
        .map(|bits| bits as u8);
    let bitrate = number(Some(stream), "bit_rate").or_else(|| number(container, "bit_rate"));
    let duration = number(container, "duration").or_else(|| number(Some(stream), "duration"));
    Some(Probe {
        format: FileFormat {
            codec: label,
            lossless,
            sample_rate_hz: number(Some(stream), "sample_rate").map(|rate| rate as u32),
            bit_depth: bits.filter(|_| lossless),
            bitrate_kbps: bitrate.map(|bitrate| (bitrate / 1000.0).round() as u32),
            channels: number(Some(stream), "channels").map(|channels| channels as u8),
        },
        duration_ms: duration.map_or(0, |seconds| (seconds * 1000.0) as u64),
        title: tag("title"),
        artist: tag("artist"),
        album: tag("album"),
    })
}

fn codec_label(codec: &str) -> (String, bool) {
    let (label, lossless) = match codec {
        "wavpack" => ("WavPack", true),
        "wmav1" | "wmav2" => ("WMA", false),
        "wmapro" => ("WMA Pro", false),
        "wmalossless" => ("WMA Lossless", true),
        "tta" => ("TTA", true),
        "tak" => ("TAK", true),
        "shorten" => ("Shorten", true),
        "musepack7" | "musepack8" => ("Musepack", false),
        "ac3" => ("Dolby Digital", false),
        "eac3" => ("Dolby Digital Plus", false),
        "truehd" => ("Dolby TrueHD", true),
        "mlp" => ("MLP", true),
        "dts" => ("DTS", false),
        "speex" => ("Speex", false),
        "dst" => ("DSD (DST)", true),
        other if other.starts_with("pcm_") => ("PCM", true),
        other if other.starts_with("amr") => ("AMR", false),
        other => return (other.to_ascii_uppercase(), false),
    };
    (label.to_owned(), lossless)
}

/// The attached picture of a file, if any.
pub(super) fn cover(path: &Path) -> Option<Vec<u8>> {
    let output = command("ffmpeg")
        .ok()?
        .args(["-v", "error", "-i"])
        .arg(input(path))
        .args(["-map", "0:v:0", "-frames:v", "1", "-c", "copy"])
        .args(["-f", "image2pipe", "-"])
        .output()
        .ok()?;
    (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
}

/// Decodes a file through a supervised FFmpeg process.
pub(super) struct FfmpegSource {
    child: Child,
    stdout: ChildStdout,
    rate: u32,
    /// Bytes of a sample split between two reads.
    pending: Vec<u8>,
}

impl FfmpegSource {
    pub(super) fn open(path: &Path, rate: Option<u32>, start_ms: u64) -> Result<Self, String> {
        let rate = rate.unwrap_or(48_000).clamp(8_000, MAX_RATE);
        let mut child = command("ffmpeg")?
            .args(["-v", "error", "-ss"])
            .arg(format!("{}.{:03}", start_ms / 1000, start_ms % 1000))
            .arg("-i")
            .arg(input(path))
            .args(["-map", "0:a:0", "-f", "f32le", "-ac", "2", "-ar"])
            .arg(rate.to_string())
            .arg("-")
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("Could not start FFmpeg: {error}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Could not read from FFmpeg.".to_owned())?;
        Ok(Self {
            child,
            stdout,
            rate,
            pending: Vec::new(),
        })
    }
}

impl Source for FfmpegSource {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let mut buffer = [0_u8; 32 * 1024];
        let read = self
            .stdout
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            return Ok(false);
        }
        self.pending.extend_from_slice(&buffer[..read]);
        // Whole stereo frames only.
        let whole = self.pending.len() / 8 * 8;
        out.extend(
            self.pending[..whole]
                .chunks_exact(4)
                .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        );
        self.pending.drain(..whole);
        Ok(true)
    }
}

impl Drop for FfmpegSource {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn probe_output_becomes_a_quality_and_tags() {
        let probe = parse_probe(&json!({
            "streams": [{
                "codec_name": "wavpack", "sample_rate": "96000", "channels": 2,
                "bits_per_raw_sample": "24", "tags": {"TITLE": " Song "}
            }],
            "format": {"duration": "12.5", "bit_rate": "2500000", "tags": {"artist": "Someone"}}
        }))
        .unwrap();
        assert_eq!(probe.format.codec, "WavPack");
        assert_eq!(probe.format.bit_depth, Some(24));
        assert_eq!(probe.format.sample_rate_hz, Some(96_000));
        assert_eq!(probe.format.bitrate_kbps, Some(2500));
        assert_eq!(probe.duration_ms, 12_500);
        assert_eq!(probe.title.as_deref(), Some("Song"));
        assert_eq!(probe.artist.as_deref(), Some("Someone"));
        assert!(parse_probe(&json!({"streams": []})).is_none());
    }

    #[test]
    fn lossy_codecs_report_no_bit_depth() {
        let probe = parse_probe(&json!({
            "streams": [{"codec_name": "wmav2", "sample_rate": "44100", "bits_per_sample": 16}]
        }))
        .unwrap();
        assert_eq!(probe.format.codec, "WMA");
        assert_eq!(probe.format.bit_depth, None);
    }
}
