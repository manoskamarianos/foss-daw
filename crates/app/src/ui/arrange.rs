//! The arrange view: one row per track, with its header (name, knobs, buttons) on the
//! left and its timeline lane on the right, under a ruler of bar numbers.
//!
//! Ctrl + wheel zooms around the mouse; Shift + wheel (or swiping sideways) scrolls along
//! time. Regions are drawn and edited in `regions.rs`.

use super::{BEATS_PER_BAR, DawApp};
use eframe::egui::{
    self, Align, Align2, FontId, Layout, Painter, Rect, Sense, Stroke, Ui, UiBuilder,
};
use foss_daw_ui_kit::{Theme, TimelineView, widgets as w};

/// The closest grid lines may get, in pixels, before the grid gets coarser.
pub(super) const MIN_LINE_GAP: f32 = 8.0;
/// The same for bar numbers in the ruler, which need room for their text.
const MIN_LABEL_GAP: f32 = 40.0;

impl DawApp {
    pub(super) fn arrange(&mut self, ui: &mut Ui) {
        let theme = Theme::get(ui.ctx());
        let (colors, sizes) = (&theme.colors, &theme.sizes);
        let area = ui.available_rect_before_wrap();
        let left = area.left() + sizes.track_header_width;
        let ruler_bottom = area.top() + sizes.ruler_height;
        let timeline = Rect::from_x_y_ranges(left..=area.right(), area.y_range());
        let width = timeline.width();

        // Input first, so this frame already shows the new view, and before the track
        // list's scroll area below takes the wheel.
        self.free_placement = ui.input(|i| i.modifiers.alt);
        if self.timeline.handle_input(ui, timeline) {
            self.follow = false; // scrolling by hand stops following, like in Logic
        }
        if self.follow && self.playing {
            self.timeline.follow(self.position_beats(), width);
        }
        let view = &self.timeline;

        let painter = ui.painter().clone();
        let headers = Rect::from_x_y_ranges(area.left()..=left, area.y_range());
        painter.rect_filled(headers, 0.0, colors.panel);

        let on_timeline = painter.with_clip_rect(timeline);
        let lanes = Rect::from_x_y_ranges(left..=area.right(), ruler_bottom..=area.bottom());
        draw_grid(&on_timeline, view, lanes, &theme);
        let ruler = Rect::from_x_y_ranges(left..=area.right(), area.top()..=ruler_bottom);
        draw_ruler(&on_timeline, view, ruler, &theme);
        painter.hline(
            area.x_range(),
            ruler_bottom,
            Stroke::new(1.0, colors.border),
        );
        ui.allocate_space(egui::vec2(area.width(), sizes.ruler_height));

        // The tracks scroll up and down under the ruler.
        let rows = egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut remove = None;
                let mut rows = Vec::new();
                for index in 0..self.project.tracks().len() {
                    if self.track_row(ui, index, &mut rows) {
                        remove = Some(index);
                    }
                }
                // Removing changes the list, so it happens after the loop.
                if let Some(index) = remove {
                    for command in self.project.remove_track(index) {
                        self.send(command);
                    }
                }
                rows
            })
            .inner;
        self.update_region_drag(ui, left, &rows);
        self.region_keys(ui);

        if self.project.tracks().is_empty() {
            painter.text(
                egui::pos2((left + area.right()) / 2.0, area.center().y),
                Align2::CENTER_CENTER,
                "No tracks yet. Add one from the browser.",
                FontId::proportional(sizes.text_size),
                colors.text_dim,
            );
        }

        // The playhead goes last, so it's drawn over everything.
        let x = self.timeline.x_of(self.position_beats(), left);
        on_timeline.vline(x, area.y_range(), Stroke::new(1.5, colors.playhead));
    }

    /// One track's row. Adds its lane to `rows`; returns true if its remove button was clicked.
    fn track_row(&mut self, ui: &mut Ui, index: usize, rows: &mut Vec<(usize, Rect)>) -> bool {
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

        let lane = Rect::from_x_y_ranges(header.right()..=row.right(), row.y_range());
        rows.push((index, lane));
        self.lane(ui, index, lane);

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

/// Grid lines across `area`, as fine as the zoom allows; bar lines stand out.
pub(super) fn draw_grid(painter: &Painter, view: &TimelineView, area: Rect, theme: &Theme) {
    let step = view.grid_step(MIN_LINE_GAP, BEATS_PER_BAR);
    for (beat, x) in view.lines(step, area.left(), area.width()) {
        let color = if beat % BEATS_PER_BAR == 0.0 {
            theme.colors.grid_bar
        } else {
            theme.colors.grid
        };
        painter.vline(x, area.y_range(), Stroke::new(1.0, color));
    }
}

/// Bar numbers in `ruler`, spaced so they don't crowd.
pub(super) fn draw_ruler(painter: &Painter, view: &TimelineView, ruler: Rect, theme: &Theme) {
    let label_step = view
        .grid_step(MIN_LABEL_GAP, BEATS_PER_BAR)
        .max(BEATS_PER_BAR);
    for (beat, x) in view.lines(label_step, ruler.left(), ruler.width()) {
        let bar = beat / BEATS_PER_BAR + 1.0;
        painter.vline(x, ruler.y_range(), Stroke::new(1.0, theme.colors.grid_bar));
        painter.text(
            egui::pos2(x + 4.0, ruler.center().y),
            Align2::LEFT_CENTER,
            format!("{bar}"),
            FontId::proportional(theme.sizes.text_size * 0.9),
            theme.colors.text_dim,
        );
    }
}
