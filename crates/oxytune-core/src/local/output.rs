//! Plays local files on the default audio device.
//!
//! One thread owns the decoder and the device stream. It keeps about two
//! seconds of audio ready and sleeps in between; while paused it blocks. The
//! next track is decoded into the same buffer, so tracks with the same sample
//! rate follow each other without a gap.
//!
//! The device is opened at the file's own sample rate when it supports it;
//! otherwise the audio is resampled. At volume 100 the samples are untouched.

use std::{
    collections::VecDeque,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, MutexGuard,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig, I24,
};
use rubato::{
    audioadapter_buffers::direct::InterleavedSlice, Fft, FixedSync, Indexing, Resampler,
    WindowFunction,
};
use tokio::sync::mpsc::UnboundedSender;

use super::{
    decode::{self, Source},
    LocalTrack,
};

/// Audio kept ready for the device.
const BUFFER_TARGET: Duration = Duration::from_millis(2000);
/// The buffer is refilled below this level.
const BUFFER_LOW: Duration = Duration::from_millis(1000);
/// Longest sleep while playing.
const MAX_SLEEP: Duration = Duration::from_millis(400);
/// How often the exact position is reported while playing.
const POSITION_INTERVAL: Duration = Duration::from_secs(5);
/// Length of the fade that hides the click of a pause or a seek.
const FADE: Duration = Duration::from_millis(12);
/// Attempts to reopen a device that disappeared.
const REOPEN_ATTEMPTS: usize = 8;
const REOPEN_DELAY: Duration = Duration::from_millis(400);
/// Input frames per conversion step. Latency does not matter here, so one long
/// filter is used for a steep cutoff.
const RESAMPLER_CHUNK: usize = 2048;

/// What the player is asked to do. `token` identifies one start of a track.
#[derive(Debug, Clone)]
pub enum PlayerCommand {
    /// Replaces the current track.
    Load {
        token: u64,
        track: Arc<LocalTrack>,
        start_ms: u64,
    },
    /// Track to play after the current one, answering [`PlayerEvent::NeedNext`].
    SetNext { token: u64, track: Arc<LocalTrack> },
    /// Forgets the next track, for example after a change of the queue. The
    /// player asks again.
    ClearNext,
    /// Continues after a pause.
    Play,
    /// Pauses; the position is kept.
    Pause,
    /// Moves within the current track.
    Seek(u64),
    /// Volume from 0 to 100.
    Volume(u8),
}

/// What the player reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEvent {
    /// The exact position, after every change and regularly while playing.
    Position {
        token: u64,
        position_ms: u64,
        playing: bool,
    },
    /// The current track is almost over: which one follows?
    NeedNext { token: u64 },
    /// Playback moved on to the track given with `SetNext`.
    Advanced { token: u64 },
    /// The track ended and no next track was given.
    Finished { token: u64 },
    /// The file cannot be played.
    Failed { token: u64, message: String },
    /// There is no usable audio device; playback is paused.
    DeviceLost { token: u64, message: String },
}

// Shared buffer -----------------------------------------------------------------

struct Boundary {
    /// Frames of the old track still to play.
    frames_left: u64,
}

/// State shared with the device callback.
struct Buffer {
    /// Interleaved stereo samples at the device rate.
    samples: VecDeque<f32>,
    rate: u32,
    playing: bool,
    /// Fade position, 0 (silent) to 1.
    fade: f32,
    gain: f32,
    gain_target: f32,
    /// Where the current track started playing, and how much was heard since.
    base_ms: u64,
    played: u64,
    boundary: Option<Boundary>,
    crossed: bool,
}

impl Buffer {
    fn frames(&self) -> u64 {
        (self.samples.len() / 2) as u64
    }

    fn position_ms(&self) -> u64 {
        self.base_ms + self.played * 1000 / u64::from(self.rate.max(1))
    }

    fn restart(&mut self, base_ms: u64) {
        self.samples.clear();
        self.boundary = None;
        self.crossed = false;
        self.base_ms = base_ms;
        self.played = 0;
        self.fade = 0.0;
    }

