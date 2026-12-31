//! The mixer: a strip per track (meter, fader, pan, mute and solo), then the master.
//!
//! The mute, solo, volume and pan controls are shared with the track headers in the
//! arrange view, so both always show the same values.

use super::DawApp;
use eframe::egui::{self, Align, Layout, ScrollArea, Ui};
use foss_daw_ui_kit::Theme;
use foss_daw_ui_kit::level::{db_text, gain_to_position, position_to_gain};
use foss_daw_ui_kit::widgets::{self as w, MeterState};

/// How wide each strip is.
const STRIP_WIDTH: f32 = 76.0;

impl DawApp {
    pub(super) fn mixer(&mut self, ui: &mut Ui) {
        ScrollArea::horizontal()
            .id_salt("mixer")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for index in 0..self.project.tracks().len() {
                        let name = format!("{}. {}", index + 1, self.project.tracks()[index].name);
                        strip(ui, &name, |ui| {
                            self.mute_solo_buttons(ui, index);
                            self.pan_knob(ui, index);
                            let mut gain = self.project.tracks()[index].gain;
                            let meter = self.meters.get_mut(index);
                            if fader_and_meter(ui, &mut gain, meter) {
                                let command = self.project.set_gain(index, gain);
                                self.send(command);
                            }
                        });
                    }
                    if self.project.tracks().is_empty() {
                        w::dim_label(ui, "No tracks yet. Add one from the browser.");
                    }
                    ui.add_space(ui.spacing().item_spacing.x * 2.0);
                    strip(ui, "Master", |ui| {
                        // Where the other strips' buttons and knob are, so the faders line up.
                        let theme = Theme::get(ui.ctx());
                        ui.add_space(theme.sizes.control_height + theme.sizes.knob_diameter);
                        ui.add_space(ui.spacing().item_spacing.y);
                        let mut gain = self.project.master_gain();
                        if fader_and_meter(ui, &mut gain, Some(&mut self.master_meter)) {
                            let command = self.project.set_master_gain(gain);
                            self.send(command);
                        }
                    });
                });
            });
    }

    /// A track's Mute and Solo buttons. Solos add up; Ctrl+click solos only this track.
    pub(super) fn mute_solo_buttons(&mut self, ui: &mut Ui, index: usize) {
        let track = &self.project.tracks()[index];
        let (mut muted, mut soloed) = (track.muted, track.soloed);
        ui.horizontal(|ui| {
            if w::toggle(ui, &mut muted, "M")
                .on_hover_text("Mute")
                .changed()
            {
                let command = self.project.set_mute(index, muted);
                self.send(command);
            }
            let solo = w::toggle(ui, &mut soloed, "S")
                .on_hover_text("Solo (Ctrl+click: solo only this track)");
            if solo.changed() {
                let exclusive = ui.input(|i| i.modifiers.command);
                // Ctrl+click on a track that's already soloed keeps it soloed, alone.
                let soloed = soloed || exclusive;
                let command = self.project.set_solo(index, soloed, exclusive);
                self.send(command);
            }
        });
    }

    /// A small volume knob, on the same scale as the faders.
    pub(super) fn volume_knob(&mut self, ui: &mut Ui, index: usize) {
        let gain = self.project.tracks()[index].gain;
        let mut position = gain_to_position(gain);
        let knob = w::knob(ui, &mut position, 0.0..=1.0, gain_to_position(1.0))
            .on_hover_text(format!("Volume {}", db_text(gain)));
        if knob.changed() {
            let command = self.project.set_gain(index, position_to_gain(position));
            self.send(command);
        }
    }

    pub(super) fn pan_knob(&mut self, ui: &mut Ui, index: usize) {
        let mut pan = self.project.tracks()[index].pan;
        let knob = w::knob(ui, &mut pan, -1.0..=1.0, 0.0).on_hover_text(pan_text(pan));
        if knob.changed() {
            let command = self.project.set_pan(index, pan);
            self.send(command);
        }
    }

    /// Takes in the engine's latest levels. Runs every frame, mixer open or not, so the
    /// peak numbers keep counting.
    pub(super) fn update_meters(&mut self, now: f64) {
        let levels = self.handle.levels();
        self.meters
            .resize_with(self.project.tracks().len(), MeterState::default);
        for (index, meter) in self.meters.iter_mut().enumerate() {
            if let Some(level) = levels.track(index) {
                meter.update(level.take_peak(), level.rms(), now);
            }
        }
        let master = levels.master();
        self.master_meter
            .update(master.take_peak(), master.rms(), now);
    }

    /// Whether any meter is moving, so the mixer needs redrawing.
    pub(super) fn meters_active(&self) -> bool {
        self.master_meter.is_active() || self.meters.iter().any(MeterState::is_active)
    }
}

/// One strip: a name on top, then `contents`, centered in a fixed-width column.
fn strip(ui: &mut Ui, name: &str, contents: impl FnOnce(&mut Ui)) {
    let theme = Theme::get(ui.ctx());
    egui::Frame::new()
        .fill(theme.colors.surface)
        .corner_radius(theme.sizes.rounding)
        .inner_margin(theme.sizes.spacing)
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(STRIP_WIDTH, ui.available_height()),
                Layout::top_down(Align::Center),
                |ui| {
                    ui.set_width(STRIP_WIDTH);
                    w::name_label(ui, name, STRIP_WIDTH).on_hover_text(name);
                    contents(ui);
                },
            );
        });
}

/// The meter and fader side by side, with the fader's level and the highest peak below.
/// Returns true when the fader moved. `meter` is `None` for a track past the meter limit.
fn fader_and_meter(ui: &mut Ui, gain: &mut f32, meter: Option<&mut MeterState>) -> bool {
    let mut changed = false;
    let mut silent = MeterState::default();
    let meter = meter.unwrap_or(&mut silent);
    ui.horizontal(|ui| {
        w::meter(ui, meter);
        changed = w::fader(ui, gain).on_hover_text(db_text(*gain)).changed();
    });
    ui.horizontal(|ui| {
        w::peak_number(ui, meter);
    });
    w::value_label(ui, &db_text(*gain));
    changed
}

/// A pan position as text: "Center", "30% L" or "30% R".
fn pan_text(pan: f32) -> String {
    let percent = (pan.abs() * 100.0).round();
    if percent == 0.0 {
        "Pan: Center".to_string()
    } else if pan < 0.0 {
        format!("Pan: {percent:.0}% L")
    } else {
        format!("Pan: {percent:.0}% R")
    }
}
