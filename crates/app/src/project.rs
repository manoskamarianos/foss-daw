//! The real project: everything the app knows about the song.
//! The engine only ever gets compiled copies of it.

mod file;
mod history;
mod inserts;
mod notes;
mod playback;
mod regions;

use foss_daw_engine::{Clip, Command, MAX_SLOTS, Processor, Sine, Source, Synth, Track};
use foss_daw_plugin_host::PluginHandle;
use std::collections::HashMap;
use std::sync::Arc;

pub use inserts::{Chain, EffectSettings, InsertSettings};
pub use notes::{MidiContent, NoteId};
pub use regions::{ContentId, Region, RegionId, TICKS_PER_BEAT, Ticks};

/// What a track plays, as the app remembers it.
#[derive(Clone)]
pub enum SourceSettings {
    Sine {
        frequency: f32,
    },
    Clip {
        /// Where the audio came from, so the project can be saved.
        path: String,
        samples: Arc<[f32]>,
        start: u64,
    },
    /// The built-in synth, living in this engine slot.
    Synth {
        slot: usize,
    },
    /// A plugin, living in this engine slot.
    Plugin {
        slot: usize,
        /// The `.clap` file, and which plugin inside it.
        path: String,
        id: String,
    },
}

/// Compared for undo. Audio is compared by which buffer it is, not sample by sample: it's
/// never edited in place, so the same buffer means the same audio.
impl PartialEq for SourceSettings {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Sine { frequency: a }, Self::Sine { frequency: b }) => a == b,
            (
                Self::Clip {
                    path: a,
                    samples: sa,
                    start: ta,
                },
                Self::Clip {
                    path: b,
                    samples: sb,
                    start: tb,
                },
            ) => a == b && Arc::ptr_eq(sa, sb) && ta == tb,
            (Self::Synth { slot: a }, Self::Synth { slot: b }) => a == b,
            (
                Self::Plugin {
                    slot: a,
                    path: pa,
                    id: ia,
                },
                Self::Plugin {
                    slot: b,
                    path: pb,
                    id: ib,
                },
            ) => a == b && pa == pb && ia == ib,
            _ => false,
        }
    }
}

impl SourceSettings {
    /// The engine slot this source's processor lives in, if it has one.
    fn slot(&self) -> Option<usize> {
        match self {
            Self::Synth { slot } | Self::Plugin { slot, .. } => Some(*slot),
            Self::Sine { .. } | Self::Clip { .. } => None,
        }
    }
}

/// The app's own copy of each track.
#[derive(Clone, PartialEq)]
pub struct TrackSettings {
    pub name: String,
    pub source: SourceSettings,
    pub gain: f32,
    pub pan: f32,
    /// Silenced with its Mute button.
    pub muted: bool,
    /// Soloed: while any track is, only soloed tracks are heard.
    pub soloed: bool,
    /// Effects on the track's sound, in order, before the fader.
    pub inserts: Vec<InsertSettings>,
    /// The regions on this track's timeline, bottom to top: later ones play over earlier ones.
    pub regions: Vec<Region>,
}

pub struct Project {
    sample_rate: f32,
    tempo: f64,
    /// The master fader, linear: 1.0 is 0 dB.
    master_gain: f32,
    /// Whether the metronome clicks while playing.
    metronome: bool,
    /// The stretch to loop, in ticks, kept even while looping is off.
    loop_range: Option<(Ticks, Ticks)>,
    looping: bool,
    /// Effects on the whole mix, before the master fader.
    master_inserts: Vec<InsertSettings>,
    tracks: Vec<TrackSettings>,
    /// The next never-used engine slot.
    next_slot: usize,
    /// Slots that were used and have been freed again, ready for reuse.
    free_slots: Vec<usize>,
    /// The main-thread halves of loaded plugins, with their slots.
    /// Each must stay alive until the engine has handed its processor back.
    plugins: Vec<(usize, PluginHandle)>,
    /// What each region plays, by content ID.
    contents: HashMap<ContentId, MidiContent>,
    /// The last ID handed out to a region, a content, a note or a processor.
    next_id: u64,
    /// Which processor is in each slot, by a key that stays the same while it lives. Undo
    /// uses it to tell whether an instrument or effect is still running.
    keys: HashMap<usize, u64>,
    /// The settings of plugins that were taken out, by key, in case an undo brings them back.
    stash: HashMap<u64, Vec<u8>>,
    history: history::History,
}

