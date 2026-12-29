//! The real project: everything the app knows about the song.
//! The engine only ever gets compiled copies of it.

use foss_daw_engine::{Clip, Command, MAX_SLOTS, Sine, Source, Synth, Track};
use foss_daw_plugin_host::PluginHandle;
use std::sync::Arc;

/// What a track plays, as the app remembers it.
pub enum SourceSettings {
    Sine {
        frequency: f32,
    },
    Clip {
        samples: Arc<[f32]>,
        start: u64,
    },
    /// A processor (the built-in synth or a plugin) living in this engine slot.
    Slot(usize),
}

/// The app's own copy of each track.
pub struct TrackSettings {
    pub name: String,
    pub source: SourceSettings,
    pub gain: f32,
    pub pan: f32,
}

pub struct Project {
    sample_rate: f32,
    tempo: f64,
    tracks: Vec<TrackSettings>,
    /// The next free engine slot.
    next_slot: usize,
    /// The main-thread halves of loaded plugins. They must stay alive while the engine runs them.
    plugins: Vec<PluginHandle>,
}

impl Project {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            tempo: 120.0,
            tracks: Vec::new(),
            next_slot: 0,
            plugins: Vec::new(),
        }
    }

    pub fn tempo(&self) -> f64 {
        self.tempo
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn tracks(&self) -> &[TrackSettings] {
        &self.tracks
    }

    // Each change updates the project and returns the commands for the engine.

    pub fn set_tempo(&mut self, bpm: f64) -> Command {
        self.tempo = bpm;
        Command::SetTempo(bpm)
    }

    pub fn add_sine(&mut self, frequency: f32) -> Command {
        self.tracks.push(TrackSettings {
            name: format!("Sine {frequency} Hz"),
            source: SourceSettings::Sine { frequency },
            gain: 0.2,
            pan: 0.0,
        });
        Command::SetTracks(self.build_tracks())
    }

    pub fn add_clip(&mut self, path: &str, beat: f64) -> Result<Command, String> {
        let samples = load_wav(path, self.sample_rate as u32).map_err(|e| e.to_string())?;
        let start = (beat * 60.0 / self.tempo * self.sample_rate as f64) as u64;
        let name = std::path::Path::new(path)
            .file_name()
            .map_or(path.to_string(), |n| n.to_string_lossy().into_owned());
        self.tracks.push(TrackSettings {
            name,
            source: SourceSettings::Clip { samples, start },
            gain: 1.0,
            pan: 0.0,
        });
        Ok(Command::SetTracks(self.build_tracks()))
    }

    /// Adds a track playing the built-in synth.
    pub fn add_synth(&mut self) -> Result<Vec<Command>, String> {
        let slot = self.take_slot()?;
        let synth = Box::new(Synth::new(self.sample_rate));
        Ok(self.add_slot_track("Synth".to_string(), slot, synth, 0.5))
    }

    /// Loads the first plugin in a `.clap` file and adds a track playing it.
    pub fn add_plugin(&mut self, path: &str) -> Result<Vec<Command>, String> {
        let plugins = foss_daw_plugin_host::list_plugins(path).map_err(|e| e.to_string())?;
        let info = plugins.first().ok_or("no plugins in this file")?;
        let slot = self.take_slot()?;
        let (handle, plugin) =
            foss_daw_plugin_host::load_plugin(path, &info.id, self.sample_rate as f64)
                .map_err(|e| e.to_string())?;
        self.plugins.push(handle);
        Ok(self.add_slot_track(info.name.clone(), slot, Box::new(plugin), 1.0))
    }

    /// The first track that plays a processor, which receives the keyboard's notes.
    pub fn instrument_track(&self) -> Option<usize> {
        self.tracks
            .iter()
            .position(|t| matches!(t.source, SourceSettings::Slot(_)))
    }

    pub fn set_gain(&mut self, track: usize, gain: f32) -> Command {
        self.tracks[track].gain = gain;
        Command::SetGain { track, gain }
    }

    pub fn set_pan(&mut self, track: usize, pan: f32) -> Command {
        self.tracks[track].pan = pan;
        Command::SetPan { track, pan }
    }

    /// Reserves the next free engine slot.
    fn take_slot(&mut self) -> Result<usize, String> {
        if self.next_slot >= MAX_SLOTS {
            return Err(format!("no free slots: the limit is {MAX_SLOTS}"));
        }
        let slot = self.next_slot;
        self.next_slot += 1;
        Ok(slot)
    }

    /// Adds a track that plays `processor`, and returns the two commands that make it happen:
    /// first put the processor into its slot, then send the new track list.
    fn add_slot_track(
        &mut self,
        name: String,
        slot: usize,
        processor: Box<dyn foss_daw_engine::Processor>,
        gain: f32,
    ) -> Vec<Command> {
        self.tracks.push(TrackSettings {
            name,
            source: SourceSettings::Slot(slot),
            gain,
            pan: 0.0,
        });
        vec![
            Command::SetSlot { slot, processor },
            Command::SetTracks(self.build_tracks()),
        ]
    }

    /// Compiles the track settings into tracks the engine can play.
    /// Processors aren't part of this: they stay in their slots.
    fn build_tracks(&self) -> Vec<Track> {
        self.tracks
            .iter()
            .map(|s| {
                let source = match &s.source {
                    SourceSettings::Sine { frequency } => {
                        Source::Sine(Sine::new(*frequency, self.sample_rate))
                    }
                    SourceSettings::Clip { samples, start } => {
                        Source::Clip(Clip::new(Arc::clone(samples), *start))
                    }
                    SourceSettings::Slot(slot) => Source::Slot(*slot),
                };
                Track::new(source).with_gain(s.gain).with_pan(s.pan)
            })
            .collect()
    }
}

fn load_wav(path: &str, sample_rate: u32) -> Result<Arc<[f32]>, Box<dyn std::error::Error>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();

    if spec.sample_rate != sample_rate {
        return Err(format!(
            "{path} is {} Hz, but the engine runs at {sample_rate} Hz",
            spec.sample_rate
        )
        .into());
    }

    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let max = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max))
                .collect::<Result<_, _>>()?
        }
    };

    let stereo: Vec<f32> = match spec.channels {
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples,
        n => {
            return Err(
                format!("{path} has {n} channels; only mono and stereo are supported").into(),
            );
        }
    };
    Ok(stereo.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_a_mono_wav_as_stereo() {
        let path = std::env::temp_dir().join("foss-daw-mono-test.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for sample in [0_i16, 16_384, -16_384] {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();

        let samples = load_wav(path.to_str().unwrap(), 48_000).unwrap();
        assert_eq!(&samples[..], &[0.0, 0.0, 0.5, 0.5, -0.5, -0.5]);
    }
}
