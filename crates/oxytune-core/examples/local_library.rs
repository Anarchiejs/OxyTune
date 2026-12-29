//! Lists the audio files OxyTune finds in a folder and decodes each of them,
//! from the start and from the middle. Handy to check an unusual file:
//!
//! `cargo run -p oxytune-core --example local_library -- <folder>`

use std::sync::atomic::AtomicBool;

use oxytune_core::local::{
    decode,
    library::{read_cover, Library},
    LocalTrack,
};

/// Decodes to the end; returns the duration in ms, the RMS level, and the
/// pitch estimated from zero crossings.
fn decode_all(track: &LocalTrack, start_ms: u64) -> Result<(u64, f64, f64), String> {
    let mut source = decode::open(track, start_ms)?;
    let mut samples = Vec::new();
    while source.read(&mut samples)? {}
    let frames = samples.len() / 2;
    if frames == 0 {
        return Err("no samples".to_owned());
    }
    let left: Vec<f64> = samples.iter().step_by(2).map(|s| f64::from(*s)).collect();
    let energy: f64 = left.iter().map(|sample| sample * sample).sum();
    let crossings = left
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    let seconds = frames as f64 / f64::from(source.sample_rate());
    Ok((
        (seconds * 1000.0).round() as u64,
        (energy / frames as f64).sqrt(),
        crossings as f64 / seconds,
    ))
}

fn main() -> Result<(), String> {
    let folder = std::env::args()
        .nth(1)
        .ok_or("usage: local_library <folder>")?;
    let listing = Library::new(folder).scan(&AtomicBool::new(false))?;
    for track in &listing.tracks {
        let format = &track.format;
        println!(
            "{}\n  \"{}\" by {:?} on \"{}\", {} ms, cover: {:?} bytes\n  {} {:?}-bit {:?} Hz {:?} kbit/s ({:?})",
            track.track.uri,
            track.track.title,
            track.track.artists,
            track.track.album,
            track.track.duration_ms,
            read_cover(&track.path).map(|cover| cover.len()),
            format.codec,
            format.bit_depth,
            format.sample_rate_hz,
            format.bitrate_kbps,
            track.decoder,
        );
        for start in [0, track.track.duration_ms / 2] {
            match decode_all(track, start) {
                Ok((ms, rms, pitch)) => {
                    println!("  from {start} ms: {ms} ms, RMS {rms:.4}, pitch {pitch:.1} Hz");
                }
                Err(error) => println!("  from {start} ms: FAILED: {error}"),
            }
        }
    }
    println!(
        "{} tracks, {} unreadable, {} need FFmpeg",
        listing.tracks.len(),
        listing.unreadable,
        listing.need_ffmpeg
    );
    Ok(())
}
