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

pub enum Command {
    SetFrequency(f32),
}

pub fn command_queue(capacity: usize) -> (rtrb::Producer<Command>, rtrb::Consumer<Command>) {
    rtrb::RingBuffer::new(capacity)
}

pub struct Engine {
    sine: Sine,
    commands: rtrb::Consumer<Command>,
}

impl Engine {
    pub fn new(sample_rate: f32, commands: rtrb::Consumer<Command>) -> Self {
        Self {
            sine: Sine::new(440.0, sample_rate),
            commands,
        }
    }

    pub fn process(&mut self, buffer: &mut [f32], channels: usize) {
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::SetFrequency(frequency) => self.sine.set_frequency(frequency),
            }
        }

        for frame in buffer.chunks_mut(channels) {
            frame.fill(self.sine.next_sample() * 0.2);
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
        let (_commands, receiver) = command_queue(8);
        let mut engine = Engine::new(48_000.0, receiver);

        let audio = engine.render(48_000, 2);

        assert_eq!(audio.len(), 96_000);
        assert!(audio.iter().any(|&s| s != 0.0), "output is silent");
        for frame in audio.chunks(2) {
            assert_eq!(frame[0], frame[1]);
        }
    }
}
