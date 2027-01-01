//! The bar along the top: transport controls on the left, the project file on the right.

use super::commands::Action;
use super::layout::PanelKind;
use super::{BEATS_PER_BAR, DawApp};
use crate::project::Ticks;
use eframe::egui;
use foss_daw_engine::Command;
use foss_daw_ui_kit::widgets as w;

impl DawApp {
    pub(super) fn transport_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // The screens, by number; the browser button only where there's a browser.
            for index in 0..self.layout.screens.len() {
                let mut on = self.layout.current == index;
                let name = &self.layout.screens[index].name;
                let key = format!("{} (Alt+{})", name, index + 1);
                if w::toggle(ui, &mut on, &(index + 1).to_string())
                    .on_hover_text(key)
                    .clicked()
                {
                    self.layout.current = index;
                }
            }
            if self.layout.has(PanelKind::Browser) {
                let mut shown = self.layout.shows(PanelKind::Browser);
                if w::toggle(ui, &mut shown, "Browser").changed() {
                    self.layout.set_hidden(PanelKind::Browser, !shown);
                }
            }
            ui.add_enabled_ui(self.project.can_undo(), |ui| {
                if w::button(ui, "Undo").clicked() {
                    self.undo();
                }
            });
            ui.add_enabled_ui(self.project.can_redo(), |ui| {
                if w::button(ui, "Redo").clicked() {
                    self.redo();
                }
            });
            ui.separator();

            // Lit while playing; clicking it again stops, like the space bar.
            let mut playing = self.playing;
            if w::toggle(ui, &mut playing, "Play")
                .on_hover_text("Play / stop (Space)")
                .changed()
            {
                self.toggle_play();
            }
            if w::button(ui, "Stop")
                .on_hover_text("Back to where Play started. Again: back to bar 1")
                .clicked()
            {
                self.stop();
            }
            let mut looping = self.project.looping();
            let loop_hint = if self.project.loop_range().is_some() {
                "Loop on and off. Shift+drag on the ruler to change it"
            } else {
                "Shift+drag on the ruler to set a loop"
            };
            if w::toggle(ui, &mut looping, "Loop")
                .on_hover_text(loop_hint)
                .changed()
            {
                let command = self.project.set_looping(looping);
                self.send(command);
            }
            let mut click = self.project.metronome();
            if w::toggle(ui, &mut click, "Click")
                .on_hover_text(self.hint("Metronome", Action::Metronome, ui))
                .changed()
            {
                let command = self.project.set_metronome(click);
                self.send(command);
            }

            let mut tempo = self.project.tempo();
            if w::number_field(ui, &mut tempo, 20.0..=300.0, " BPM").changed() {
                let command = self.project.set_tempo(tempo);
                self.send(command);
            }
            self.position(ui);
            w::toggle(ui, &mut self.follow, "Follow")
                .on_hover_text("Keep the playhead in view while playing");
            let mut keys = self.piano_keys;
            let hint = self.hint(
                "Play notes from the computer keyboard",
                Action::PianoKeys,
                ui,
            );
            if w::toggle(ui, &mut keys, "Keys")
                .on_hover_text(hint)
                .changed()
            {
                self.set_piano_keys(keys);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Right to left: the last one added is the leftmost.
                if w::button(ui, "Reset layout").clicked() {
                    self.reset_layout();
                }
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
    /// Starts playing from the playhead.
    fn play(&mut self) {
        self.playing = true;
        self.send(Command::Play);
    }

    /// Stops. While playing it goes back to where Play started; when already stopped, back
    /// to bar 1.
    pub(super) fn stop(&mut self) {
        if !self.playing {
            self.play_start = 0;
        }
        self.playing = false;
        self.send(Command::Stop);
        self.send(Command::Locate(self.play_start));
    }

    /// A hover hint with the action's key, like "Metronome (Ctrl+M)".
    fn hint(&self, text: &str, action: Action, ui: &egui::Ui) -> String {
        match self.keymap.keys_for(action, ui.ctx()) {
            Some(keys) => format!("{text} ({keys})"),
            None => text.to_string(),
        }
    }

    pub(super) fn toggle_play(&mut self) {
        if self.playing {
            self.stop();
        } else {
            self.play();
        }
    }

    /// Moves the playhead, playing or not. Play starts there from now on.
    pub(super) fn locate(&mut self, tick: Ticks) {
        self.play_start = tick.max(0);
        self.send(Command::Locate(self.play_start));
    }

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

    pub(super) fn save_project(&mut self) {
        match self.project.save(&self.project_path) {
            Ok(warnings) => {
                self.error = None;
                self.warnings = warnings;
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub(super) fn load_project(&mut self) {
        match self.project.load(&self.project_path) {
            Ok(loaded) => {
                self.warnings = loaded.warnings;
                self.apply(Ok(loaded.commands));
            }
            Err(e) => self.apply(Err(e)),
        }
    }
}
