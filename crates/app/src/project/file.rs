//! Saving and loading projects as JSON files.
//!
//! The file describes the project, it doesn't contain it: audio clips and plugins are
//! stored as paths, like Ableton and FL Studio do. (Copying them next to the project,
//! "collect all", can come later.)

use super::notes::{MIN_NOTE_LENGTH, MidiContent, Note, TOP_PITCH};
use super::regions::{
    AudioContent, AudioSpan, MIN_REGION_LENGTH, Region, RegionKind, TICKS_PER_BEAT, Ticks,
};
use super::{
    Chain, EffectSettings, InsertSettings, Project, Snap, SourceSettings, TRACK_COLORS,
    TrackSettings,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use foss_daw_engine::{Command, Processor, Synth, Utility};
use foss_daw_plugin_host::PluginHandle;
use serde::{Deserialize, Serialize};

/// The file format's version. Bump it whenever the format changes, so newer versions of
/// the app can still read old files, and old versions refuse newer files instead of
/// misreading them.
///
/// - 1: tracks only.
/// - 2: regions and their notes. Version 1 files still load, with no regions.
///   Mute, solo, the master gain and inserts were added later without a bump: older
///   version 2 apps can safely ignore them, and files without them load unmuted at 0 dB
///   with no effects.
/// - 3: audio tracks, with audio regions. A version 2 clip track loads as an audio track
///   holding one region.
const VERSION: u32 = 3;

/// A whole project file.
#[derive(Serialize, Deserialize)]
struct ProjectFile {
    version: u32,
    tempo: f64,
    /// The master fader, linear. Optional, so files without it load at 0 dB.
    #[serde(default = "unity")]
    master_gain: f32,
    /// The master's balance. Optional, so files without it load centred.
    #[serde(default, skip_serializing_if = "is_zero")]
    master_pan: f32,
    /// The master's stereo width. Optional, so files without it load as they sound.
    #[serde(default = "unity", skip_serializing_if = "is_unity")]
    master_width: f32,
    /// Optional, so files without it load with the master on.
    #[serde(default, skip_serializing_if = "is_false")]
    master_muted: bool,
    /// Optional, so files without it load with the metronome off.
    #[serde(default, skip_serializing_if = "is_false")]
    metronome: bool,
    /// What clips snap to. Optional, so older files get the adaptive grid.
    #[serde(default)]
    snap: Snap,
    /// The loop's stretch, in ticks, and whether looping is on. Optional.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "loop")]
    loop_range: Option<LoopFile>,
    /// The unit region and note times are saved in. Files without it are in 960ths.
    #[serde(default = "default_ticks_per_beat")]
    ticks_per_beat: Ticks,
    tracks: Vec<TrackFile>,
    /// The master's effects. Optional, so files without them still load.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    master_inserts: Vec<InsertFile>,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_unity(value: &f32) -> bool {
    *value == 1.0
}

fn unity() -> f32 {
    1.0
}

fn default_ticks_per_beat() -> Ticks {
    TICKS_PER_BEAT
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Serialize, Deserialize)]
struct TrackFile {
    name: String,
    gain: f32,
    pan: f32,
    /// Optional, so files without it load as they sound.
    #[serde(default = "unity", skip_serializing_if = "is_unity")]
    width: f32,
    /// Optional, so files without them load unmuted and unsoloed.
    #[serde(default, skip_serializing_if = "is_false")]
    muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    soloed: bool,
    source: SourceFile,
    /// The track's effects, in order. Optional, so files without them still load.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inserts: Vec<InsertFile>,
    /// Which track colour it has. Optional: older files get them in turn.
    #[serde(default)]
    color: Option<u8>,
    /// Only instrument tracks have any. Optional, so version 1 files still load.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    regions: Vec<RegionFile>,
}

/// A region and the notes it holds. Times are in ticks; IDs aren't saved, new ones are
/// handed out on load.
#[derive(Serialize, Deserialize)]
struct RegionFile {
    start: Ticks,
    length: Ticks,
    /// How far into its notes the region begins (see `Region::offset`).
    #[serde(default)]
    offset: Ticks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<NoteFile>,
    /// An audio region's file, and the part of it that plays. Its `length` and `offset` in
    /// ticks are saved too, but only these count: audio keeps its own speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    audio: Option<AudioRegionFile>,
}

#[derive(Serialize, Deserialize)]
struct AudioRegionFile {
    path: String,
    /// In seconds rather than frames, so they mean the same at any sample rate.
    offset_seconds: f64,
    length_seconds: f64,
}

