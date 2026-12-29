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
}

impl DawApp {
    fn send(&mut self, command: Command) {
        if let Err(err) = self.handle.send(command) {
            eprintln!("{err}");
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
            let command = self.project.add_synth();
            self.send(command);
        }

        for index in 0..self.project.tracks().len() {
            let track = &self.project.tracks()[index];
            let (mut gain, mut pan) = (track.gain, track.pan);

            ui.horizontal(|ui| {
                ui.label(format!("Track {}", index + 1));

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
            });
        }
    }

    fn keyboard(&mut self, ui: &mut egui::Ui) {
        let Some(track) = self.project.synth_track() else {
            return; // no synth track yet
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
            ui.label("Add a synth track, then play notes with A–K (W E T Y U for black keys).");
            self.transport_bar(ui);
            self.playhead(ui);
            ui.separator();
            self.track_list(ui);
            self.keyboard(ui);
        });
        if self.playing {
            ui.ctx().request_repaint();
        }
        self.handle.collect_garbage();
    }
}

/// Opens the window and runs until it's closed.
pub fn run(project: Project, handle: EngineHandle) -> Result<(), Box<dyn std::error::Error>> {
    let app = DawApp {
        project,
        handle,
        playing: false,
    };
    eframe::run_native(
        "foss-daw",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(app))),
    )?;
    Ok(())
}
