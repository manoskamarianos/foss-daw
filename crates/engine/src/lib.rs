use std::f32::consts::{FRAC_PI_4, TAU};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Represents a Sine wave
///
/// Phase represents where you are in the wave, increment
/// how far the phase moves per sample, and sample rate is
/// the samples per second
pub struct Sine {
    phase: f32,
    increment: f32,
    sample_rate: f32,
}

impl Sine {
    pub fn new(frequency: f32, sample_rate: f32) -> Self {
        Self {
            phase: 0.0,
            increment: frequency / sample_rate,
            sample_rate,
        }
    }

    /// Returns the current sample and advances the phase.
    pub fn next_sample(&mut self) -> f32 {
        let sample = (self.phase * TAU).sin();
        self.phase = (self.phase + self.increment).fract();
        sample
    }

    /// Changes the frequency.
    pub fn set_frequency(&mut self, frequency: f32) {
        self.increment = frequency / self.sample_rate;
    }
}

/// Whether playback is running, where it is, and the tempo.
pub struct Transport {
    playing: bool,
    position: u64,
    tempo: f64,
    sample_rate: f64,
}

impl Transport {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            playing: false,
            position: 0,
            tempo: 120.0,
            sample_rate,
        }
    }

    /// Converts the position from frames to beats, using the current tempo.
    pub fn position_in_beats(&self) -> f64 {
        self.position as f64 / self.sample_rate * self.tempo / 60.0
    }

    /// True during the first 50 ms of each beat, when the metronome sounds.
    fn is_on_beat(&self) -> bool {
        let frames_per_beat = self.sample_rate * 60.0 / self.tempo;
        let offset = self.position as f64 % frames_per_beat;
        offset < self.sample_rate * 0.05
    }
}

/// A piece of recorded audio
pub struct Clip {
    /// Stereo samples, interleaved: [L, R, L, R, ...]. SHare with teh app, never copied.
    samples: Arc<[f32]>,
    /// The frame where the clip starts on the timeline
    start: u64,
}

impl Clip {
    pub fn new(samples: Arc<[f32]>, start: u64) -> Self {
        Self { samples, start }
    }

    /// Returns the (left, right) pair at a timeline position, or silence outside the clip.
    fn frame_at(&self, position: u64) -> (f32, f32) {
        let Some(offset) = position.checked_sub(self.start) else {
            return (0.0, 0.0);
        };
        let index = offset as usize * 2;
        match self.samples.get(index..index + 2) {
            Some(&[left, right]) => (left, right),
            _ => (0.0, 0.0),
        }
    }
}

/// What a track plays.
pub enum Source {
    Sine(Sine),
    Clip(Clip),
}

/// A single audio track
pub struct Track {
    source: Source,
    gain: f32,
    pan: f32,
}

impl Track {
    pub fn new(source: Source) -> Self {
        Self {
            source,
            gain: 0.2,
            pan: 0.0,
        }
    }

    /// Sets the pan when building a track.
    pub fn with_pan(mut self, pan: f32) -> Self {
        self.pan = pan;
        self
    }

    /// Sets the gain when building a track.
    pub fn with_gain(mut self, gain: f32) -> Self {
        self.gain = gain;
        self
    }

    /// Returns the next (left, right) sample pair, with gain and panning applied.
    fn next_frame(&mut self, position: u64) -> (f32, f32) {
        let (left, right) = match &mut self.source {
            Source::Sine(sine) => {
                let sample = sine.next_sample();
                (sample, sample)
            }
            Source::Clip(clip) => clip.frame_at(position),
        };
        let angle = (self.pan + 1.0) * FRAC_PI_4;
        (
            left * self.gain * angle.cos(),
            right * self.gain * angle.sin(),
        )
    }
}

/// Contains every command that the engine handles.
pub enum Command {
    SetFrequency(f32),
    Play,
    Stop,
    SetTempo(f64),
    SetTracks(Vec<Track>),
    SetGain { track: usize, gain: f32 },
    SetPan { track: usize, pan: f32 },
}

