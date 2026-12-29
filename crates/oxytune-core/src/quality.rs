//! Streaming quality of the supervised Spotify Soloist.
//!
//! Soloist has no option or WebSocket command to choose the streaming quality;
//! it only reports the one in use. The choice is stored per Connect device in
//! its `device_settings` cache file, so OxyTune edits that one value while
//! Soloist is stopped. This is **experimental and undocumented**: a new
//! Soloist build may change the file, in which case it is left untouched.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

/// Protobuf field numbers of one `device_settings` entry.
const ENTRY: u64 = 1;
const ENTRY_KEY: u64 = 1;
const ENTRY_SETTING: u64 = 2;
const ENTRY_VALUE: u64 = 3;
const ENTRY_UPDATED_AT: u64 = 4;
/// Field of the value message that holds an enumeration.
const VALUE_ENUM: u64 = 3;
/// Setting identifier of the streaming quality.
const STREAMING_QUALITY_SETTING: u64 = 1;

const WIRE_VARINT: u8 = 0;
const WIRE_FIXED64: u8 = 1;
const WIRE_BYTES: u8 = 2;
const WIRE_FIXED32: u8 = 5;

/// Streaming quality requested from Spotify Soloist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AudioQuality {
    /// Soloist's own default.
    #[default]
    Auto,
    /// Normal quality.
    Normal,
    /// High quality.
    High,
    /// Very high quality.
    VeryHigh,
    /// Lossless, when the account and the track offer it.
    Lossless,
}

impl AudioQuality {
    /// Setting values accepted by [`AudioQuality::from_setting`].
    pub const SETTINGS: [&'static str; 5] = ["auto", "normal", "high", "very-high", "lossless"];

    /// Reads a settings value; anything unknown means [`AudioQuality::Auto`].
    pub fn from_setting(value: &str) -> Self {
        match value {
            "normal" => Self::Normal,
            "high" => Self::High,
            "very-high" => Self::VeryHigh,
            "lossless" => Self::Lossless,
            _ => Self::Auto,
        }
    }

    /// Value Soloist stores, as measured with Soloist 2.1.1.5.
    fn stored_value(self) -> u64 {
        match self {
            Self::Auto => 0,
            Self::Normal => 2,
            Self::High => 3,
            Self::VeryHigh => 4,
            Self::Lossless => 5,
        }
    }
}

/// The quality Soloist reports for the loaded item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioQualityReport {
    /// `low`, `normal`, `high`, `very_high`, or `lossless`.
    pub tier: String,
    /// Source bit depth (16 or 24), when Soloist knows it.
    pub bit_depth: Option<u8>,
}

/// Stores `quality` for every paired user of `data_dir`. Soloist must be
/// stopped: it reads the file at startup and rewrites it while running.
///
/// Returns the number of files rewritten. Nothing is written before the first
/// pairing, or for [`AudioQuality::Auto`] when no other value is stored.
pub fn apply(data_dir: &Path, quality: AudioQuality) -> io::Result<usize> {
    let users = match fs::read_dir(data_dir.join("cache").join("Users")) {
        Ok(users) => users,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    let mut written = 0;
    for user in users {
        let path = user?.path().join("device_settings");
        let current = match fs::read(&path) {
            Ok(current) => current,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let Some(next) = rewrite(&current, quality, now_ms).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "unrecognized Spotify Soloist device settings; left untouched",
            )
        })?
        else {
            continue;
        };
        replace_file(&path, &next)?;
        written += 1;
    }
    Ok(written)
}

fn replace_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let temporary: PathBuf = path.with_extension("oxytune-tmp");
    fs::write(&temporary, contents)?;
    fs::rename(&temporary, path)
}

/// One decoded protobuf field and the bytes it came from.
struct Field<'a> {
    number: u64,
    wire: u8,
    varint: u64,
    bytes: &'a [u8],
    raw: &'a [u8],
}

