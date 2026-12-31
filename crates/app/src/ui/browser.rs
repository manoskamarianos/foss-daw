//! The browser on the left. For now it holds the "new track" controls; later it lists
//! the plugins and sounds found on the computer, to drag onto tracks.

use super::DawApp;
use eframe::egui;
use foss_daw_ui_kit::{Theme, widgets as w};

impl DawApp {
    pub(super) fn browser(&mut self, ui: &mut egui::Ui) {
        let spacing = Theme::get(ui.ctx()).sizes.spacing;
        w::heading(ui, "Browser");
        w::dim_label(ui, "Plugins and sounds will be listed here.");
        ui.add_space(spacing * 2.0);

        w::label(ui, "New track");
        if w::button(ui, "Sine tone").clicked() {
            // Give each new track a different pitch, so you can tell them apart.
            let frequency = 220.0 * (self.project.tracks().len() + 1) as f32;
            let command = self.project.add_sine(frequency);
            self.send(command);
        }
        if w::button(ui, "Built-in synth").clicked() {
            let result = self.project.add_synth();
            self.apply(result);
        }
        ui.add_space(spacing * 2.0);

        w::label(ui, "Plugin (.clap or .vst3)");
        w::text_field(ui, &mut self.plugin_path, ui.available_width());
        if w::button(ui, "Add plugin track").clicked() {
            let result = self.project.add_plugin(&self.plugin_path);
            self.apply(result);
        }
        ui.add_space(spacing * 2.0);

        w::dim_label(
            ui,
            "Play the first instrument track with A–K (W E T Y U are the black keys).",
        );
    }
}