    /// Fills one device buffer. Runs on the real-time audio thread: no
    /// allocation, no I/O.
    fn render<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize) {
        let fade_step = 1.0 / (FADE.as_secs_f32() * self.rate as f32);
        for frame in out.chunks_mut(channels.max(1)) {
            if self
                .boundary
                .as_ref()
                .is_some_and(|boundary| boundary.frames_left == 0)
            {
                self.boundary = None;
                self.crossed = true;
                self.base_ms = 0;
                self.played = 0;
            }
            self.fade = if self.playing {
                (self.fade + fade_step).min(1.0)
            } else {
                (self.fade - fade_step).max(0.0)
            };
            let silent = (!self.playing && self.fade == 0.0) || self.samples.len() < 2;
            let (left, right) = if silent {
                (0.0, 0.0)
            } else {
                self.played += 1;
                if let Some(boundary) = &mut self.boundary {
                    boundary.frames_left -= 1;
                }
                // Glide to a new volume, then stay exactly on it.
                self.gain += (self.gain_target - self.gain) * 0.004;
                if (self.gain - self.gain_target).abs() < 1e-4 {
                    self.gain = self.gain_target;
                }
                let gain = self.gain * self.fade;
                (
                    self.samples.pop_front().unwrap_or(0.0) * gain,
                    self.samples.pop_front().unwrap_or(0.0) * gain,
                )
            };
            if let [mono] = frame {
                *mono = T::from_sample((left + right) * 0.5);
            } else {
                for (channel, sample) in frame.iter_mut().enumerate() {
                    *sample = T::from_sample(match channel {
                        0 => left,
                        1 => right,
                        _ => 0.0,
                    });
                }
            }
        }
    }
}

type SharedBuffer = Arc<Mutex<Buffer>>;

fn lock(buffer: &SharedBuffer) -> MutexGuard<'_, Buffer> {
    buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Perceived loudness is roughly the cube root of the amplitude.
fn volume_gain(volume: u8) -> f32 {
    (f32::from(volume.min(100)) / 100.0).powi(3)
}

// Device --------------------------------------------------------------------------

/// An open device stream. Dropping it closes the device.
trait OutputStream {
    fn play(&self) -> Result<(), String>;
    /// False when the device cannot pause; the stream is then closed.
    fn pause(&self) -> bool;
    /// An error that requires reopening the device.
    fn failure(&self) -> Option<String>;
}

/// Opens a stream, as close as possible to the wanted sample rate, that plays
/// the given buffer. The buffer's `rate` is set to the real one.
type OpenOutput =
    Box<dyn FnMut(u32, &SharedBuffer) -> Result<Box<dyn OutputStream>, String> + Send>;

#[cfg_attr(test, allow(dead_code))]
struct CpalOutput {
    stream: cpal::Stream,
    failure: Arc<Mutex<Option<String>>>,
}

impl OutputStream for CpalOutput {
    fn play(&self) -> Result<(), String> {
        self.stream.play().map_err(|error| error.to_string())
    }

    fn pause(&self) -> bool {
        self.stream.pause().is_ok()
    }

    fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Better formats first; every one of them holds at least 16-bit audio.
#[cfg_attr(test, allow(dead_code))]
fn format_rank(format: SampleFormat) -> Option<u8> {
    match format {
        SampleFormat::F32 => Some(0),
        SampleFormat::I32 => Some(1),
        SampleFormat::I24 => Some(2),
        SampleFormat::F64 => Some(3),
        SampleFormat::I16 => Some(4),
        SampleFormat::U16 => Some(5),
        _ => None,
    }
}

#[cfg_attr(test, allow(dead_code))]
fn choose_config(device: &Device, rate: u32) -> Result<(StreamConfig, SampleFormat), String> {
    let default = device
        .default_output_config()
        .map_err(|error| error.to_string())?;
    // Windows and macOS share the device at one rate. Asking for another one
    // only moves the resampling to the system, at a lower quality.
    let native_rates = cfg!(not(any(windows, target_os = "macos")));
    if native_rates {
        let best = device
            .supported_output_configs()
            .map_err(|error| error.to_string())?
            .filter(|range| range.channels() == 2)
            .filter_map(|range| Some((format_rank(range.sample_format())?, range)))
            .filter_map(|(rank, range)| Some((rank, range.try_with_sample_rate(rate)?)))
            .min_by_key(|(rank, _)| *rank);
        if let Some((_, config)) = best {
            return Ok((config.config(), config.sample_format()));
        }
    }
    if format_rank(default.sample_format()).is_none() {
        return Err("The audio device uses an unsupported sample format.".to_owned());
    }
    Ok((default.config(), default.sample_format()))
}

#[cfg_attr(test, allow(dead_code))]
fn open_default_device(rate: u32, buffer: &SharedBuffer) -> Result<Box<dyn OutputStream>, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| "No audio output device was found.".to_owned())?;
    let (config, format) = choose_config(&device, rate)?;
    lock(buffer).rate = config.sample_rate;
    let failure = Arc::new(Mutex::new(None));
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, buffer, &failure),
        SampleFormat::I32 => build::<i32>(&device, config, buffer, &failure),
        SampleFormat::I24 => build::<I24>(&device, config, buffer, &failure),
        SampleFormat::F64 => build::<f64>(&device, config, buffer, &failure),
        SampleFormat::U16 => build::<u16>(&device, config, buffer, &failure),
        _ => build::<i16>(&device, config, buffer, &failure),
    }
    .map_err(|error| format!("Could not open the audio device: {error}"))?;
    tracing::info!(
        requested_rate = rate,
        rate = config.sample_rate,
        channels = config.channels,
        %format,
        "Opened the audio device"
    );
    Ok(Box::new(CpalOutput { stream, failure }))
}

