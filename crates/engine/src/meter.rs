//! Level meters: the engine measures how loud each track and the master are, and the UI
//! reads it.
//!
//! The readings sit in a fixed table of atomics shared by both threads, like the playhead
//! position, so the engine never waits for the UI and never allocates to report them.

use std::sync::atomic::{AtomicU32, Ordering};

/// How many tracks have meters. Tracks past this still play, just without a meter.
pub const MAX_METERED_TRACKS: usize = 128;

/// How far back the RMS average looks, in seconds. 300 ms is the usual choice.
const RMS_WINDOW: f32 = 0.3;

/// One meter's readings, left and right, as linear amplitudes: 1.0 is 0 dBFS. Stored as
/// `f32` bits.
#[derive(Default)]
pub struct Level {
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
}

impl Level {
    /// The highest peak since the last call, which resets it. Read this way, no peak is
    /// missed between two frames of the UI, however short it was.
    pub fn take_peaks(&self) -> [f32; 2] {
        self.peak
            .each_ref()
            .map(|side| f32::from_bits(side.swap(0, Ordering::Relaxed)))
    }

    /// The loudness of each side, averaged over the last 300 ms or so: closer to how loud
    /// it sounds.
    pub fn rms_sides(&self) -> [f32; 2] {
        self.rms
            .each_ref()
            .map(|side| f32::from_bits(side.load(Ordering::Relaxed)))
    }

    /// The higher of the two peaks, read the same way as [`Level::take_peaks`].
    pub fn take_peak(&self) -> f32 {
        let [left, right] = self.take_peaks();
        left.max(right)
    }

    /// The louder side's loudness, so a hard-panned track reads as loud as a centred one.
    pub fn rms(&self) -> f32 {
        let [left, right] = self.rms_sides();
        left.max(right)
    }

    fn clear(&self) {
        for side in self.peak.iter().chain(&self.rms) {
            side.store(0, Ordering::Relaxed);
        }
    }
}

/// Every meter the engine reports to: one per track, and the master.
pub struct Levels {
    tracks: [Level; MAX_METERED_TRACKS],
    master: Level,
}

impl Levels {
    pub(crate) fn new() -> Self {
        Self {
            tracks: std::array::from_fn(|_| Level::default()),
            master: Level::default(),
        }
    }

    /// A track's meter, by its place in the track list. `None` past [`MAX_METERED_TRACKS`].
    pub fn track(&self, index: usize) -> Option<&Level> {
        self.tracks.get(index)
    }

    /// The master bus: everything that goes to the speakers.
    pub fn master(&self) -> &Level {
        &self.master
    }
}

/// Measures one meter's audio on the audio thread, and reports it to its [`Level`].
#[derive(Clone, Copy, Default)]
pub(crate) struct Meter {
    /// The running averages of the squared samples, left and right, behind the RMS readings.
    mean_square: [f32; 2],
}

impl Meter {
    /// Measures one block of stereo audio.
    pub(crate) fn measure(&mut self, left: &[f32], right: &[f32], sample_rate: f32, level: &Level) {
        let mut sums = Sums::default();
        for (&l, &r) in left.iter().zip(right) {
            sums.add(l, r);
        }
        self.report(&sums, sample_rate, level);
    }

    /// Reports what was measured over one block.
    pub(crate) fn report(&mut self, sums: &Sums, sample_rate: f32, level: &Level) {
        if sums.frames == 0 {
            return;
        }
        let frames = sums.frames as f32;
        // Average over about RMS_WINDOW: the old value fades out as new blocks come in.
        let keep = (-frames / (RMS_WINDOW * sample_rate)).exp();
        for side in 0..2 {
            let block = sums.squares[side] / frames;
            // A broken plugin's NaN or infinity would stick in the average forever.
            if block.is_finite() {
                self.mean_square[side] = self.mean_square[side] * keep + block * (1.0 - keep);
            }
            // Positive floats compare the same way as their bits, so `fetch_max` keeps the
            // highest.
            level.peak[side].fetch_max(sums.peak[side].to_bits(), Ordering::Relaxed);
            level.rms[side].store(self.mean_square[side].sqrt().to_bits(), Ordering::Relaxed);
        }
    }