#[derive(Serialize, Deserialize)]
struct NoteFile {
    /// From the beginning of the region's content, like in the app.
    start: Ticks,
    length: Ticks,
    pitch: u8,
    velocity: f32,
}

/// What a track plays. Saved as e.g. `{ "type": "sine", "frequency": 220.0 }`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SourceFile {
    Sine {
        frequency: f32,
    },
    /// Audio clips, in the track's regions.
    Audio,
    /// Version 2 and older: one audio file, on its own. Loads as an audio track.
    Clip {
        path: String,
        /// In seconds rather than frames, so it means the same at any sample rate.
        start_seconds: f64,
    },
    Synth,
    Plugin {
        path: String,
        id: String,
        /// The plugin's settings, as base64 text. Optional, so files without it still load.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
}

#[derive(Serialize, Deserialize)]
struct LoopFile {
    start: Ticks,
    end: Ticks,
    #[serde(default, skip_serializing_if = "is_false")]
    on: bool,
}

/// An effect in a chain. Saved as e.g. `{ "name": "Utility", "type": "utility", "gain": 1.0 }`.
#[derive(Serialize, Deserialize)]
struct InsertFile {
    name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    bypassed: bool,
    #[serde(flatten)]
    effect: EffectFile,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum EffectFile {
    Utility {
        gain: f32,
    },
    Plugin {
        path: String,
        id: String,
        /// The plugin's settings, as base64 text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
}

/// An effect read from a file, loaded but with no slot assigned yet.
struct LoadedInsert {
    name: String,
    bypassed: bool,
    effect: LoadedEffect,
}

enum LoadedEffect {
    Utility(f32),
    Plugin {
        path: String,
        id: String,
        handle: PluginHandle,
        plugin: Box<dyn Processor>,
    },
}

/// What loading returns: the engine commands, and warnings about anything that didn't
/// come back fully (for example a plugin that refused its saved settings).
pub struct Loaded {
    pub commands: Vec<Command>,
    pub warnings: Vec<String>,
}

/// A track read from a file, with everything loaded but no slot assigned yet.
struct LoadedTrack {
    name: String,
    color: Option<u8>,
    gain: f32,
    pan: f32,
    width: f32,
    muted: bool,
    soloed: bool,
    source: LoadedSource,
    regions: Vec<RegionFile>,
    inserts: Vec<LoadedInsert>,
}

enum LoadedSource {
    Ready(SourceSettings),
    Synth(Box<Synth>),
    Plugin {
        path: String,
        id: String,
        handle: PluginHandle,
        plugin: Box<dyn Processor>,
    },
}

impl Project {
    /// Saves the project to a JSON file. Returns warnings about anything left out.
    pub fn save(&mut self, path: &str) -> Result<Vec<String>, String> {
        // Ask every plugin for its current settings first.
        let mut warnings = Vec::new();
        let mut states = Vec::new();
        for (slot, handle) in &mut self.plugins {
            match handle.save_state() {
                Ok(state) => states.push((*slot, state.map(|bytes| BASE64.encode(bytes)))),
                Err(e) => warnings.push(e),
            }
        }
        let state_of = |slot: usize| {
            states
                .iter()
                .find(|(s, _)| *s == slot)
                .and_then(|(_, state)| state.clone())
        };

        let tracks = self
            .tracks
            .iter()
            .map(|track| TrackFile {
                name: track.name.clone(),
                color: Some(track.color),
                gain: track.gain,
                pan: track.pan,
                width: track.width,
                muted: track.muted,
                soloed: track.soloed,
                inserts: track
                    .inserts
                    .iter()
                    .map(|insert| insert_file(insert, &state_of))
                    .collect(),
                regions: track
                    .regions
                    .iter()
                    .map(|region| self.region_file(region))
                    .collect(),
                source: match &track.source {
                    SourceSettings::Sine { frequency } => SourceFile::Sine {
                        frequency: *frequency,
                    },
                    SourceSettings::Audio => SourceFile::Audio,
                    SourceSettings::Synth { .. } => SourceFile::Synth,
                    SourceSettings::Plugin { slot, path, id } => SourceFile::Plugin {
                        path: path.clone(),
                        id: id.clone(),
                        state: state_of(*slot),
                    },
                },
            })
            .collect();
        let file = ProjectFile {
            version: VERSION,
            tempo: self.tempo,
            master_gain: self.master_gain,
            master_pan: self.master_pan,
            master_width: self.master_width,
            master_muted: self.master_muted,
            metronome: self.metronome,
            snap: self.snap,
            loop_range: self.loop_range.map(|(start, end)| LoopFile {
                start,
                end,
                on: self.looping,
            }),
            ticks_per_beat: TICKS_PER_BEAT,
            tracks,
            master_inserts: self
                .master_inserts
                .iter()
                .map(|insert| insert_file(insert, &state_of))
                .collect(),
        };

        let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("couldn't write {path}: {e}"))?;
        self.mark_saved();
        Ok(warnings)
    }

    /// Empties the project, as a new one starts, and returns the engine commands.
    pub fn clear(&mut self) -> Vec<Command> {
        let mut commands = self.remove_all_tracks();
        self.tempo = 120.0;
        commands.push(Command::SetTempo(self.tempo));
        self.master_gain = 1.0;
        commands.push(Command::SetMasterGain(self.master_gain));
        commands.push(self.set_master_pan(0.0));
        commands.push(self.set_master_width(1.0));
        commands.push(self.set_master_mute(false));
        commands.push(self.set_metronome(false));
        self.snap = Snap::default();
        self.loop_range = None;
        commands.push(self.set_looping(false));
        commands.push(Command::SetTracks(self.build_tracks()));
        commands.push(Command::SetMasterInserts(self.master_chain()));
        self.reset_history(); // nothing to undo, nothing unsaved
        commands
    }

    /// Replaces this project with the one in a file, and returns the engine commands.
    ///
    /// All or nothing: everything is read and loaded first, and only if that all works is
    /// the current project replaced. A missing clip or plugin leaves it untouched.
    pub fn load(&mut self, path: &str) -> Result<Loaded, String> {
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("couldn't read {path}: {e}"))?;
        let mut file: ProjectFile = serde_json::from_str(&text)
            .map_err(|e| format!("{path} isn't a valid project: {e}"))?;
        if file.version > VERSION {
            return Err(format!(
                "{path} was saved by a newer version of foss-daw (format {}, this one reads up to {VERSION})",
                file.version
            ));
        }

        for track in &mut file.tracks {
            upgrade_clip_track(track, file.tempo, file.ticks_per_beat);
        }

        // 1. Load everything. Nothing about the current project changes yet.
        let mut warnings = Vec::new();
        let loaded = file
            .tracks
            .into_iter()
            .map(|track| self.load_track(track, &mut warnings))
            .collect::<Result<Vec<_>, _>>()?;
        let master_inserts = file
            .master_inserts
            .into_iter()
            .map(|insert| self.load_insert(insert, "the master", &mut warnings))
            .collect::<Result<Vec<_>, _>>()?;
        let needed = loaded
            .iter()
            .map(|t| usize::from(!matches!(t.source, LoadedSource::Ready(_))) + t.inserts.len())
            .sum::<usize>()
            + master_inserts.len();
        let current = self
            .tracks
            .iter()
            .filter(|t| t.source.slot().is_some())
            .count();
        // The current project's slots are only freed once the engine hands them back,
        // so the new project has to fit beside it for a moment.
        if needed > self.slots_available() {
            return Err(format!(
                "the project needs {needed} instrument and effect slots, but only {} are free ({current} in use)",
                self.slots_available()
            ));
        }

        // 2. Swap. Old tracks go out the same way "Remove" works, so old plugins shut down
        // safely. New ones get different slots: the old slots aren't free until then.
        let mut commands = self.remove_all_tracks();
        self.tempo = file.tempo;
        commands.push(Command::SetTempo(file.tempo));
        self.master_gain = file.master_gain;
        commands.push(Command::SetMasterGain(file.master_gain));
        commands.push(self.set_master_pan(file.master_pan));
        commands.push(self.set_master_width(file.master_width));
        commands.push(self.set_master_mute(file.master_muted));
        commands.push(self.set_metronome(file.metronome));
        self.snap = file.snap;
        let ticks_per_beat = file.ticks_per_beat.max(1);
        let convert = |t: Ticks| t * TICKS_PER_BEAT / ticks_per_beat;
        commands.push(match file.loop_range {
            Some(range) => {
                self.set_loop_range(convert(range.start), convert(range.end));
                self.set_looping(range.on)
            }
            None => {
                self.loop_range = None;
                self.set_looping(false)
            }
        });
        for track in loaded {
            let source = match track.source {
                LoadedSource::Ready(source) => source,
                LoadedSource::Synth(synth) => {
                    let slot = self.take_slot()?;
                    commands.push(Command::SetSlot {
                        slot,
                        processor: synth as Box<dyn Processor>,
                    });
                    SourceSettings::Synth { slot }
                }
                LoadedSource::Plugin {
                    path,
                    id,
                    handle,
                    plugin,
                } => {
                    let slot = self.take_slot()?;
                    self.plugins.push((slot, handle));
                    commands.push(Command::SetSlot {
                        slot,
                        processor: plugin,
                    });
                    SourceSettings::Plugin { slot, path, id }
                }
            };
            let color = track
                .color
                .map_or(self.tracks.len() % TRACK_COLORS, usize::from)
                % TRACK_COLORS;
            self.tracks.push(TrackSettings {
                name: track.name,
                color: color as u8,
                source,
                gain: track.gain,
                pan: track.pan,
                width: track.width,
                regions: Vec::new(),
                muted: track.muted,
                soloed: track.soloed,
                inserts: Vec::new(),
            });
            let index = self.tracks.len() - 1;
            self.restore_inserts(Chain::Track(index), track.inserts, &mut commands)?;
            self.load_regions(index, track.regions, file.ticks_per_beat, &mut warnings);
        }
        self.restore_inserts(Chain::Master, master_inserts, &mut commands)?;
        commands.push(Command::SetTracks(self.build_tracks()));
        commands.push(Command::SetMasterInserts(self.master_chain()));
        self.reset_history(); // a new project: nothing to undo, nothing unsaved
        Ok(Loaded { commands, warnings })
    }