#[cfg_attr(test, allow(dead_code))]
fn build<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    buffer: &SharedBuffer,
    failure: &Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    let buffer = Arc::clone(buffer);
    let failure = Arc::clone(failure);
    device.build_output_stream(
        config,
        move |out: &mut [T], _| lock(&buffer).render(out, channels),
        move |error| match error.kind() {
            // The stream keeps working after these.
            ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {
                tracing::debug!(%error, "Audio stream notice");
            }
            _ => {
                *failure
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error.to_string());
            }
        },
        Some(Duration::from_secs(5)),
    )
}

// Sample rate conversion -------------------------------------------------------------

struct Converter {
    resampler: Fft<f32>,
    input: Vec<f32>,
    /// Leading output frames that are only the resampler's delay.
    delay: usize,
    scratch: Vec<f32>,
    /// Frames given and returned so far; they decide how much `finish` owes.
    received: u64,
    emitted: u64,
}

impl Converter {
    fn new(from: u32, to: u32) -> Result<Self, String> {
        let resampler = Fft::<f32>::new_custom(
            from as usize,
            to as usize,
            RESAMPLER_CHUNK,
            1,
            2,
            WindowFunction::BlackmanHarris2,
            FixedSync::Input,
        )
        .map_err(|error| error.to_string())?;
        let delay = resampler.output_delay();
        let scratch = vec![0.0; resampler.output_frames_max() * 2];
        Ok(Self {
            resampler,
            input: Vec::new(),
            delay,
            scratch,
            received: 0,
            emitted: 0,
        })
    }

    fn run(&mut self, offset: usize, valid: Option<usize>) -> Result<(usize, usize), String> {
        let frames = (self.input.len() - offset * 2) / 2;
        let input = InterleavedSlice::new(&self.input[offset * 2..], 2, frames)
            .map_err(|error| error.to_string())?;
        let capacity = self.scratch.len() / 2;
        let mut output = InterleavedSlice::new_mut(&mut self.scratch, 2, capacity)
            .map_err(|error| error.to_string())?;
        let indexing = valid.map(|partial_len| Indexing {
            input_offset: 0,
            output_offset: 0,
            partial_len: Some(partial_len),
            active_channels_mask: None,
        });
        self.resampler
            .process_into_buffer(&input, &mut output, indexing.as_ref())
            .map_err(|error| error.to_string())
    }

    fn take(&mut self, produced: usize, out: &mut Vec<f32>) {
        let skip = self.delay.min(produced);
        self.delay -= skip;
        self.emitted += (produced - skip) as u64;
        out.extend_from_slice(&self.scratch[skip * 2..produced * 2]);
    }

    fn convert(&mut self, samples: &[f32], out: &mut Vec<f32>) -> Result<(), String> {
        self.received += (samples.len() / 2) as u64;
        self.input.extend_from_slice(samples);
        let mut offset = 0;
        while self.input.len() / 2 - offset >= self.resampler.input_frames_next() {
            let (used, produced) = self.run(offset, None)?;
            offset += used;
            self.take(produced, out);
        }
        self.input.drain(..offset * 2);
        Ok(())
    }

    /// Emits the end of the audio still inside the resampler.
    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        let total = (self.received as f64 * self.resampler.resample_ratio()).round() as u64;
        let mut valid = self.input.len() / 2;
        self.input
            .resize(self.resampler.input_frames_max() * 2, 0.0);
        while self.emitted < total {
            let (_, produced) = self.run(0, Some(valid))?;
            if produced == 0 {
                break;
            }
            valid = 0;
            let before = out.len();
            self.take(produced, out);
            let excess = usize::try_from(self.emitted.saturating_sub(total)).unwrap_or(0);
            out.truncate((out.len() - excess * 2).max(before));
        }
        self.input.clear();
        Ok(())
    }
}

/// One track being decoded.
struct Decoding {
    token: u64,
    source: Box<dyn Source>,
}

#[cfg(not(test))]
fn default_output() -> OpenOutput {
    Box::new(open_default_device)
}

/// Tests never open a real audio device.
#[cfg(test)]
fn default_output() -> OpenOutput {
    fake::device(&fake::Recording::default(), None)
}

// Player thread --------------------------------------------------------------------

/// Handle of the playback thread. Dropping it stops playback and closes the
/// device.
pub struct Player {
    commands: Option<Sender<PlayerCommand>>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Starts the thread. The device is opened by the first `Load`.
    pub fn spawn(events: UnboundedSender<PlayerEvent>, volume: u8) -> Result<Self, String> {
        Self::spawn_with(events, volume, default_output())
    }

