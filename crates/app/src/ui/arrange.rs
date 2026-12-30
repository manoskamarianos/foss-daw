//! The arrange view: one row per track, with its header (name, knobs, buttons) on the
//! left and its timeline lane on the right, under a ruler of bar numbers.
//!
//! The lanes are empty for now: regions, zoom and scrolling along time come next.

use super::{BEATS_PER_BAR, DawApp};
use eframe::egui::{self, Align, Align2, FontId, Layout, Rect, Sense, Stroke, Ui, UiBuilder};
use foss_daw_ui_kit::{Theme, widgets as w};

/// How wide one beat is on screen. Fixed until zooming comes.
const PIXELS_PER_BEAT: f32 = 24.0;

impl DawApp {
    pub(super) fn arrange(&mut self, ui: &mut Ui) {
        let theme = Theme::get(ui.ctx());
        let (colors, sizes) = (&theme.colors, &theme.sizes);
        let area = ui.available_rect_before_wrap();
        let timeline_left = area.left() + sizes.track_header_width;
        let ruler_bottom = area.top() + sizes.ruler_height;
        let painter = ui.painter().clone();

        // The header column's background, then the beat and bar lines across the timeline.
        let headers = Rect::from_x_y_ranges(area.left()..=timeline_left, area.y_range());
        painter.rect_filled(headers, 0.0, colors.panel);
        let beats = ((area.right() - timeline_left) / PIXELS_PER_BEAT) as usize + 1;
        for beat in 0..=beats {
            let x = timeline_left + beat as f32 * PIXELS_PER_BEAT;
            let is_bar = beat as f64 % BEATS_PER_BAR == 0.0;
            let color = if is_bar { colors.grid_bar } else { colors.grid };
            painter.vline(x, ruler_bottom..=area.bottom(), Stroke::new(1.0, color));
            if is_bar {
                let bar = beat as f64 / BEATS_PER_BAR + 1.0;
                painter.text(
                    egui::pos2(x + 4.0, (area.top() + ruler_bottom) / 2.0),
                    Align2::LEFT_CENTER,
                    format!("{bar}"),
                    FontId::proportional(sizes.text_size * 0.9),
                    colors.text_dim,
                );
                painter.vline(
                    x,
                    area.top()..=ruler_bottom,
                    Stroke::new(1.0, colors.grid_bar),
                );
            }
        }
        painter.hline(
            area.x_range(),
            ruler_bottom,
            Stroke::new(1.0, colors.border),
        );
        ui.allocate_space(egui::vec2(area.width(), sizes.ruler_height));

        // The tracks scroll up and down under the ruler.
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut remove = None;
                for index in 0..self.project.tracks().len() {
                    if self.track_row(ui, index) {
                        remove = Some(index);
                    }
                }
                // Removing changes the list, so it happens after the loop.
                if let Some(index) = remove {
                    for command in self.project.remove_track(index) {
                        self.send(command);
                    }
                }
            });

        if self.project.tracks().is_empty() {
            painter.text(
                egui::pos2((timeline_left + area.right()) / 2.0, area.center().y),
                Align2::CENTER_CENTER,
                "No tracks yet. Add one from the browser.",
                FontId::proportional(sizes.text_size),
                colors.text_dim,
            );
        }

        // The playhead goes last, so it's drawn over everything.
        let x = timeline_left + self.position_beats() as f32 * PIXELS_PER_BEAT;
        if x <= area.right() {
            painter.vline(x, area.y_range(), Stroke::new(1.5, colors.playhead));
        }
    }

    /// One track's row. Returns true if its remove button was clicked.
    fn track_row(&mut self, ui: &mut Ui, index: usize) -> bool {
        let theme = Theme::get(ui.ctx());
        let (colors, sizes) = (&theme.colors, &theme.sizes);
        let (row, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), sizes.track_height),
            Sense::hover(),
        );
        ui.painter().hline(
            row.x_range(),
            row.bottom(),
            Stroke::new(1.0, colors.grid_bar),
        );
        let header = Rect::from_x_y_ranges(
            row.left()..=row.left() + sizes.track_header_width,
            row.y_range(),
        );
        ui.painter().vline(
            header.right(),
            row.y_range(),
            Stroke::new(1.0, colors.border),
        );

        let track = &self.project.tracks()[index];
        let (mut gain, mut pan) = (track.gain, track.pan);
        let name = format!("{}. {}", index + 1, track.name);
        let mut remove = false;

        let inside = UiBuilder::new()
            .max_rect(header.shrink2(egui::vec2(sizes.spacing * 1.5, 0.0)))
            .layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(inside, |ui| {
            w::name_label(ui, &name, 100.0).on_hover_text(&name);

            let gain_knob = w::knob(ui, &mut gain, 0.0..=1.0, 0.5)
                .on_hover_text(format!("Gain {:.0}%", gain * 100.0));
            if gain_knob.changed() {
                let command = self.project.set_gain(index, gain);
                self.send(command);
            }
            let pan_knob = w::knob(ui, &mut pan, -1.0..=1.0, 0.0).on_hover_text(pan_text(pan));
            if pan_knob.changed() {
                let command = self.project.set_pan(index, pan);
                self.send(command);
            }
            if self.project.has_editor(index) {
                let mut open = self.project.is_editor_open(index);
                if w::toggle(ui, &mut open, "Editor").changed() {
                    let result = self.project.toggle_editor(index);
                    self.error = result.err();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                remove = w::button(ui, "×").on_hover_text("Remove track").clicked();
            });
        });
        remove
    }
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
