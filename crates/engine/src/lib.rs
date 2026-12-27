use std::f32::consts::TAU;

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

pub enum Command {
    SetFrequency(f32),
    Play,
    Stop,
    SetTempo(f64),
}

pub fn command_queue(capacity: usize) -> (rtrb::Producer<Command>, rtrb::Consumer<Command>) {
    rtrb::RingBuffer::new(capacity)
}

pub struct Engine {
    sine: Sine,
    commands: rtrb::Consumer<Command>,
    transport: Transport,
}

impl Engine {
    pub fn new(sample_rate: f32, commands: rtrb::Consumer<Command>) -> Self {
        Self {
            sine: Sine::new(440.0, sample_rate),
            transport: Transport::new(sample_rate as f64),
            commands,
        }
    }

    pub fn process(&mut self, buffer: &mut [f32], channels: usize) {
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::SetFrequency(frequency) => self.sine.set_frequency(frequency),
                Command::Play => self.transport.playing = true,
                Command::Stop => {
                    self.transport.playing = false;
                    self.transport.position = 0;
                }
                Command::SetTempo(bpm) => self.transport.tempo = bpm,
            }
        }

        for frame in buffer.chunks_mut(channels) {
            let mut sample = 0.0;
            if self.transport.playing {
                if self.transport.is_on_beat() {
                    sample = self.sine.next_sample() * 0.2;
                }
                self.transport.position += 1;
            }
            frame.fill(sample);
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let (mut commands, receiver) = command_queue(8);
        let mut engine = Engine::new(48_000.0, receiver);

        commands.push(Command::Play).unwrap();

        let audio = engine.render(48_000, 2);

        assert_eq!(audio.len(), 96_000);
        assert!(audio.iter().any(|&s| s != 0.0), "output is silent");
        for frame in audio.chunks(2) {
            assert_eq!(frame[0], frame[1]);
        }
    }

    #[test]
    fn metronome_beeps_once_per_beat() {
        let (mut commands, receiver) = command_queue(8);
        let mut engine = Engine::new(48_000.0, receiver);
        commands.push(Command::Play).unwrap();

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
}