    /// Starts over at silence: for a track that's gone.
    pub(crate) fn reset(&mut self, level: &Level) {
        *self = Self::default();
        level.clear();
    }
}

/// What a meter collects over one block, frame by frame.
#[derive(Default)]
pub(crate) struct Sums {
    peak: [f32; 2],
    squares: [f32; 2],
    frames: usize,
}

impl Sums {
    pub(crate) fn add(&mut self, left: f32, right: f32) {
        // `max` skips NaN, so the peak never becomes one.
        self.peak[0] = self.peak[0].max(left.abs());
        self.peak[1] = self.peak[1].max(right.abs());
        self.squares[0] += left * left;
        self.squares[1] += right * right;
        self.frames += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    #[test]
    fn a_steady_sound_reads_its_level() {
        let (mut meter, level) = (Meter::default(), Level::default());
        let block = [0.5; 512];
        for _ in 0..200 {
            // about 2 seconds: long enough for the average to settle
            meter.measure(&block, &block, RATE, &level);
        }
        assert!((level.rms() - 0.5).abs() < 1e-3, "rms {}", level.rms());
        assert_eq!(level.take_peak(), 0.5);
    }

    #[test]
    fn rms_is_lower_than_peak_for_a_sine() {
        let (mut meter, level) = (Meter::default(), Level::default());
        let mut sine = crate::Sine::new(440.0, RATE);
        for _ in 0..200 {
            let block: Vec<f32> = (0..512).map(|_| sine.next_sample()).collect();
            meter.measure(&block, &block, RATE, &level);
        }
        // A sine's RMS is its peak divided by √2.
        let expected = std::f32::consts::FRAC_1_SQRT_2;
        assert!((level.rms() - expected).abs() < 0.01, "rms {}", level.rms());
        assert!(level.take_peak() > 0.99);
    }

    #[test]
    fn the_peak_is_kept_until_it_is_read() {
        let (mut meter, level) = (Meter::default(), Level::default());
        let mut loud = [0.0; 512];
        loud[100] = 0.9; // one short click
        meter.measure(&loud, &loud, RATE, &level);
        meter.measure(&[0.1; 512], &[0.1; 512], RATE, &level);

        assert_eq!(
            level.take_peak(),
            0.9,
            "a later, quieter block hid the peak"
        );
        assert_eq!(level.take_peak(), 0.0, "reading should reset it");
    }

    #[test]
    fn a_hard_panned_sound_reads_as_loud_as_a_centred_one() {
        let (mut meter, level) = (Meter::default(), Level::default());
        for _ in 0..200 {
            meter.measure(&[0.0; 512], &[0.5; 512], RATE, &level);
        }
        assert!((level.rms() - 0.5).abs() < 1e-3);
    }

    #[test]
    fn each_side_is_measured_on_its_own() {
        let (mut meter, level) = (Meter::default(), Level::default());
        for _ in 0..200 {
            meter.measure(&[0.25; 512], &[0.5; 512], RATE, &level);
        }
        let [left, right] = level.rms_sides();
        assert!((left - 0.25).abs() < 1e-3 && (right - 0.5).abs() < 1e-3);
        assert_eq!(level.take_peaks(), [0.25, 0.5]);
    }

    #[test]
    fn nan_doesnt_break_the_meter() {
        let (mut meter, level) = (Meter::default(), Level::default());
        meter.measure(&[f32::NAN; 512], &[f32::NAN; 512], RATE, &level);
        for _ in 0..200 {
            meter.measure(&[0.5; 512], &[0.5; 512], RATE, &level);
        }
        assert!((level.rms() - 0.5).abs() < 1e-3, "rms {}", level.rms());
    }
}
