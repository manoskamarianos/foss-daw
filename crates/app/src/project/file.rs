//! Saving and loading projects as JSON files.
//!
//! The file describes the project, it doesn't contain it: audio clips and plugins are
//! stored as paths, like Ableton and FL Studio do. (Copying them next to the project,
//! "collect all", can come later.)

use super::{Project, SourceSettings, TrackSettings, load_wav};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use foss_daw_engine::{Command, Processor, Synth};
use foss_daw_plugin_host::{ClapPlugin, PluginHandle};
use serde::{Deserialize, Serialize};

/// The file format's version. Bump it whenever the format changes, so newer versions of
/// the app can still read old files, and old versions refuse newer files instead of
/// misreading them.
const VERSION: u32 = 1;

/// A whole project file.
#[derive(Serialize, Deserialize)]
struct ProjectFile {
    version: u32,
    tempo: f64,
    tracks: Vec<TrackFile>,
}

#[derive(Serialize, Deserialize)]
struct TrackFile {
    name: String,
    gain: f32,
    pan: f32,
    source: SourceFile,
}

/// What a track plays. Saved as e.g. `{ "type": "sine", "frequency": 220.0 }`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SourceFile {
    Sine {
        frequency: f32,
    },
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

/// What loading returns: the engine commands, and warnings about anything that didn't
/// come back fully (for example a plugin that refused its saved settings).
pub struct Loaded {
    pub commands: Vec<Command>,
    pub warnings: Vec<String>,
}

/// A track read from a file, with everything loaded but no slot assigned yet.
struct LoadedTrack {
    name: String,
    gain: f32,
    pan: f32,
    source: LoadedSource,
}

// Only a short list of these exists, while a file loads, so the size difference doesn't matter.
#[expect(clippy::large_enum_variant)]
enum LoadedSource {
    Ready(SourceSettings),
    Synth(Box<Synth>),
    Plugin {
        path: String,
        id: String,
        handle: PluginHandle,
        plugin: ClapPlugin,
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
                gain: track.gain,
                pan: track.pan,
                source: match &track.source {
                    SourceSettings::Sine { frequency } => SourceFile::Sine {
                        frequency: *frequency,
                    },
                    SourceSettings::Clip { path, start, .. } => SourceFile::Clip {
                        path: path.clone(),
                        start_seconds: *start as f64 / self.sample_rate as f64,
                    },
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
            tracks,
        };

        let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("couldn't write {path}: {e}"))?;
        Ok(warnings)
    }

    /// Replaces this project with the one in a file, and returns the engine commands.
    ///
    /// All or nothing: everything is read and loaded first, and only if that all works is
    /// the current project replaced. A missing clip or plugin leaves it untouched.
    pub fn load(&mut self, path: &str) -> Result<Loaded, String> {
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("couldn't read {path}: {e}"))?;
        let file: ProjectFile = serde_json::from_str(&text)
            .map_err(|e| format!("{path} isn't a valid project: {e}"))?;
        if file.version > VERSION {
            return Err(format!(
                "{path} was saved by a newer version of foss-daw (format {}, this one reads up to {VERSION})",
                file.version
            ));
        }

        // 1. Load everything. Nothing about the current project changes yet.
        let mut warnings = Vec::new();
        let loaded = file
            .tracks
            .into_iter()
            .map(|track| self.load_track(track, &mut warnings))
            .collect::<Result<Vec<_>, _>>()?;
        let needed = loaded
            .iter()
            .filter(|t| !matches!(t.source, LoadedSource::Ready(_)))
            .count();
        let current = self
            .tracks
            .iter()
            .filter(|t| t.source.slot().is_some())
            .count();
        // The current project's slots are only freed once the engine hands them back,
        // so the new project has to fit beside it for a moment.
        if needed > self.slots_available() {
            return Err(format!(
                "the project needs {needed} instrument slots, but only {} are free ({current} in use)",
                self.slots_available()
            ));
        }

        // 2. Swap. Old tracks go out the same way "Remove" works, so old plugins shut down
        // safely. New ones get different slots: the old slots aren't free until then.
        let mut commands = self.remove_all_tracks();
        self.tempo = file.tempo;
        commands.push(Command::SetTempo(file.tempo));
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
                        processor: Box::new(plugin),
                    });
                    SourceSettings::Plugin { slot, path, id }
                }
            };
            self.tracks.push(TrackSettings {
                name: track.name,
                source,
                gain: track.gain,
                pan: track.pan,
            });
        }
        commands.push(Command::SetTracks(self.build_tracks()));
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
            SourceFile::Clip {
                path,
                start_seconds,
            } => {
                let samples = load_wav(&path, self.sample_rate as u32)
                    .map_err(|e| format!("track \"{}\": {e}", track.name))?;
                LoadedSource::Ready(SourceSettings::Clip {
                    path,
                    samples,
                    start: (start_seconds * self.sample_rate as f64).round() as u64,
                })
            }
            SourceFile::Synth => LoadedSource::Synth(Box::new(Synth::new(self.sample_rate))),
            SourceFile::Plugin { path, id, state } => {
                let (mut handle, plugin) =
                    foss_daw_plugin_host::load_plugin(&path, &id, self.sample_rate as f64)
                        .map_err(|e| {
                            format!("track \"{}\": couldn't load {path}: {e}", track.name)
                        })?;
                // Bad settings aren't worth failing the whole project for: the plugin
                // just starts with its defaults, and the user is told.
                if let Some(state) = state {
                    let restored = BASE64
                        .decode(state)
                        .map_err(|e| format!("its saved settings are damaged: {e}"))
                        .and_then(|bytes| handle.load_state(&bytes));
                    if let Err(e) = restored {
                        warnings.push(format!(
                            "track \"{}\" starts with default settings: {e}",
                            track.name
                        ));
                    }
                }
                LoadedSource::Plugin {
                    path,
                    id,
                    handle,
                    plugin,
                }
            }
        };
        Ok(LoadedTrack {
            name: track.name,
            gain: track.gain,
            pan: track.pan,
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> String {
        std::env::temp_dir()
            .join(name)
            .to_string_lossy()
            .into_owned()
    }

    /// A short mono WAV for clip tracks.
    fn write_wav(path: &str) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for sample in [0_i16, 1_000, -1_000] {
            writer.write_sample(sample).unwrap();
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
        project.add_clip(&wav, 4.0).unwrap();
        project.add_synth().unwrap();
        project.set_gain(0, 0.7);
        project.set_pan(2, -0.5);

        let path = temp_path("foss-daw-file-test.fdaw");
        project.save(&path).unwrap();
        let mut loaded = Project::new(48_000.0);
        let commands = loaded.load(&path).unwrap().commands;

        assert_eq!(loaded.tempo(), 140.0);
        let summary = |p: &Project| -> Vec<(String, f32, f32)> {
            p.tracks()
                .iter()
                .map(|t| (t.name.clone(), t.gain, t.pan))
                .collect()
        };
        assert_eq!(summary(&loaded), summary(&project));
        let clip_start = |p: &Project| match &p.tracks()[1].source {
            SourceSettings::Clip { start, .. } => *start,
            _ => panic!("track 2 should be a clip"),
        };
        assert_eq!(clip_start(&loaded), clip_start(&project));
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
    fn plugin_tracks_without_saved_settings_still_load() {
        // Files from before plugin settings were saved have no "state" field.
        let json = r#"{ "type": "plugin", "path": "x.clap", "id": "x" }"#;
        let source: SourceFile = serde_json::from_str(json).unwrap();
        assert!(matches!(source, SourceFile::Plugin { state: None, .. }));
    }
}