    /// Loads what one saved track needs: its audio file, or its plugin and the plugin's settings.
    fn load_track(
        &self,
        track: TrackFile,
        warnings: &mut Vec<String>,
    ) -> Result<LoadedTrack, String> {
        let source = match track.source {
            SourceFile::Sine { frequency } => {
                LoadedSource::Ready(SourceSettings::Sine { frequency })
            }
            // Old clip tracks were turned into audio tracks above.
            SourceFile::Audio | SourceFile::Clip { .. } => {
                LoadedSource::Ready(SourceSettings::Audio)
            }
            SourceFile::Synth => LoadedSource::Synth(Box::new(Synth::new(self.sample_rate))),
            SourceFile::Plugin { path, id, state } => {
                let place = format!("track \"{}\"", track.name);
                let (handle, plugin) =
                    self.load_plugin_file(&path, &id, state, &place, warnings)?;
                LoadedSource::Plugin {
                    path,
                    id,
                    handle,
                    plugin,
                }
            }
        };
        let place = format!("track \"{}\"", track.name);
        let inserts = track
            .inserts
            .into_iter()
            .map(|insert| self.load_insert(insert, &place, warnings))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(LoadedTrack {
            name: track.name,
            color: track.color,
            gain: track.gain,
            pan: track.pan,
            width: track.width,
            muted: track.muted,
            soloed: track.soloed,
            source,
            regions: track.regions,
            inserts,
        })
    }