    fn spawn_with(
        events: UnboundedSender<PlayerEvent>,
        volume: u8,
        open: OpenOutput,
    ) -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("oxytune-audio".to_owned())
            .spawn(move || Worker::new(events, volume, open).run(&receiver))
            .map_err(|error| format!("Could not start the audio thread: {error}"))?;
        Ok(Self {
            commands: Some(sender),
            thread: Some(thread),
        })
    }

    /// Sends a command; commands run in order.
    pub fn send(&self, command: PlayerCommand) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop.
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker {
    events: UnboundedSender<PlayerEvent>,
    open: OpenOutput,
    buffer: SharedBuffer,
    stream: Option<Box<dyn OutputStream>>,
    stream_running: bool,
    /// The track being heard.
    current: Option<(u64, Arc<LocalTrack>)>,
    /// The track being decoded: the current one, or already the next one.
    decoding: Option<Decoding>,
    /// Sample rate of `converter`'s input, kept across tracks for gapless.
    source_rate: u32,
    converter: Option<Converter>,
    /// The next track, waiting for the current one to be decoded.
    next: Option<(u64, Arc<LocalTrack>)>,
    /// The next track whose audio is already in the buffer.
    queued: Option<(u64, Arc<LocalTrack>)>,
    next_requested: bool,
    finished_sent: bool,
    playing: bool,
    last_position: Instant,
}

impl Worker {
    fn new(events: UnboundedSender<PlayerEvent>, volume: u8, open: OpenOutput) -> Self {
        let gain = volume_gain(volume);
        Self {
            events,
            open,
            buffer: Arc::new(Mutex::new(Buffer {
                samples: VecDeque::new(),
                rate: 44_100,
                playing: false,
                fade: 0.0,
                gain,
                gain_target: gain,
                base_ms: 0,
                played: 0,
                boundary: None,
                crossed: false,
            })),
            stream: None,
            stream_running: false,
            current: None,
            decoding: None,
            source_rate: 0,
            converter: None,
            next: None,
            queued: None,
            next_requested: false,
            finished_sent: false,
            playing: false,
            last_position: Instant::now(),
        }
    }

