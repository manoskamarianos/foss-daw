//! The browser on the left. For now it holds the "new track" controls; later it lists
//! the plugins and sounds found on the computer, to drag onto tracks.

use super::DawApp;
use crate::project::RegionKind;
use eframe::egui;
use foss_daw_ui_kit::{Theme, widgets as w};

impl DawApp {
    /// Puts the audio file at the playhead: on the track last clicked if it's an audio
    /// track, or else on a new audio track.
    pub(super) fn add_audio(&mut self) {
        let path = self.audio_path.trim().to_string();
        let start = self.play_start;
        let on_track = self
            .selected_track
            .filter(|&t| self.project.region_kind(t) == Some(RegionKind::Audio));
        let result = match on_track {
            Some(track) => self
                .project
                .add_audio_region(track, &path, start)
                .map(|id| self.selected = Some(id)),
            None => self.project.add_audio_file(&path, start).map(|command| {
                self.send(command);
                self.selected_track = Some(self.project.tracks().len() - 1);
            }),
        };
        // The engine hears about the new clip from `send_audio`.
        self.error = result.err();
    }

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
        if w::button(ui, "Audio track").clicked() {
            let command = self.project.add_audio_track();
            self.send(command);
        }
        ui.add_space(spacing * 2.0);

        w::label(ui, "Audio file (WAV, FLAC, MP3 or OGG)");
        w::text_field(ui, &mut self.audio_path, ui.available_width());
        if w::button(ui, "Add audio").clicked() {
            self.add_audio();
        }
        w::dim_label(
            ui,
            "Goes at the playhead, on the audio track you last clicked, or on a new one.",
        );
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