/// Struct for handling communication to and from the engine
pub struct EngineHandle {
    commands: rtrb::Producer<Command>,
    garbage: rtrb::Consumer<Vec<Track>>,
    position: Arc<AtomicU64>,
}

impl EngineHandle {
    /// Sends a command to the engine through the queue. Fails if the queue is full.
    pub fn send(&mut self, command: Command) -> Result<(), &'static str> {
        self.commands
            .push(command)
            .map_err(|_| "command queue is full")
    }

    /// Frees the old track lists the engine sent back. Must run on the main thread.
    pub fn collect_garbage(&mut self) {
        while let Ok(old) = self.garbage.pop() {
            drop(old);
        }
    }

    /// The lates playhead position the engine reported, in frames.
    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Relaxed)
    }
}

/// The main engine struct
///
/// `click` is for now the metronome, `commands` is the consumer
/// end of the rtrb queue, `transport` stores the transport of
/// the DAW. The `tracks` vector holds all the tracks available,
/// and the `garbage` is an rtrb queue that holds the track vectors,
/// that need to be freed by the main thread
pub struct Engine {
    click: Sine,
    commands: rtrb::Consumer<Command>,
    transport: Transport,
    tracks: Vec<Track>,
    garbage: rtrb::Producer<Vec<Track>>,
    position: Arc<AtomicU64>,
}

impl Engine {
    pub fn new(sample_rate: f32) -> (Self, EngineHandle) {
        let (command_tx, command_rx) = rtrb::RingBuffer::new(64);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(64);
        let position = Arc::new(AtomicU64::new(0));

        let engine = Self {
            click: Sine::new(540.0, sample_rate),
            transport: Transport::new(sample_rate as f64),
            tracks: Vec::new(),
            commands: command_rx,
            garbage: garbage_tx,
            position: Arc::clone(&position),
        };
        let handle = EngineHandle {
            commands: command_tx,
            garbage: garbage_rx,
            position: Arc::clone(&position),
        };
        (engine, handle)
    }

    pub fn process(&mut self, buffer: &mut [f32], channels: usize) {
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::SetFrequency(frequency) => self.click.set_frequency(frequency),
                Command::Play => self.transport.playing = true,
                Command::Stop => {
                    self.transport.playing = false;
                    self.transport.position = 0;
                }
                Command::SetTempo(bpm) => self.transport.tempo = bpm,
                Command::SetTracks(tracks) => {
                    let old = std::mem::replace(&mut self.tracks, tracks);
                    if let Err(rtrb::PushError::Full(old)) = self.garbage.push(old) {
                        std::mem::forget(old);
                    }
                }
                Command::SetGain { track, gain } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.gain = gain;
                    }
                }
                Command::SetPan { track, pan } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.pan = pan;
                    }
                }
            }
        }

        for frame in buffer.chunks_mut(channels) {
            let (mut left, mut right) = (0.0, 0.0);
            if self.transport.playing {
                for track in &mut self.tracks {
                    let (l, r) = track.next_frame(self.transport.position);
                    left += l;
                    right += r;
                }
                if self.transport.is_on_beat() {
                    let click = self.click.next_sample() * 0.2;
                    left += click;
                    right += click;
                }
                self.transport.position += 1;
            }
            write_frame(frame, left, right);
        }

        self.position
            .store(self.transport.position, Ordering::Relaxed);
    }

    pub fn render(&mut self, frames: usize, channels: usize) -> Vec<f32> {
        let mut buffer = vec![0.0; frames * channels];
        for block in buffer.chunks_mut(512 * channels) {
            self.process(block, channels);
        }
        buffer
    }
}