fn read_varint(input: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *input.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn fields(input: &[u8]) -> Option<Vec<Field<'_>>> {
    let mut at = 0;
    let mut decoded = Vec::new();
    while at < input.len() {
        let start = at;
        let tag = read_varint(input, &mut at)?;
        let (number, wire) = (tag >> 3, (tag & 7) as u8);
        if number == 0 {
            return None;
        }
        let mut varint = 0;
        let mut bytes: &[u8] = &[];
        match wire {
            WIRE_VARINT => varint = read_varint(input, &mut at)?,
            WIRE_BYTES => {
                let length = usize::try_from(read_varint(input, &mut at)?).ok()?;
                let end = at.checked_add(length)?;
                bytes = input.get(at..end)?;
                at = end;
            }
            WIRE_FIXED64 | WIRE_FIXED32 => {
                at += if wire == WIRE_FIXED64 { 8 } else { 4 };
                if at > input.len() {
                    return None;
                }
            }
            _ => return None,
        }
        decoded.push(Field {
            number,
            wire,
            varint,
            bytes,
            raw: &input[start..at],
        });
    }
    Some(decoded)
}

fn push_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push((value as u8) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

fn push_number(output: &mut Vec<u8>, number: u64, value: u64) {
    push_varint(output, number << 3 | u64::from(WIRE_VARINT));
    push_varint(output, value);
}

fn push_bytes(output: &mut Vec<u8>, number: u64, value: &[u8]) {
    push_varint(output, number << 3 | u64::from(WIRE_BYTES));
    push_varint(output, value.len() as u64);
    output.extend_from_slice(value);
}

fn quality_entry(key: &[u8], value: u64, now_ms: u64) -> Vec<u8> {
    let mut stored = Vec::new();
    push_number(&mut stored, VALUE_ENUM, value);
    let mut entry = Vec::new();
    push_bytes(&mut entry, ENTRY_KEY, key);
    push_number(&mut entry, ENTRY_SETTING, STREAMING_QUALITY_SETTING);
    push_bytes(&mut entry, ENTRY_VALUE, &stored);
    push_number(&mut entry, ENTRY_UPDATED_AT, now_ms);
    entry
}

/// `None`: unrecognized file. `Some(None)`: nothing to change.
///
/// A newer timestamp makes the local value win over the one Spotify keeps for
/// the device, so an explicit quality is stamped again on every start.
fn rewrite(input: &[u8], quality: AudioQuality, now_ms: u64) -> Option<Option<Vec<u8>>> {
    let value = quality.stored_value();
    let mut output = Vec::with_capacity(input.len() + 16);
    // Device keys seen, and whether each already has a quality entry.
    let mut devices: Vec<(&[u8], bool)> = Vec::new();
    let mut changed = false;
    for field in fields(input)? {
        // Soloist also keeps other records in this file: copy them unchanged.
        if field.number != ENTRY || field.wire != WIRE_BYTES {
            output.extend_from_slice(field.raw);
            continue;
        }
        let entry = fields(field.bytes)?;
        let key = entry
            .iter()
            .find(|part| part.number == ENTRY_KEY && part.wire == WIRE_BYTES)?
            .bytes;
        let is_quality = entry
            .iter()
            .any(|part| part.number == ENTRY_SETTING && part.varint == STREAMING_QUALITY_SETTING);
        match devices.iter_mut().find(|(seen, _)| *seen == key) {
            Some((_, has_quality)) => *has_quality |= is_quality,
            None => devices.push((key, is_quality)),
        }
        if !is_quality {
            output.extend_from_slice(field.raw);
            continue;
        }
        let stored = match entry.iter().find(|part| part.number == ENTRY_VALUE) {
            Some(part) => fields(part.bytes)?
                .iter()
                .find(|inner| inner.number == VALUE_ENUM)
                .map_or(0, |inner| inner.varint),
            None => 0,
        };
        if quality == AudioQuality::Auto && stored == value {
            output.extend_from_slice(field.raw);
        } else {
            push_bytes(&mut output, ENTRY, &quality_entry(key, value, now_ms));
            changed = true;
        }
    }
    if quality != AudioQuality::Auto {
        for (key, _) in devices.iter().filter(|(_, has_quality)| !has_quality) {
            push_bytes(&mut output, ENTRY, &quality_entry(key, value, now_ms));
            changed = true;
        }
    }
    Some(changed.then_some(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &[u8] = &[0x1a, 0x03, b'd', b'e', b'v'];

    /// An entry as Soloist writes it, without a timestamp.
    fn entry(setting: u64, value: u64) -> Vec<u8> {
        let mut stored = Vec::new();
        push_number(&mut stored, VALUE_ENUM, value);
        let mut entry = Vec::new();
        push_bytes(&mut entry, ENTRY_KEY, KEY);
        push_number(&mut entry, ENTRY_SETTING, setting);
        push_bytes(&mut entry, ENTRY_VALUE, &stored);
        let mut file = Vec::new();
        push_bytes(&mut file, ENTRY, &entry);
        file
    }

    fn wrapped(value: u64, now_ms: u64) -> Vec<u8> {
        let mut file = Vec::new();
        push_bytes(&mut file, ENTRY, &quality_entry(KEY, value, now_ms));
        file
    }

    #[test]
    fn replaces_only_the_quality_entry() {
        let input = [entry(1, 0), entry(2, 1)].concat();
        let output = rewrite(&input, AudioQuality::Lossless, 1234)
            .unwrap()
            .unwrap();
        assert_eq!(output, [wrapped(5, 1234), entry(2, 1)].concat());
    }

    #[test]
    fn explicit_quality_is_stamped_again_even_when_stored() {
        let output = rewrite(&entry(1, 5), AudioQuality::Lossless, 99).unwrap();
        assert_eq!(output, Some(wrapped(5, 99)));
    }

    #[test]
    fn auto_only_reverts_a_stored_choice() {
        assert_eq!(rewrite(&entry(1, 0), AudioQuality::Auto, 1), Some(None));
        assert_eq!(rewrite(&entry(2, 1), AudioQuality::Auto, 1), Some(None));
        assert_eq!(
            rewrite(&entry(1, 5), AudioQuality::Auto, 1),
            Some(Some(wrapped(0, 1)))
        );
    }

    #[test]
    fn adds_the_entry_for_a_device_without_one() {
        let output = rewrite(&entry(2, 1), AudioQuality::High, 7)
            .unwrap()
            .unwrap();
        assert_eq!(output, [entry(2, 1), wrapped(3, 7)].concat());
    }

    #[test]
    fn other_records_are_copied_unchanged() {
        let mut other = Vec::new();
        push_bytes(&mut other, 2, &[0x0a, 0x00]);
        let input = [entry(1, 0), other.clone()].concat();
        let output = rewrite(&input, AudioQuality::Lossless, 3).unwrap().unwrap();
        assert_eq!(output, [wrapped(5, 3), other].concat());
    }

    #[test]
    fn unrecognized_files_are_refused() {
        assert_eq!(rewrite(b"not a protobuf", AudioQuality::Lossless, 1), None);
        let mut truncated = entry(1, 0);
        truncated.pop();
        assert_eq!(rewrite(&truncated, AudioQuality::Lossless, 1), None);
    }

    #[test]
    fn applies_to_the_paired_user_and_skips_an_unpaired_directory() {
        let root = std::env::temp_dir().join(format!("oxytune-quality-{}", std::process::id()));
        assert_eq!(apply(&root, AudioQuality::Lossless).unwrap(), 0);
        let user = root.join("cache/Users/someone-user");
        fs::create_dir_all(&user).unwrap();
        fs::write(user.join("device_settings"), entry(1, 0)).unwrap();
        assert_eq!(apply(&root, AudioQuality::Lossless).unwrap(), 1);
        assert_ne!(fs::read(user.join("device_settings")).unwrap(), entry(1, 0));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn settings_values_round_trip() {
        let parsed = AudioQuality::SETTINGS.map(AudioQuality::from_setting);
        assert_eq!(parsed.map(AudioQuality::stored_value), [0, 2, 3, 4, 5]);
        assert_eq!(AudioQuality::from_setting("?"), AudioQuality::Auto);
    }
}