    /// Loads a plugin and gives it its saved settings. `place` names where it is, for
    /// messages, like `track "Bass"`.
    fn load_plugin_file(
        &self,
        path: &str,
        id: &str,
        state: Option<String>,
        place: &str,
        warnings: &mut Vec<String>,
    ) -> Result<(PluginHandle, Box<dyn Processor>), String> {
        let (mut handle, plugin) =
            foss_daw_plugin_host::load_plugin(path, id, self.sample_rate as f64)
                .map_err(|e| format!("{place}: couldn't load {path}: {e}"))?;
        // Bad settings aren't worth failing the whole project for: the plugin just starts
        // with its defaults, and the user is told.
        if let Some(state) = state {
            let restored = BASE64
                .decode(state)
                .map_err(|e| format!("its saved settings are damaged: {e}"))
                .and_then(|bytes| handle.load_state(&bytes));
            if let Err(e) = restored {
                warnings.push(format!("{place}: {path} starts with default settings: {e}"));
            }
        }
        Ok((handle, plugin))
    }

    /// Loads what one saved effect needs.
    fn load_insert(
        &self,
        insert: InsertFile,
        place: &str,
        warnings: &mut Vec<String>,
    ) -> Result<LoadedInsert, String> {
        let effect = match insert.effect {
            EffectFile::Utility { gain } => LoadedEffect::Utility(gain),
            EffectFile::Plugin { path, id, state } => {
                let place = format!("{place}, effect \"{}\"", insert.name);
                let (handle, plugin) =
                    self.load_plugin_file(&path, &id, state, &place, warnings)?;
                LoadedEffect::Plugin {
                    path,
                    id,
                    handle,
                    plugin,
                }
            }
        };
        Ok(LoadedInsert {
            name: insert.name,
            bypassed: insert.bypassed,
            effect,
        })
    }