impl Project {
    pub fn new(sample_rate: f32) -> Self {
        let mut project = Self {
            sample_rate,
            tempo: 120.0,
            master_gain: 1.0,
            metronome: false,
            loop_range: None,
            looping: false,
            master_inserts: Vec::new(),
            tracks: Vec::new(),
            next_slot: 0,
            free_slots: Vec::new(),
            plugins: Vec::new(),
            contents: HashMap::new(),
            next_id: 0,
            keys: HashMap::new(),
            stash: HashMap::new(),
            history: history::History::new(Default::default()),
        };
        project.reset_history();
        project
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

    pub fn metronome(&self) -> bool {
        self.metronome
    }

    pub fn set_metronome(&mut self, on: bool) -> Command {
        self.metronome = on;
        Command::SetMetronome(on)
    }

    /// The loop's stretch, in ticks, whether or not looping is on.
    pub fn loop_range(&self) -> Option<(Ticks, Ticks)> {
        self.loop_range
    }

    pub fn looping(&self) -> bool {
        self.looping
    }

    /// Sets the stretch to loop, either way round, and turns looping on. An empty
    /// stretch clears the loop.
    pub fn set_loop_range(&mut self, a: Ticks, b: Ticks) -> Command {
        let (start, end) = (a.min(b).max(0), a.max(b).max(0));
        self.loop_range = (end > start).then_some((start, end));
        self.looping = self.loop_range.is_some();
        self.loop_command()
    }

    /// Turns looping on or off. With no stretch set yet, it stays off.
    pub fn set_looping(&mut self, on: bool) -> Command {
        self.looping = on && self.loop_range.is_some();
        self.loop_command()
    }

    /// What the engine should loop: the stretch, if looping is on.
    fn loop_command(&self) -> Command {
        Command::SetLoop(self.loop_range.filter(|_| self.looping))
    }

    pub fn master_gain(&self) -> f32 {
        self.master_gain
    }

    pub fn set_master_gain(&mut self, gain: f32) -> Command {
        self.master_gain = gain;
        Command::SetMasterGain(gain)
    }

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
            regions: Vec::new(),
            muted: false,
            soloed: false,
            inserts: Vec::new(),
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
            source: SourceSettings::Clip {
                path: path.to_string(),
                samples,
                start,
            },
            gain: 1.0,
            pan: 0.0,
            regions: Vec::new(),
            muted: false,
            soloed: false,
            inserts: Vec::new(),
        });
        Ok(Command::SetTracks(self.build_tracks()))
    }

    /// Adds a track playing the built-in synth.
    pub fn add_synth(&mut self) -> Result<Vec<Command>, String> {
        let slot = self.take_slot()?;
        let synth = Box::new(Synth::new(self.sample_rate));
        Ok(self.add_slot_track(
            "Synth".to_string(),
            SourceSettings::Synth { slot },
            synth,
            0.5,
        ))
    }

    /// Loads the first plugin in a `.clap` file and adds a track playing it.
    pub fn add_plugin(&mut self, path: &str) -> Result<Vec<Command>, String> {
        let plugins = foss_daw_plugin_host::list_plugins(path).map_err(|e| e.to_string())?;
        let info = plugins.first().ok_or("no plugins in this file")?;
        if info.kind == foss_daw_plugin_host::PluginKind::Effect {
            return Err(format!(
                "{} is an effect: add it to a track's inserts instead",
                info.name
            ));
        }
        let slot = self.take_slot()?;
        let (handle, plugin) =
            foss_daw_plugin_host::load_plugin(path, &info.id, self.sample_rate as f64)
                .map_err(|e| e.to_string())?;
        self.plugins.push((slot, handle));
        let source = SourceSettings::Plugin {
            slot,
            path: path.to_string(),
            id: info.id.clone(),
        };
        Ok(self.add_slot_track(info.name.clone(), source, plugin, 1.0))
    }

    /// The first track that plays a processor, which receives the keyboard's notes.
    pub fn instrument_track(&self) -> Option<usize> {
        self.tracks.iter().position(|t| t.source.slot().is_some())
    }

    /// Removes a track. A processor it played is taken out of its slot too.
    ///
    /// A plugin isn't shut down here: the engine is still running it. It's finished off in
    /// [`Project::slot_freed`], once the engine has handed it back.
    pub fn remove_track(&mut self, index: usize) -> Vec<Command> {
        if index >= self.tracks.len() {
            return Vec::new();
        }
        let clear_slots = self.take_out(index);
        let mut commands = vec![Command::SetTracks(self.build_tracks())];
        commands.extend(clear_slots);
        commands
    }

    /// Removes every track and the master's effects, the same way
    /// [`Project::remove_track`] does.
    fn remove_all_tracks(&mut self) -> Vec<Command> {
        let mut clear_slots = Vec::new();
        while !self.tracks.is_empty() {
            clear_slots.extend(self.take_out(self.tracks.len() - 1));
        }
        clear_slots.extend(self.take_out_inserts(Chain::Master));
        // Stop using the slots first, then empty them.
        let mut commands = vec![
            Command::SetTracks(Vec::new()),
            Command::SetMasterInserts(Vec::new()),
        ];
        commands.extend(clear_slots);
        commands
    }

    /// Takes one track out of the list, and returns the commands that empty its slots: its
    /// instrument's, if any, and its effects'.
    fn take_out(&mut self, index: usize) -> Vec<Command> {
        let mut clear_slots = self.take_out_inserts(Chain::Track(index));
        // Close the editor right away; the plugin itself shuts down a moment later.
        if let Some(plugin) = self.plugin_mut(index) {
            plugin.close_editor();
        }
        let removed = self.tracks.remove(index);
        self.forget_regions(&removed.regions);
        if let Some(slot) = removed.source.slot() {
            clear_slots.push(self.retire_slot(slot));
        }
        clear_slots
    }

    /// Called once the engine has handed back the processor from `slot`, and it has been
    /// dropped. Shuts down the plugin's main-thread half, if it was a plugin, and lets the
    /// slot be used again.
    pub fn slot_freed(&mut self, slot: usize) {
        // Dropping the handle deactivates and destroys the plugin. That must come after its
        // processor is gone, which is why this waits for the engine.
        self.plugins.retain(|(s, _)| *s != slot);
        self.free_slots.push(slot);
    }

    /// Answers requests from every loaded plugin. Call it regularly on the main thread.
    pub fn poll_plugins(&mut self) {
        for (_, handle) in &mut self.plugins {
            handle.poll();
        }
    }

    /// Whether any plugins are loaded.
    pub fn has_plugins(&self) -> bool {
        !self.plugins.is_empty()
    }

    /// A track's plugin settings, as saved in project files.
    pub fn plugin_state(&mut self, track: usize) -> Result<Option<Vec<u8>>, String> {
        self.plugin_mut(track)
            .ok_or("this track has no plugin")?
            .save_state()
    }

    /// Whether a track plays a plugin that has an editor.
    pub fn has_editor(&self, track: usize) -> bool {
        self.plugin(track).is_some_and(PluginHandle::has_editor)
    }

    pub fn is_editor_open(&self, track: usize) -> bool {
        self.plugin(track).is_some_and(PluginHandle::is_editor_open)
    }

    /// Whether any plugin editor is open. Editors need frequent polling to stay smooth.
    pub fn any_editor_open(&self) -> bool {
        self.plugins.iter().any(|(_, p)| p.is_editor_open())
    }

    /// Opens a track's plugin editor, or closes it if it's open.
    pub fn toggle_editor(&mut self, track: usize) -> Result<(), String> {
        let title = format!("{} — foss-daw", self.tracks[track].name);
        let plugin = self.plugin_mut(track).ok_or("this track has no plugin")?;
        if plugin.is_editor_open() {
            plugin.close_editor();
            Ok(())
        } else {
            plugin.open_editor(&title)
        }
    }

    /// The plugin a track plays, if any.
    fn plugin(&self, track: usize) -> Option<&PluginHandle> {
        let slot = self.tracks.get(track)?.source.slot()?;
        self.plugins
            .iter()
            .find(|(s, _)| *s == slot)
            .map(|(_, p)| p)
    }

    fn plugin_mut(&mut self, track: usize) -> Option<&mut PluginHandle> {
        let slot = self.tracks.get(track)?.source.slot()?;
        self.plugins
            .iter_mut()
            .find(|(s, _)| *s == slot)
            .map(|(_, p)| p)
    }

    pub fn set_gain(&mut self, track: usize, gain: f32) -> Command {
        self.tracks[track].gain = gain;
        Command::SetGain { track, gain }
    }

    /// Mutes or unmutes a track.
    pub fn set_mute(&mut self, track: usize, muted: bool) -> Command {
        self.tracks[track].muted = muted;
        Command::SetMute {
            track,
            muted: self.is_silenced(track),
        }
    }

    /// Solos or unsolos a track. Solos add up: several tracks can be soloed at once.
    /// `exclusive` (Ctrl+click) unsolos every other track first.
    ///
    /// One soloed track changes what every other track does, so the whole track list is
    /// sent again, as a single command, rather than one command per track.
    pub fn set_solo(&mut self, track: usize, soloed: bool, exclusive: bool) -> Command {
        if exclusive {
            for t in &mut self.tracks {
                t.soloed = false;
            }
        }
        self.tracks[track].soloed = soloed;
        Command::SetTracks(self.build_tracks())
    }

    /// Whether a track can't be heard: it's muted, or other tracks are soloed and it isn't.
    pub fn is_silenced(&self, track: usize) -> bool {
        let Some(t) = self.tracks.get(track) else {
            return true;
        };
        let any_solo = self.tracks.iter().any(|t| t.soloed);
        t.muted || (any_solo && !t.soloed)
    }

    pub fn set_pan(&mut self, track: usize, pan: f32) -> Command {
        self.tracks[track].pan = pan;
        Command::SetPan { track, pan }
    }

    /// How many slots `take_slot` can still hand out.
    fn slots_available(&self) -> usize {
        self.free_slots.len() + (MAX_SLOTS - self.next_slot)
    }

    /// Reserves a free engine slot, reusing freed ones first.
    /// Every processor put into it gets a new key (see `keys`).
    fn take_slot(&mut self) -> Result<usize, String> {
        let slot = if let Some(slot) = self.free_slots.pop() {
            slot
        } else if self.next_slot < MAX_SLOTS {
            self.next_slot += 1;
            self.next_slot - 1
        } else {
            return Err(format!("no free slots: the limit is {MAX_SLOTS}"));
        };
        let key = self.new_id();
        self.keys.insert(slot, key);
        Ok(slot)
    }

    /// Adds a track that plays `processor`, and returns the two commands that make it happen:
    /// first put the processor into its slot, then send the new track list.
    fn add_slot_track(
        &mut self,
        name: String,
        source: SourceSettings,
        processor: Box<dyn Processor>,
        gain: f32,
    ) -> Vec<Command> {
        let slot = source.slot().expect("a slot track always has a slot");
        self.tracks.push(TrackSettings {
            name,
            source,
            gain,
            pan: 0.0,
            regions: Vec::new(),
            muted: false,
            soloed: false,
            inserts: Vec::new(),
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
            .enumerate()
            .map(|(index, s)| {
                let source = match &s.source {
                    SourceSettings::Sine { frequency } => {
                        Source::Sine(Sine::new(*frequency, self.sample_rate))
                    }
                    SourceSettings::Clip { samples, start, .. } => {
                        Source::Clip(Clip::new(Arc::clone(samples), *start))
                    }
                    SourceSettings::Synth { slot } | SourceSettings::Plugin { slot, .. } => {
                        Source::Slot(*slot)
                    }
                };
                Track::new(source)
                    .with_gain(s.gain)
                    .with_pan(s.pan)
                    .with_mute(self.is_silenced(index))
                    .with_inserts(s.inserts.iter().map(InsertSettings::engine).collect())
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

    /// A project with three sine tracks, and which of them can't be heard.
    fn three_tracks() -> Project {
        let mut project = Project::new(48_000.0);
        for frequency in [220.0, 330.0, 440.0] {
            project.add_sine(frequency);
        }
        project
    }

    fn silenced(project: &Project) -> Vec<bool> {
        (0..project.tracks().len())
            .map(|t| project.is_silenced(t))
            .collect()
    }

    #[test]
    fn mute_silences_only_its_track() {
        let mut project = three_tracks();
        let command = project.set_mute(1, true);

        assert_eq!(silenced(&project), [false, true, false]);
        assert!(matches!(
            command,
            Command::SetMute {
                track: 1,
                muted: true
            }
        ));
    }

    #[test]
    fn solos_add_up() {
        let mut project = three_tracks();
        project.set_solo(0, true, false);
        assert_eq!(silenced(&project), [false, true, true]);

        project.set_solo(2, true, false);
        assert_eq!(silenced(&project), [false, true, false]);

        project.set_solo(0, false, false);
        project.set_solo(2, false, false);
        assert_eq!(silenced(&project), [false, false, false], "no solos left");
    }

    #[test]
    fn an_exclusive_solo_unsolos_the_others() {
        let mut project = three_tracks();
        project.set_solo(0, true, false);
        project.set_solo(1, true, true);

        assert_eq!(silenced(&project), [true, false, true]);
        assert!(!project.tracks()[0].soloed);
    }

    #[test]
    fn a_muted_track_stays_silent_when_soloed() {
        let mut project = three_tracks();
        project.set_mute(0, true);
        project.set_solo(0, true, false);

        assert_eq!(silenced(&project), [true, true, true]);
    }

    #[test]
    fn unmuting_while_another_track_is_soloed_stays_silent() {
        let mut project = three_tracks();
        project.set_solo(0, true, false);
        project.set_mute(1, true);
        let command = project.set_mute(1, false);

        assert!(matches!(
            command,
            Command::SetMute {
                track: 1,
                muted: true
            }
        ));
    }

    #[test]
    fn a_loop_can_be_drawn_either_way_and_turns_itself_on() {
        let mut project = Project::new(48_000.0);
        assert!(
            !project.set_looping(true).is_set_loop_some(),
            "no range yet"
        );

        let command = project.set_loop_range(8 * TICKS_PER_BEAT, 4 * TICKS_PER_BEAT);
        assert_eq!(
            project.loop_range(),
            Some((4 * TICKS_PER_BEAT, 8 * TICKS_PER_BEAT))
        );
        assert!(project.looping());
        assert!(command.is_set_loop_some());

        assert!(!project.set_looping(false).is_set_loop_some());
        assert!(project.loop_range().is_some(), "the range is kept");

        project.set_loop_range(TICKS_PER_BEAT, TICKS_PER_BEAT);
        assert_eq!(project.loop_range(), None, "an empty range clears it");
        assert!(!project.looping());
    }

    trait IsSetLoop {
        fn is_set_loop_some(&self) -> bool;
    }

    impl IsSetLoop for Command {
        fn is_set_loop_some(&self) -> bool {
            matches!(self, Command::SetLoop(Some(_)))
        }
    }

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
