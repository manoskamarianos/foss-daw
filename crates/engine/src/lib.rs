use std::f32::consts::{FRAC_PI_4, TAU};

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

    pub fn next_sample(&mut self) -> f32 {
        let sample = (self.phase * TAU).sin();
        self.phase = (self.phase + self.increment).fract();
        sample
    }

    pub fn set_frequency(&mut self, frequency: f32) {
        self.increment = frequency / self.sample_rate;
    }
}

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

    pub fn position_in_beats(&self) -> f64 {
        self.position as f64 / self.sample_rate * self.tempo / 60.0
    }

    fn is_on_beat(&self) -> bool {
        let framse_per_beat = self.sample_rate * 60.0 / self.tempo;
        let offset = self.position as f64 % framse_per_beat;
        offset < self.sample_rate * 0.05
    }
}

pub struct Track {
    source: Sine,
    gain: f32,
    pan: f32,
}

impl Track {
    pub fn new(source: Sine) -> Self {
        Self {
            source,
            gain: 0.2,
            pan: 0.0,
        }
    }

    pub fn with_pan(mut self, pan: f32) -> Self {
        self.pan = pan;
        self
    }

    pub fn with_gain(mut self, gain: f32) -> Self {
        self.gain = gain;
        self
    }

    fn next_frame(&mut self) -> (f32, f32) {
        let sample = self.source.next_sample() * self.gain;
        let angle = (self.pan + 1.0) * FRAC_PI_4;
        (sample * angle.cos(), sample * angle.sin())
    }
}

pub enum Command {
    SetFrequency(f32),
    Play,
    Stop,
    SetTempo(f64),
    SetTracks(Vec<Track>),
    SetGain { track: usize, gain: f32 },
    SetPan { track: usize, pan: f32 },
}

pub struct EngineHandle {
    commands: rtrb::Producer<Command>,
    garbage: rtrb::Consumer<Vec<Track>>,
}

impl EngineHandle {
    pub fn send(&mut self, command: Command) -> Result<(), &'static str> {
        self.commands
            .push(command)
            .map_err(|_| "command queue is full")
    }

    pub fn collect_garbage(&mut self) {
        while let Ok(old) = self.garbage.pop() {
            drop(old);
        }
    }
}

pub struct Engine {
    click: Sine,
    commands: rtrb::Consumer<Command>,
    transport: Transport,
    tracks: Vec<Track>,
    garbage: rtrb::Producer<Vec<Track>>,
}

impl Engine {
    pub fn new(sample_rate: f32) -> (Self, EngineHandle) {
        let (command_tx, command_rx) = rtrb::RingBuffer::new(64);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(64);

        let engine = Self {
            click: Sine::new(440.0, sample_rate),
            transport: Transport::new(sample_rate as f64),
            tracks: Vec::new(),
            commands: command_rx,
            garbage: garbage_tx,
        };
        let handle = EngineHandle {
            commands: command_tx,
            garbage: garbage_rx,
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
                    let (l, r) = track.next_frame();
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
        let new_tracks = vec![Track::new(Sine::new(220.0, 48_000.0))];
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
                .map(|_| Track::new(Sine::new(220.0, 48_000.0)))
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
}
