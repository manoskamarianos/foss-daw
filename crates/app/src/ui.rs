//! The egui window. Only drawing and input: all project logic lives in `project`.

use crate::project::Project;
use eframe::egui;
use foss_daw_engine::{Command, EngineHandle};

/// Computer keys laid out like a piano, starting at middle C (note 60).
const PIANO_KEYS: [(egui::Key, u8); 13] = [
    (egui::Key::A, 60),
    (egui::Key::W, 61),
    (egui::Key::S, 62),
    (egui::Key::E, 63),
    (egui::Key::D, 64),
    (egui::Key::F, 65),
    (egui::Key::T, 66),
    (egui::Key::G, 67),
    (egui::Key::Y, 68),
    (egui::Key::H, 69),
    (egui::Key::U, 70),
    (egui::Key::J, 71),
    (egui::Key::K, 72),
];

struct DawApp {
    project: Project,
    handle: EngineHandle,
    playing: bool,
    /// The `.clap` or `.vst3` file the "Add plugin track" button loads.
    plugin_path: String,
    /// The project file Save and Load use.
    project_path: String,
    /// The last error to show the user, if any.
    error: Option<String>,
    /// Warnings from the last save or load, e.g. a plugin that lost its settings.
    warnings: Vec<String>,
}

impl DawApp {
    fn send(&mut self, command: Command) {
        if let Err(err) = self.handle.send(command) {
            eprintln!("{err}");
        }
    }

    /// Sends a project change's commands, or shows its error.
    fn apply(&mut self, result: Result<Vec<Command>, String>) {
        match result {
            Ok(commands) => {
                self.error = None;
                for command in commands {
                    self.send(command);
                }
            }
            Err(err) => self.error = Some(err),
        }
    }

    /// The project file name, with Save and Load.
    fn file_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Project:");
            ui.add(egui::TextEdit::singleline(&mut self.project_path).desired_width(300.0));
            if ui.button("Save").clicked() {
                match self.project.save(&self.project_path) {
                    Ok(warnings) => {
                        self.error = None;
                        self.warnings = warnings;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if ui.button("Load").clicked() {
                match self.project.load(&self.project_path) {
                    Ok(loaded) => {
                        self.warnings = loaded.warnings;
                        self.apply(Ok(loaded.commands));
                    }
                    Err(e) => self.apply(Err(e)),
                }
            }
        });
        for warning in &self.warnings {
            ui.colored_label(egui::Color32::YELLOW, warning);
        }
    }

    fn transport_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Play").clicked() {
                self.playing = true;
                self.send(Command::Play);
            }
            if ui.button("Stop").clicked() {
                self.playing = false;
                self.send(Command::Stop);
            }

            let mut tempo = self.project.tempo();
            let tempo_field = egui::DragValue::new(&mut tempo)
                .range(20.0..=300.0)
                .speed(0.5)
                .suffix(" BPM");
            if ui.add(tempo_field).changed() {
                let command = self.project.set_tempo(tempo);
                self.send(command);
            }
        });
    }

    fn playhead(&self, ui: &mut egui::Ui) {
        let seconds = self.handle.position() as f64 / self.project.sample_rate() as f64;
        let beats = seconds * self.project.tempo() / 60.0;

        let minutes = (seconds / 60.0) as u64;
        let bar = (beats / 4.0) as u64 + 1; // 4 beats per bar, counted from 1
        let beat = (beats % 4.0) as u64 + 1;

        ui.monospace(format!(
            "{minutes:02}:{:05.2}   Bar {bar}, beat {beat}",
            seconds % 60.0
        ));
    }

    fn track_list(&mut self, ui: &mut egui::Ui) {
        if ui.button("Add track").clicked() {
            // Give each new track a different pitch, so you can tell them apart.
            let frequency = 220.0 * (self.project.tracks().len() + 1) as f32;
            let command = self.project.add_sine(frequency);
            self.send(command);
        }
        if ui.button("Add synth track").clicked() {
            let result = self.project.add_synth();
            self.apply(result);
        }
        ui.horizontal(|ui| {
            ui.label("Plugin (.clap or .vst3):");
            ui.add(egui::TextEdit::singleline(&mut self.plugin_path).desired_width(400.0));
            if ui.button("Add plugin track").clicked() {
                let result = self.project.add_plugin(&self.plugin_path);
                self.apply(result);
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::RED, error);
        }

        // Removing changes the list, so remember the click and do it after the loop.
        let mut remove = None;
        for index in 0..self.project.tracks().len() {
            let track = &self.project.tracks()[index];
            let (mut gain, mut pan) = (track.gain, track.pan);
            let name = format!("{}. {}", index + 1, track.name);

            ui.horizontal(|ui| {
                ui.label(name);

                if ui
                    .add(egui::Slider::new(&mut gain, 0.0..=1.0).text("Gain"))
                    .changed()
                {
                    let command = self.project.set_gain(index, gain);
                    self.send(command);
                }
                if ui
                    .add(egui::Slider::new(&mut pan, -1.0..=1.0).text("Pan"))
                    .changed()
                {
                    let command = self.project.set_pan(index, pan);
                    self.send(command);
                }
                if self.project.has_editor(index) {
                    let label = if self.project.is_editor_open(index) {
                        "Close editor"
                    } else {
                        "Editor"
                    };
                    if ui.button(label).clicked() {
                        let result = self.project.toggle_editor(index);
                        self.error = result.err();
                    }
                }
                if ui.button("Remove").clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove {
            for command in self.project.remove_track(index) {
                self.send(command);
            }
        }
    }

    fn keyboard(&mut self, ui: &mut egui::Ui) {
        // Letters typed into a text field are text, not notes.
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let Some(track) = self.project.instrument_track() else {
            return; // no instrument track yet
        };

        let commands: Vec<Command> = ui.ctx().input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        ..
                    } => {
                        let (_, note) = PIANO_KEYS.iter().find(|(k, _)| k == key)?;
                        Some(if *pressed {
                            Command::NoteOn {
                                track,
                                note: *note,
                                velocity: 0.8,
                            }
                        } else {
                            Command::NoteOff { track, note: *note }
                        })
                    }
                    _ => None,
                })
                .collect()
        });

        for command in commands {
            self.send(command);
        }
    }
}

impl eframe::App for DawApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("foss-daw");
            ui.label(
                "Add a synth or plugin track, then play notes with A–K (W E T Y U for black keys).",
            );
            self.file_bar(ui);
            self.transport_bar(ui);
            self.playhead(ui);
            ui.separator();
            self.track_list(ui);
            self.keyboard(ui);
        });
        if self.playing {
            ui.ctx().request_repaint();
        } else if self.project.any_editor_open() {
            // An open editor runs on our polling: its timers and input need ~60 checks a second.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        } else if self.project.has_plugins() {
            // Plugins' requests are answered once per frame, so keep frames coming.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        // Free what the engine sent back first: a removed plugin's handle must go after it.
        self.handle
            .collect_garbage(|slot| self.project.slot_freed(slot));
        self.project.poll_plugins();
    }
}

/// Opens the window and runs until it's closed.
pub fn run(project: Project, handle: EngineHandle) -> Result<(), Box<dyn std::error::Error>> {
    let home = std::env::var("HOME").unwrap_or_default();
    let app = DawApp {
        project,
        handle,
        playing: false,
        plugin_path: format!("{home}/.nix-profile/lib/clap/Surge XT.clap"),
        project_path: "project.fdaw".to_string(),
        error: None,
        warnings: Vec::new(),
    };
    eframe::run_native(
        "foss-daw",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(app))),
    )?;
    Ok(())
}