    /// Gives loaded effects their slots and puts them in a chain. Only the commands that
    /// fill the slots are added: the chains are sent once, at the end of loading.
    fn restore_inserts(
        &mut self,
        chain: Chain,
        inserts: Vec<LoadedInsert>,
        commands: &mut Vec<Command>,
    ) -> Result<(), String> {
        for insert in inserts {
            let slot = self.take_slot()?;
            let (effect, processor): (EffectSettings, Box<dyn Processor>) = match insert.effect {
                LoadedEffect::Utility(gain) => (
                    EffectSettings::Utility { gain },
                    Box::new(Utility::new(gain)),
                ),
                LoadedEffect::Plugin {
                    path,
                    id,
                    handle,
                    plugin,
                } => {
                    self.plugins.push((slot, handle));
                    (EffectSettings::Plugin { path, id }, plugin)
                }
            };
            commands.push(Command::SetSlot { slot, processor });
            self.chain_mut(chain).push(InsertSettings {
                name: insert.name,
                slot,
                bypassed: insert.bypassed,
                effect,
            });
        }
        Ok(())
    }

    /// Loads the audio file a saved audio region plays, and works out the part that plays,
    /// kept inside the file.
    fn load_audio_region(
        &self,
        file: &AudioRegionFile,
    ) -> Result<(AudioContent, AudioSpan), String> {
        let content = self.load_audio(&file.path)?;
        let frames = |seconds: f64| (seconds.max(0.0) * self.sample_rate as f64).round() as u64;
        let total = content.frames();
        if total == 0 {
            return Err(format!("{} has no audio in it", file.path));
        }
        let offset = frames(file.offset_seconds).min(total - 1);
        let length = frames(file.length_seconds).clamp(1, total - offset);
        Ok((content, AudioSpan { offset, length }))
    }

    /// A region as it's saved.
    fn region_file(&self, region: &Region) -> RegionFile {
        let audio = region.audio.zip(self.audio.get(&region.content));
        let seconds = |frames: u64| frames as f64 / self.sample_rate as f64;
        let notes = self
            .contents
            .get(&region.content)
            .map_or(&[][..], |c| &c.notes[..]);
        RegionFile {
            start: region.start,
            length: region.length,
            offset: region.offset,
            notes: notes
                .iter()
                .map(|n| NoteFile {
                    start: n.start,
                    length: n.length,
                    pitch: n.pitch,
                    velocity: n.velocity,
                })
                .collect(),
            audio: audio.map(|(span, content)| AudioRegionFile {
                path: content.path.clone(),
                offset_seconds: seconds(span.offset),
                length_seconds: seconds(span.length),
            }),
        }
    }

    /// Puts saved regions on a track that was just loaded. Times are converted from the
    /// file's ticks, and anything out of range is brought back in, so a hand-edited file
    /// can't break the project.
    fn load_regions(
        &mut self,
        track: usize,
        regions: Vec<RegionFile>,
        ticks_per_beat: Ticks,
        warnings: &mut Vec<String>,
    ) {
        if regions.is_empty() {
            return;
        }
        let name = self.tracks[track].name.clone();
        let kind = self.region_kind(track);
        if kind.is_none() {
            warnings.push(format!(
                "track \"{name}\" can't hold regions; they were left out"
            ));
            return;
        }
        let frames_per_tick = self.frames_per_tick();
        let ticks_per_beat = ticks_per_beat.max(1);
        let convert = |t: Ticks| t * TICKS_PER_BEAT / ticks_per_beat;
        for region in regions {
            let wanted = if region.audio.is_some() {
                RegionKind::Audio
            } else {
                RegionKind::Midi
            };
            if kind != Some(wanted) {
                warnings.push(format!(
                    "track \"{name}\" can't hold this kind of region; one was left out"
                ));
                continue;
            }
            let (content, audio) = match &region.audio {
                Some(file) => match self.load_audio_region(file) {
                    Ok((content, span)) => (self.new_audio_content(content), Some(span)),
                    Err(e) => {
                        warnings.push(format!("track \"{name}\": {e}; a region was left out"));
                        continue;
                    }
                },
                None => {
                    let notes = region
                        .notes
                        .into_iter()
                        .map(|n| Note {
                            id: self.new_note_id(),
                            start: convert(n.start).max(0),
                            length: convert(n.length).max(MIN_NOTE_LENGTH),
                            pitch: n.pitch.min(TOP_PITCH),
                            velocity: n.velocity.clamp(0.0, 1.0),
                        })
                        .collect();
                    (self.new_content(MidiContent { notes }), None)
                }
            };
            let mut region = Region {
                id: self.new_region_id(),
                start: convert(region.start).max(0),
                length: convert(region.length).max(MIN_REGION_LENGTH),
                offset: convert(region.offset).max(0),
                content,
                audio,
            };
            region.sync_ticks(frames_per_tick);
            self.tracks[track].regions.push(region);
        }
    }
}

