//! The bar along the top: transport controls on the left, the project file on the right.

use super::{BEATS_PER_BAR, DawApp};
use eframe::egui;
use foss_daw_engine::Command;
use foss_daw_ui_kit::widgets as w;

impl DawApp {
    pub(super) fn transport_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            w::toggle(ui, &mut self.show_browser, "Browser");
            let mut mixer = self.bottom == Some(super::Bottom::Mixer);
            if w::toggle(ui, &mut mixer, "Mixer").changed() {
                self.bottom = mixer.then_some(super::Bottom::Mixer);
            }
            ui.separator();

            // Lit while playing; clicking it again stops, like the space bar in most DAWs.
            if w::toggle(ui, &mut self.playing, "Play").changed() {
                let command = if self.playing {
                    Command::Play
                } else {
                    Command::Stop
                };
                self.send(command);
            }
            if w::button(ui, "Stop").clicked() {
                self.playing = false;
                self.send(Command::Stop);
            }

            let mut tempo = self.project.tempo();
            if w::number_field(ui, &mut tempo, 20.0..=300.0, " BPM").changed() {
                let command = self.project.set_tempo(tempo);
                self.send(command);
            }
            self.position(ui);
            w::toggle(ui, &mut self.follow, "Follow")
                .on_hover_text("Keep the playhead in view while playing");

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Right to left: the last one added is the leftmost.
                if w::button(ui, "Load").clicked() {
                    self.load_project();
                }
                if w::button(ui, "Save").clicked() {
                    self.save_project();
                }
                w::text_field(ui, &mut self.project_path, 220.0);
                w::dim_label(ui, "Project");
            });
        });
    }

    /// Where playback is, as a clock time and as bar and beat.
    fn position(&self, ui: &mut egui::Ui) {
        let seconds = self.handle.position() as f64 / self.project.sample_rate() as f64;
        let beats = self.position_beats();

        let minutes = (seconds / 60.0) as u64;
        let bar = (beats / BEATS_PER_BAR) as u64 + 1; // counted from 1
        let beat = (beats % BEATS_PER_BAR) as u64 + 1;

        w::value_label(
            ui,
            &format!(
                "{minutes:02}:{:05.2}   Bar {bar}, beat {beat}",
                seconds % 60.0
            ),
        );
    }

    fn save_project(&mut self) {
        match self.project.save(&self.project_path) {
            Ok(warnings) => {
                self.error = None;
                self.warnings = warnings;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn load_project(&mut self) {
        match self.project.load(&self.project_path) {
            Ok(loaded) => {
                self.warnings = loaded.warnings;
                self.apply(Ok(loaded.commands));
            }
            Err(e) => self.apply(Err(e)),
        }
    }
}