    fn run(mut self, commands: &Receiver<PlayerCommand>) {
        loop {
            let received = match self.next_wake() {
                None => match commands.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
                Some(wait) => match commands.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            // A boundary crossed just before the command belongs to the past.
            self.report_crossing();
            if let Some(command) = received {
                self.handle(command);
            }
            self.tick();
        }
    }

    /// How long nothing has to be done, or `None` while idle.
    fn next_wake(&self) -> Option<Duration> {
        if !self.playing {
            // Let the fade-out finish before the device is paused.
            return self.stream_running.then_some(FADE * 3);
        }
        let buffer = lock(&self.buffer);
        let rate = u64::from(buffer.rate.max(1));
        let time = |frames: u64| Duration::from_micros(frames * 1_000_000 / rate);
        let left = time(buffer.frames());
        let until_event = match &buffer.boundary {
            Some(boundary) => time(boundary.frames_left),
            None if self.decoding.is_none() => left,
            None => MAX_SLEEP,
        };
        let until_refill = if self.decoding.is_some() {
            left.saturating_sub(BUFFER_LOW)
        } else {
            MAX_SLEEP
        };
        Some(
            until_event
                .min(until_refill)
                .clamp(Duration::from_millis(5), MAX_SLEEP),
        )
    }

    fn emit(&self, event: PlayerEvent) {
        let _ = self.events.send(event);
    }

    fn token(&self) -> u64 {
        self.current.as_ref().map_or(0, |(token, _)| *token)
    }

    fn report_position(&mut self) {
        if self.current.is_none() {
            return;
        }
        let position_ms = lock(&self.buffer).position_ms();
        self.last_position = Instant::now();
        self.emit(PlayerEvent::Position {
            token: self.token(),
            position_ms,
            playing: self.playing,
        });
    }

    fn handle(&mut self, command: PlayerCommand) {
        match command {
            PlayerCommand::Load {
                token,
                track,
                start_ms,
            } => self.load(token, track, start_ms),
            PlayerCommand::SetNext { token, track } => {
                if self.current.is_some() && self.queued.is_none() {
                    self.next = Some((token, track));
                }
            }
            PlayerCommand::ClearNext => self.clear_next(),
            PlayerCommand::Play => {
                if self.current.is_some() {
                    self.playing = true;
                    if self.start_stream() {
                        self.report_position();
                    }
                }
            }
            PlayerCommand::Pause => {
                self.playing = false;
                lock(&self.buffer).playing = false;
                self.report_position();
            }
            PlayerCommand::Seek(position_ms) => {
                if let Some((token, track)) = self.current.clone() {
                    self.fade_out();
                    self.start_decoding(token, track, position_ms);
                    if self.decoding.is_some() && (!self.playing || self.start_stream()) {
                        self.report_position();
                    }
                }
            }
            PlayerCommand::Volume(volume) => {
                lock(&self.buffer).gain_target = volume_gain(volume);
            }
        }
    }

    fn load(&mut self, token: u64, track: Arc<LocalTrack>, start_ms: u64) {
        self.fade_out();
        self.playing = true;
        self.current = Some((token, Arc::clone(&track)));
        self.start_decoding(token, track, start_ms);
        if self.decoding.is_some() && self.start_stream() {
            self.report_position();
        }
    }

    /// Fades the audio being heard out before it is cut, to avoid a click.
    fn fade_out(&self) {
        if !self.stream_running || !lock(&self.buffer).playing {
            return;
        }
        lock(&self.buffer).playing = false;
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(5));
            if lock(&self.buffer).fade == 0.0 {
                break;
            }
        }
    }

    /// Restarts the buffer with `track` at `start_ms`, on a device stream
    /// that suits its sample rate.
    fn start_decoding(&mut self, token: u64, track: Arc<LocalTrack>, start_ms: u64) {
        self.next = None;
        self.queued = None;
        self.next_requested = false;
        self.finished_sent = false;
        self.decoding = None;
        self.converter = None;
        lock(&self.buffer).restart(start_ms);
        let source = match decode::open(&track, start_ms) {
            Ok(source) => source,
            Err(message) => {
                self.current = None;
                self.playing = false;
                lock(&self.buffer).playing = false;
                self.emit(PlayerEvent::Failed { token, message });
                return;
            }
        };
        let rate = source.sample_rate();
        if rate != self.source_rate {
            self.stream = None;
            self.stream_running = false;
        }
        self.source_rate = rate;
        self.decoding = Some(Decoding { token, source });
    }

    /// Opens the device if needed and starts it. False without a device.
    fn start_stream(&mut self) -> bool {
        if self.stream.is_none() {
            if let Err(message) = self.open_stream() {
                self.lose_device(message);
                return false;
            }
        }
        self.fill();
        lock(&self.buffer).playing = true;
        if !self.stream_running {
            if let Some(Err(message)) = self.stream.as_ref().map(|stream| stream.play()) {
                self.lose_device(message);
                return false;
            }
            self.stream_running = true;
        }
        true
    }

    /// Opens the default device. Audio already buffered for another sample
    /// rate is decoded again from the same position.
    fn open_stream(&mut self) -> Result<(), String> {
        self.stream = None;
        self.stream_running = false;
        let (old_rate, position_ms, buffered) = {
            let buffer = lock(&self.buffer);
            (
                buffer.rate,
                buffer.position_ms(),
                !buffer.samples.is_empty(),
            )
        };
        match (self.open)(self.source_rate, &self.buffer) {
            Ok(stream) => self.stream = Some(stream),
            Err(message) => {
                lock(&self.buffer).rate = old_rate;
                return Err(message);
            }
        }
        if buffered && lock(&self.buffer).rate != old_rate {
            if let Some((token, track)) = self.current.clone() {
                self.start_decoding(token, track, position_ms);
            }
        }
        Ok(())
    }

    fn lose_device(&mut self, message: String) {
        tracing::warn!(error = %message, "The audio device is not available");
        self.stream = None;
        self.stream_running = false;
        self.playing = false;
        lock(&self.buffer).playing = false;
        self.emit(PlayerEvent::DeviceLost {
            token: self.token(),
            message,
        });
    }

    /// The device disappeared or changed: continue on the new default one.
    fn recover_device(&mut self, reason: &str) {
        tracing::warn!(reason, "Reopening the audio device");
        let mut result = Err(reason.to_owned());
        for attempt in 0..REOPEN_ATTEMPTS {
            if attempt > 0 {
                std::thread::sleep(REOPEN_DELAY);
            }
            // Close the broken stream before opening another one.
            self.stream = None;
            result = self.open_stream();
            if result.is_ok() {
                break;
            }
        }
        if let Err(message) = result {
            self.lose_device(message);
        } else if self.playing && self.start_stream() {
            self.report_position();
        }
    }

    fn clear_next(&mut self) {
        self.next = None;
        self.next_requested = false;
        if self.queued.take().is_some() {
            // Cut the next track out of the buffer again.
            {
                let mut buffer = lock(&self.buffer);
                if let Some(boundary) = buffer.boundary.take() {
                    let keep = usize::try_from(boundary.frames_left).unwrap_or(usize::MAX);
                    buffer.samples.truncate(keep.saturating_mul(2));
                }
            }
            self.decoding = None;
            self.converter = None;
        }
    }

    fn report_crossing(&mut self) {
        let crossed = std::mem::take(&mut lock(&self.buffer).crossed);
        if !crossed {
            return;
        }
        if let Some((token, track)) = self.queued.take() {
            self.current = Some((token, track));
            self.next_requested = false;
            self.finished_sent = false;
            self.emit(PlayerEvent::Advanced { token });
            self.report_position();
        }
    }

    fn tick(&mut self) {
        if let Some(reason) = self.stream.as_ref().and_then(|stream| stream.failure()) {
            self.recover_device(&reason);
        }
        if !self.playing {
            let faded = lock(&self.buffer).fade == 0.0;
            if self.stream_running && faded {
                if !self.stream.as_ref().is_some_and(|stream| stream.pause()) {
                    // Close a device that cannot pause; Play opens it again.
                    self.stream = None;
                }
                self.stream_running = false;
            }
            return;
        }
        self.fill();
        self.follow();
        if self.playing && self.last_position.elapsed() >= POSITION_INTERVAL {
            self.report_position();
        }
    }

    fn buffered(&self) -> Duration {
        let buffer = lock(&self.buffer);
        Duration::from_micros(buffer.frames() * 1_000_000 / u64::from(buffer.rate.max(1)))
    }

    /// Decodes until the buffer is full or the tracks are over.
    fn fill(&mut self) {
        if self.buffered() >= BUFFER_LOW && self.decoding.is_some() {
            return;
        }
        let mut samples = Vec::new();
        while self.buffered() < BUFFER_TARGET {
            let Some(decoding) = &mut self.decoding else {
                if !self.append_next() {
                    return;
                }
                continue;
            };
            samples.clear();
            let token = decoding.token;
            let more = match decoding.source.read(&mut samples) {
                Ok(more) => more,
                Err(message) => {
                    tracing::warn!(error = %message, "Decoding stopped early");
                    let unheard = {
                        let buffer = lock(&self.buffer);
                        buffer.played == 0 && buffer.samples.is_empty()
                    };
                    if token == self.token() && unheard {
                        // Nothing of it could be played at all.
                        self.decoding = None;
                        self.current = None;
                        self.playing = false;
                        lock(&self.buffer).playing = false;
                        self.emit(PlayerEvent::Failed { token, message });
                        return;
                    }
                    false
                }
            };
            if let Err(message) = self.push(&samples) {
                tracing::warn!(error = %message, "Sample rate conversion failed");
            }
            if !more {
                self.decoding = None;
            }
        }
    }

    fn push(&mut self, samples: &[f32]) -> Result<(), String> {
        let rate = lock(&self.buffer).rate;
        if rate == self.source_rate {
            lock(&self.buffer).samples.extend(samples);
            return Ok(());
        }
        if self.converter.is_none() {
            self.converter = Some(Converter::new(self.source_rate, rate)?);
        }
        let mut converted = Vec::new();
        if let Some(converter) = &mut self.converter {
            converter.convert(samples, &mut converted)?;
        }
        lock(&self.buffer).samples.extend(converted);
        Ok(())
    }

    fn flush_converter(&mut self) {
        if let Some(mut converter) = self.converter.take() {
            let mut rest = Vec::new();
            if converter.finish(&mut rest).is_ok() {
                lock(&self.buffer).samples.extend(rest);
            }
        }
    }

    /// The current track is fully decoded: continue with the next one when it
    /// fits the open device. Returns whether there is something to decode.
    fn append_next(&mut self) -> bool {
        if self.current.is_none() || self.queued.is_some() {
            return false;
        }
        let Some((token, track)) = self.next.take() else {
            self.flush_converter();
            if !self.next_requested {
                self.next_requested = true;
                self.emit(PlayerEvent::NeedNext {
                    token: self.token(),
                });
            }
            return false;
        };
        let source = match decode::open(&track, 0) {
            Ok(source) => source,
            Err(error) => {
                // Reported when the track is started for real.
                tracing::warn!(file = %track.path.display(), %error, "Could not prepare the next track");
                return false;
            }
        };
        if source.sample_rate() != self.source_rate {
            // The device must be reopened; done once the buffer is empty.
            self.next = Some((token, track));
            self.flush_converter();
            return false;
        }
        {
            let mut buffer = lock(&self.buffer);
            let frames_left = buffer.frames();
            buffer.boundary = Some(Boundary { frames_left });
        }
        self.decoding = Some(Decoding { token, source });
        self.queued = Some((token, track));
        true
    }

    /// Handles the end of the audio of the current track.
    fn follow(&mut self) {
        self.report_crossing();
        if self.decoding.is_some() || self.current.is_none() || self.queued.is_some() {
            return;
        }
        if lock(&self.buffer).frames() > 0 {
            return;
        }
        if let Some((token, track)) = self.next.take() {
            // Another sample rate: a clean restart on a matching stream.
            self.emit(PlayerEvent::Advanced { token });
            self.load(token, track, 0);
        } else if !self.finished_sent {
            self.finished_sent = true;
            self.playing = false;
            lock(&self.buffer).playing = false;
            self.emit(PlayerEvent::Finished {
                token: self.token(),
            });
        }
    }
}