/// Turns a version 2 clip track, one audio file from a start time, into an audio track with
/// one region playing the whole file.
fn upgrade_clip_track(track: &mut TrackFile, tempo: f64, ticks_per_beat: Ticks) {
    let SourceFile::Clip {
        path,
        start_seconds,
    } = &track.source
    else {
        return;
    };
    let start = (start_seconds * tempo / 60.0 * ticks_per_beat as f64).round() as Ticks;
    track.regions = vec![RegionFile {
        start,
        length: 0,
        offset: 0,
        notes: Vec::new(),
        audio: Some(AudioRegionFile {
            path: path.clone(),
            offset_seconds: 0.0,
            length_seconds: f64::MAX, // the whole file: it's cut to the file's length
        }),
    }];
    track.source = SourceFile::Audio;
}

/// An effect as it's saved. `state_of` gives a plugin's saved settings by slot.
fn insert_file(insert: &InsertSettings, state_of: &impl Fn(usize) -> Option<String>) -> InsertFile {
    InsertFile {
        name: insert.name.clone(),
        bypassed: insert.bypassed,
        effect: match &insert.effect {
            EffectSettings::Utility { gain } => EffectFile::Utility { gain: *gain },
            EffectSettings::Plugin { path, id } => EffectFile::Plugin {
                path: path.clone(),
                id: id.clone(),
                state: state_of(insert.slot),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_starts_a_fresh_project() {
        let mut project = Project::new(48_000.0);
        project.add_audio_track();
        project.set_tempo(90.0);
        project.commit();

        project.clear();

        assert!(project.tracks().is_empty());
        assert_eq!(project.tempo(), 120.0);
        assert!(!project.can_undo(), "a new project has nothing to undo");
        assert!(!project.has_unsaved_changes());
    }

    #[test]
    fn the_snap_setting_is_saved() {
        let mut project = Project::new(48_000.0);
        project.set_snap(Snap::Eighth);
        let path = temp_path("snap.fdaw");
        project.save(&path).unwrap();
        let mut loaded = Project::new(48_000.0);
        loaded.load(&path).unwrap();
        assert_eq!(loaded.snap(), Snap::Eighth);
        loaded.clear();
        assert_eq!(
            loaded.snap(),
            Snap::Adaptive,
            "a new project starts adaptive"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn track_colours_go_round_and_are_saved() {
        let mut project = Project::new(48_000.0);
        for _ in 0..9 {
            project.add_audio_track();
        }
        let colours: Vec<u8> = project.tracks().iter().map(|t| t.color).collect();
        assert_eq!(
            colours,
            [0, 1, 2, 3, 4, 5, 6, 7, 0],
            "the ninth starts over"
        );

        let path = temp_path("colours.fdaw");
        project.save(&path).unwrap();
        let mut loaded = Project::new(48_000.0);
        loaded.load(&path).unwrap();
        let back: Vec<u8> = loaded.tracks().iter().map(|t| t.color).collect();
        assert_eq!(back, colours);
        let _ = std::fs::remove_file(path);
    }

    fn temp_path(name: &str) -> String {
        std::env::temp_dir()
            .join(name)
            .to_string_lossy()
            .into_owned()
    }

    /// A one-second mono WAV for audio tracks.
    fn write_wav(path: &str) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for n in 0..48_000 {
            writer.write_sample((n % 100) as i16 * 100).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn a_saved_project_loads_back_the_same() {
        let wav = temp_path("foss-daw-file-test.wav");
        write_wav(&wav);
        let mut project = Project::new(48_000.0);
        project.set_tempo(140.0);
        project.add_sine(330.0);
        project.add_audio_file(&wav, 4 * TICKS_PER_BEAT).unwrap();
        let clip = project.tracks()[1].regions[0].id;
        project.trim_region_start(clip, 5 * TICKS_PER_BEAT); // hides the first bit of audio
        project.add_synth().unwrap();
        project.set_gain(0, 0.7);
        project.set_pan(2, -0.5);
        project.set_width(2, 0.5);
        project.set_master_gain(0.5);
        project.set_master_pan(-0.25);
        project.set_master_width(1.5);
        project.set_master_mute(true);
        project.set_metronome(true);
        project.set_loop_range(4 * TICKS_PER_BEAT, 8 * TICKS_PER_BEAT);
        project.set_looping(false);

        let path = temp_path("foss-daw-file-test.fdaw");
        project.save(&path).unwrap();
        let mut loaded = Project::new(48_000.0);
        let commands = loaded.load(&path).unwrap().commands;

        assert_eq!(loaded.tempo(), 140.0);
        assert_eq!(loaded.master_gain(), 0.5);
        assert_eq!(loaded.master_pan(), -0.25);
        assert_eq!(loaded.master_width(), 1.5);
        assert!(loaded.master_muted());
        assert!(loaded.metronome());
        assert_eq!(
            loaded.loop_range(),
            Some((4 * TICKS_PER_BEAT, 8 * TICKS_PER_BEAT))
        );
        assert!(!loaded.looping(), "the loop was saved switched off");
        let summary = |p: &Project| -> Vec<(String, f32, f32, f32)> {
            p.tracks()
                .iter()
                .map(|t| (t.name.clone(), t.gain, t.pan, t.width))
                .collect()
        };
        assert_eq!(summary(&loaded), summary(&project));
        let audio = |p: &Project| {
            let region = &p.tracks()[1].regions[0];
            (
                region.start,
                region.audio,
                p.audio[&region.content].path.clone(),
            )
        };
        assert_eq!(loaded.tracks()[1].source, SourceSettings::Audio);
        assert_eq!(audio(&loaded), audio(&project));
        assert!(matches!(
            loaded.tracks()[2].source,
            SourceSettings::Synth { .. }
        ));
        let set_slots = commands
            .iter()
            .filter(|c| matches!(c, Command::SetSlot { .. }))
            .count();
        assert_eq!(set_slots, 1, "the synth needs exactly one SetSlot");
    }

    #[test]
    fn an_old_clip_track_loads_as_an_audio_track_with_one_region() {
        let wav = temp_path("foss-daw-old-clip.wav");
        write_wav(&wav);
        let path = temp_path("foss-daw-old-clip.fdaw");
        let json = format!(
            r#"{{ "version": 2, "tempo": 120.0, "tracks": [
                {{ "name": "Old", "gain": 1.0, "pan": 0.0,
                   "source": {{ "type": "clip", "path": "{wav}", "start_seconds": 1.0 }} }}
            ] }}"#
        );
        std::fs::write(&path, json).unwrap();

        let mut project = Project::new(48_000.0);
        project.load(&path).unwrap();

        let track = &project.tracks()[0];
        assert_eq!(track.source, SourceSettings::Audio);
        let region = &track.regions[0];
        assert_eq!(
            region.start,
            2 * TICKS_PER_BEAT,
            "a second is two beats at 120 BPM"
        );
        assert_eq!(
            region.audio,
            Some(AudioSpan {
                offset: 0,
                length: 48_000
            }),
            "the whole file"
        );
    }

    #[test]
    fn loading_over_a_project_uses_new_slots_and_clears_the_old_ones() {
        let path = temp_path("foss-daw-slots-test.fdaw");
        let mut project = Project::new(48_000.0);
        project.add_synth().unwrap(); // slot 0
        project.save(&path).unwrap();

        // Load the same file over itself: slot 0 must be cleared, and the new synth
        // must go elsewhere, because slot 0 isn't free until the engine hands it back.
        let commands = project.load(&path).unwrap().commands;
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, Command::ClearSlot { slot: 0 }))
        );
        assert!(matches!(
            project.tracks()[0].source,
            SourceSettings::Synth { slot: 1 }
        ));
    }

    #[test]
    fn files_from_a_newer_version_are_refused() {
        let path = temp_path("foss-daw-version-test.fdaw");
        std::fs::write(&path, r#"{ "version": 999, "tempo": 120.0, "tracks": [] }"#).unwrap();

        let mut project = Project::new(48_000.0);
        project.add_sine(220.0);
        let Err(error) = project.load(&path) else {
            panic!("a newer file was accepted");
        };

        assert!(error.contains("newer version"), "{error}");
        assert_eq!(project.tracks().len(), 1, "the current project was changed");
    }

    #[test]
    fn regions_and_notes_load_back_the_same() {
        let beat = TICKS_PER_BEAT;
        let mut project = Project::new(48_000.0);
        project.add_synth().unwrap();
        let region = project.add_region(0, 4 * beat, 4 * beat).unwrap();
        project.add_note(region, 4 * beat, beat, 60);
        project.add_note(region, 6 * beat, 2 * beat, 67);
        project.trim_region_start(region, 5 * beat); // gives it an offset
        project.add_region(0, 12 * beat, beat).unwrap(); // an empty one

        let path = temp_path("foss-daw-regions-test.fdaw");
        project.save(&path).unwrap();
        let mut loaded = Project::new(48_000.0);
        loaded.load(&path).unwrap();

        // IDs are new, so compare what the regions hold: start, length, offset, and each
        // note's start, length and pitch.
        type Summary = Vec<(Ticks, Ticks, Ticks, Vec<(Ticks, Ticks, u8)>)>;
        let summary = |p: &Project| -> Summary {
            p.tracks()[0]
                .regions
                .iter()
                .map(|r| {
                    let (_, notes) = p.region_notes(r.id).unwrap();
                    let notes = notes.iter().map(|n| (n.start, n.length, n.pitch)).collect();
                    (r.start, r.length, r.offset, notes)
                })
                .collect()
        };
        assert_eq!(summary(&loaded), summary(&project));
        assert_eq!(loaded.sequence(), project.sequence(), "it plays the same");
    }

    #[test]
    fn times_are_converted_from_the_files_ticks_per_beat() {
        let path = temp_path("foss-daw-ppq-test.fdaw");
        let json = r#"{ "version": 2, "tempo": 120.0, "ticks_per_beat": 480, "tracks": [
            { "name": "Synth", "gain": 0.5, "pan": 0.0, "source": { "type": "synth" },
              "regions": [ { "start": 480, "length": 1920, "offset": 0,
                "notes": [ { "start": 240, "length": 240, "pitch": 60, "velocity": 0.8 } ] } ] }
        ] }"#;
        std::fs::write(&path, json).unwrap();

        let mut project = Project::new(48_000.0);
        project.load(&path).unwrap();

        let region = &project.tracks()[0].regions[0];
        assert_eq!((region.start, region.length), (960, 3840));
        let (_, notes) = project.region_notes(region.id).unwrap();
        assert_eq!((notes[0].start, notes[0].length), (480, 480));
    }

    #[test]
    fn version_1_files_load_with_no_regions() {
        let path = temp_path("foss-daw-v1-test.fdaw");
        let json = r#"{ "version": 1, "tempo": 120.0, "tracks": [
            { "name": "Synth", "gain": 0.5, "pan": 0.0, "source": { "type": "synth" } }
        ] }"#;
        std::fs::write(&path, json).unwrap();

        let mut project = Project::new(48_000.0);
        project.load(&path).unwrap();

        assert!(project.tracks()[0].regions.is_empty());
    }

    #[test]
    fn inserts_load_back_the_same() {
        let mut project = Project::new(48_000.0);
        project.add_sine(220.0);
        project.add_utility(Chain::Track(0)).unwrap();
        project.add_utility(Chain::Track(0)).unwrap();
        project.set_insert_bypass(Chain::Track(0), 1, true);
        project.add_utility(Chain::Master).unwrap();

        let path = temp_path("foss-daw-inserts-test.fdaw");
        project.save(&path).unwrap();
        let mut loaded = Project::new(48_000.0);
        let commands = loaded.load(&path).unwrap().commands;

        let summary = |p: &Project, chain| -> Vec<(String, bool)> {
            p.inserts(chain)
                .iter()
                .map(|i| (i.name.clone(), i.bypassed))
                .collect()
        };
        let track = Chain::Track(0);
        assert_eq!(summary(&loaded, track), summary(&project, track));
        assert_eq!(
            summary(&loaded, Chain::Master),
            summary(&project, Chain::Master)
        );
        let filled = commands
            .iter()
            .filter(|c| matches!(c, Command::SetSlot { .. }))
            .count();
        assert_eq!(filled, 3, "one slot per effect");
    }

    #[test]
    fn mute_and_solo_load_back_the_same() {
        let mut project = Project::new(48_000.0);
        project.add_sine(220.0);
        project.add_sine(330.0);
        project.set_mute(0, true);
        project.set_solo(1, true, false);

        let path = temp_path("foss-daw-mute-test.fdaw");
        project.save(&path).unwrap();
        let mut loaded = Project::new(48_000.0);
        loaded.load(&path).unwrap();

        let flags = |p: &Project| -> Vec<(bool, bool)> {
            p.tracks().iter().map(|t| (t.muted, t.soloed)).collect()
        };
        assert_eq!(flags(&loaded), [(true, false), (false, true)]);
    }

    #[test]
    fn plugin_tracks_without_saved_settings_still_load() {
        // Files from before plugin settings were saved have no "state" field.
        let json = r#"{ "type": "plugin", "path": "x.clap", "id": "x" }"#;
        let source: SourceFile = serde_json::from_str(json).unwrap();
        assert!(matches!(source, SourceFile::Plugin { state: None, .. }));
    }
}