fn write_frame(frame: &mut [f32], left: f32, right: f32) {
    match frame {
        [mono] => *mono = (left + right) * 0.5,
        [l, r, rest @ ..] => {
            *l = left;
            *r = right;
            rest.fill(0.0);
        }
        [] => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

    #[test]
    fn starts_at_zero_and_stays_in_range() {
        let mut sine = Sine::new(440.0, 48_000.0);
        assert_eq!(sine.next_sample(), 0.0);
        for _ in 0..48_000 {
            let s = sine.next_sample();
            assert!((-1.0..=1.0).contains(&s));
        }
    }

    #[test]
    fn produces_the_right_pitch() {
        let mut sine = Sine::new(440.0, 48_000.0);
        let mut previous = sine.next_sample();
        let mut cycles = 0;

        for _ in 1..48_000 {
            let current = sine.next_sample();
            if previous < 0.0 && current >= 0.0 {
                cycles += 1;
            }
            previous = current;
        }

        assert!(
            (439..=441).contains(&cycles),
            "expected about 440 cycles, got {cycles}"
        );
    }

    #[test]
    fn render_fills_both_channels_equally() {
        let (mut engine, mut handle) = Engine::new(48_000.0);

        handle.send(Command::Play).unwrap();

        let audio = engine.render(48_000, 2);

        assert_eq!(audio.len(), 96_000);
        assert!(audio.iter().any(|&s| s != 0.0), "output is silent");
        for frame in audio.chunks(2) {
            assert_eq!(frame[0], frame[1]);
        }
    }

    #[test]
    fn metronome_beeps_once_per_beat() {
        let (mut engine, mut handle) = Engine::new(48_000.0);

        handle.send(Command::Play).unwrap();

        let audio = engine.render(96_000, 1);

        let mut beeps = 0;
        let mut was_silent = true;
        for &sample in &audio {
            let silent = sample == 0.0;
            if was_silent && !silent {
                beeps += 1;
            }
            was_silent = silent;
        }
        assert_eq!(beeps, 4);
    }

    #[test]
    fn swapped_out_tracks_come_back_to_be_freed() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let new_tracks = vec![Track::new(Source::Sine(Sine::new(220.0, 48_000.0)))];
        handle.send(Command::SetTracks(new_tracks)).unwrap();

        engine.render(512, 2);

        assert_eq!(engine.tracks.len(), 1);
        assert!(
            handle.garbage.pop().is_ok(),
            "old tracks were not sent back"
        );
    }

    #[test]
    fn process_never_allocates() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let mut buffer = vec![0.0; 512 * 2];
        let tracks = |n: usize| {
            (0..n)
                .map(|_| Track::new(Source::Sine(Sine::new(220.0, 48_000.0))))
                .collect::<Vec<_>>()
        };

        handle.send(Command::Play).unwrap();
        handle.send(Command::SetTracks(tracks(2))).unwrap();
        handle
            .send(Command::SetGain {
                track: 0,
                gain: 0.5,
            })
            .unwrap();
        assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));

        handle.send(Command::SetTracks(tracks(3))).unwrap();
        assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));

        handle.collect_garbage();
    }

    #[test]
    fn clip_plays_at_its_start_position() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let samples: Arc<[f32]> = vec![1.0; 100 * 2].into(); // 100 stereo frames
        let clip = Track::new(Source::Clip(Clip::new(samples, 5_000)));
        handle.send(Command::SetTracks(vec![clip])).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(6_000, 2);
        let left = |frame: usize| audio[frame * 2];

        // The metronome beeps until frame 2,400, so check after that.
        assert_eq!(left(4_999), 0.0, "sound before the clip starts");
        assert!(left(5_000) > 0.0, "clip didn't start on time");
        assert!(left(5_099) > 0.0, "clip ended early");
        assert_eq!(left(5_100), 0.0, "sound after the clip ends");
    }

    #[test]
    fn gain_scales_the_output() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let samples: Arc<[f32]> = vec![1.0; 10_000 * 2].into();
        let clip = Track::new(Source::Clip(Clip::new(samples, 0))).with_gain(0.5);
        handle.send(Command::SetTracks(vec![clip])).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(5_000, 2);

        // Check after the metronome beep (frames 0–2,400).
        // A center pan gives each side cos(45°) ≈ 0.707, times the 0.5 gain.
        let expected = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((audio[4_000 * 2] - expected).abs() < 1e-6);
    }

    #[test]
    fn position_is_reported_to_the_handle() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle.send(Command::Play).unwrap();

        engine.render(1_000, 2);

        assert_eq!(handle.position(), 1_000);
    }
}