#[cfg(test)]
mod fake {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A device that plays much faster than real time and records everything.
    struct FakeOutput {
        running: Arc<AtomicBool>,
        open: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl OutputStream for FakeOutput {
        fn play(&self) -> Result<(), String> {
            self.running.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn pause(&self) -> bool {
            self.running.store(false, Ordering::SeqCst);
            true
        }
        fn failure(&self) -> Option<String> {
            None
        }
    }

    impl Drop for FakeOutput {
        fn drop(&mut self) {
            self.open.store(false, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    pub(super) type Recording = Arc<Mutex<Vec<f32>>>;

    /// `fixed_rate` mimics a device that only supports one sample rate.
    pub(super) fn device(recording: &Recording, fixed_rate: Option<u32>) -> OpenOutput {
        let recording = Arc::clone(recording);
        Box::new(move |rate, buffer| {
            lock(buffer).rate = fixed_rate.unwrap_or(rate);
            let running = Arc::new(AtomicBool::new(false));
            let open = Arc::new(AtomicBool::new(true));
            let thread = std::thread::spawn({
                let (running, open) = (Arc::clone(&running), Arc::clone(&open));
                let (recording, buffer) = (Arc::clone(&recording), Arc::clone(buffer));
                move || {
                    let mut chunk = [0.0_f32; 1024];
                    while open.load(Ordering::SeqCst) {
                        if running.load(Ordering::SeqCst) {
                            lock(&buffer).render(&mut chunk, 2);
                            recording.lock().unwrap().extend_from_slice(&chunk);
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
            });
            Ok(Box::new(FakeOutput {
                running,
                open,
                thread: Some(thread),
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        fake::{device, Recording},
        *,
    };
    use crate::local::{library::Library, test_files::write_wav};
    use std::sync::atomic::AtomicBool;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    struct Fixture {
        _folder: tempfile::TempDir,
        tracks: Vec<Arc<LocalTrack>>,
        recording: Recording,
        player: Player,
        events: UnboundedReceiver<PlayerEvent>,
    }

    /// Every file holds a ramp: sample `i` of file `n` is unique.
    fn fixture(files: &[(u32, usize)], fixed_rate: Option<u32>) -> Fixture {
        let folder = tempfile::tempdir().unwrap();
        let mut start = 1_000;
        for (index, (rate, frames)) in files.iter().enumerate() {
            let samples: Vec<i16> = (0..*frames)
                .map(|frame| (start + frame % 20_000) as i16)
                .collect();
            start += *frames;
            write_wav(&folder.path().join(format!("{index}.wav")), *rate, &samples);
        }
        let listing = Library::new(folder.path())
            .scan(&AtomicBool::new(false))
            .unwrap();
        assert_eq!(listing.tracks.len(), files.len());
        let recording = Recording::default();
        let (sender, events) = unbounded_channel();
        let player = Player::spawn_with(sender, 100, device(&recording, fixed_rate)).unwrap();
        Fixture {
            _folder: folder,
            tracks: listing.tracks.into_iter().map(Arc::new).collect(),
            recording,
            player,
            events,
        }
    }

    impl Fixture {
        fn load(&self, token: u64, index: usize, start_ms: u64) {
            self.player.send(PlayerCommand::Load {
                token,
                track: Arc::clone(&self.tracks[index]),
                start_ms,
            });
        }

        fn set_next(&self, token: u64, index: usize) {
            self.player.send(PlayerCommand::SetNext {
                token,
                track: Arc::clone(&self.tracks[index]),
            });
        }

        async fn event(&mut self) -> PlayerEvent {
            tokio::time::timeout(Duration::from_secs(10), self.events.recv())
                .await
                .expect("the player should report an event")
                .expect("the player should be running")
        }

        /// The next event that is not a position report.
        async fn milestone(&mut self) -> PlayerEvent {
            loop {
                match self.event().await {
                    PlayerEvent::Position { .. } => {}
                    event => return event,
                }
            }
        }

        /// Everything heard, without silence, as 16-bit left samples.
        fn heard(&self) -> Vec<i32> {
            self.recording
                .lock()
                .unwrap()
                .chunks_exact(2)
                .map(|frame| (frame[0] * 32768.0).round() as i32)
                .collect()
        }
    }

    #[tokio::test]
    async fn tracks_follow_each_other_without_a_gap_and_bit_exact() {
        let mut fixture = fixture(&[(8_000, 9_000), (8_000, 6_000)], None);
        fixture.load(1, 0, 0);
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::NeedNext { token: 1 }
        );
        fixture.set_next(2, 1);
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::Advanced { token: 2 }
        );
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::NeedNext { token: 2 }
        );
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::Finished { token: 2 }
        );
        let heard = fixture.heard();
        // Skip the 12 ms fade-in, then require every sample in order.
        let from = heard.iter().position(|sample| *sample == 1_200).unwrap();
        let expected: Vec<i32> = (1_200..16_000).collect();
        assert_eq!(&heard[from..from + expected.len()], &expected[..]);
    }

    #[tokio::test]
    async fn another_sample_rate_continues_on_a_new_stream() {
        let mut fixture = fixture(&[(8_000, 4_000), (16_000, 4_000)], None);
        fixture.load(1, 0, 0);
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::NeedNext { token: 1 }
        );
        fixture.set_next(2, 1);
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::Advanced { token: 2 }
        );
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::NeedNext { token: 2 }
        );
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::Finished { token: 2 }
        );
        assert!(fixture.heard().contains(&8_999));
    }

    #[tokio::test]
    async fn a_cleared_next_track_is_never_heard_and_asked_again() {
        let mut fixture = fixture(&[(8_000, 40_000), (8_000, 2_000), (8_000, 3_000)], None);
        fixture.load(1, 0, 3_500);
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::NeedNext { token: 1 }
        );
        fixture.player.send(PlayerCommand::Pause);
        fixture.set_next(2, 1);
        fixture.player.send(PlayerCommand::Play);
        fixture.player.send(PlayerCommand::ClearNext);
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::NeedNext { token: 1 }
        );
        fixture.set_next(3, 2);
        assert_eq!(
            fixture.milestone().await,
            PlayerEvent::Advanced { token: 3 }
        );
    }

    #[tokio::test]
    async fn pause_keeps_the_position_and_seek_moves_it() {
        let mut fixture = fixture(&[(8_000, 80_000)], None);
        fixture.load(1, 0, 2_000);
        let PlayerEvent::Position {
            position_ms,
            playing: true,
            ..
        } = fixture.event().await
        else {
            panic!("expected the start position");
        };
        assert!((2_000..2_200).contains(&position_ms), "{position_ms}");
        fixture.player.send(PlayerCommand::Pause);
        let paused = loop {
            if let PlayerEvent::Position {
                position_ms,
                playing: false,
                ..
            } = fixture.event().await
            {
                break position_ms;
            }
        };
        fixture.player.send(PlayerCommand::Seek(6_000));
        let PlayerEvent::Position {
            position_ms,
            playing,
            ..
        } = fixture.event().await
        else {
            panic!("expected a position");
        };
        assert!(paused >= 2_000);
        assert_eq!((position_ms, playing), (6_000, false));
        tokio::time::sleep(Duration::from_millis(80)).await;
        let silent = fixture.heard().len();
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(
            fixture.heard().len(),
            silent,
            "a paused device must be idle"
        );
        fixture.player.send(PlayerCommand::Play);
        assert!(matches!(
            fixture.event().await,
            PlayerEvent::Position { playing: true, .. }
        ));
    }

    #[tokio::test]
    async fn a_damaged_file_is_reported() {
        let mut fixture = fixture(&[(8_000, 8_000)], None);
        std::fs::write(&fixture.tracks[0].path, b"not audio at all").unwrap();
        fixture.load(7, 0, 0);
        assert!(matches!(
            fixture.milestone().await,
            PlayerEvent::Failed { token: 7, .. }
        ));
    }

    #[test]
    fn resampling_keeps_the_exact_length_and_level() {
        for (from, to, frames) in [
            (44_100, 48_000, 44_100),
            (96_000, 44_100, 50_001),
            (48_000, 96_000, 300),
        ] {
            let samples: Vec<f32> = (0..frames)
                .flat_map(|frame| {
                    let angle = frame as f32 * 440.0 * std::f32::consts::TAU / from as f32;
                    [angle.sin() * 0.5; 2]
                })
                .collect();
            let mut converter = Converter::new(from, to).unwrap();
            let mut out = Vec::new();
            for chunk in samples.chunks(1_234) {
                converter.convert(chunk, &mut out).unwrap();
            }
            converter.finish(&mut out).unwrap();
            let expected = (frames as f64 * f64::from(to) / f64::from(from)).round() as i64;
            assert!(
                (out.len() as i64 / 2 - expected).abs() <= 2,
                "{from}->{to}: {} vs {expected}",
                out.len() / 2
            );
            if frames > 10_000 {
                // The middle must be the same sine, in time and level.
                let frame = out.len() / 4;
                let angle = frame as f32 * 440.0 * std::f32::consts::TAU / to as f32;
                assert!((out[frame * 2] - angle.sin() * 0.5).abs() < 0.02);
            }
        }
    }

    #[test]
    fn full_volume_leaves_samples_untouched() {
        assert_eq!(volume_gain(100), 1.0);
        assert_eq!(volume_gain(0), 0.0);
        assert!(volume_gain(40) < volume_gain(60));
    }
}
