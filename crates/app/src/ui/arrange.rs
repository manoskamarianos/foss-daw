//! The arrange view: one row per track, with its header (name, knobs, buttons) on the
//! left and its timeline lane on the right, under a ruler of bar numbers.
//!
//! Ctrl + wheel zooms around the mouse; Shift + wheel (or swiping sideways) scrolls along
//! time. Regions are drawn and edited in `regions.rs`.

use super::regions::snap;
use super::{BEATS_PER_BAR, DawApp};
use crate::project::{RegionKind, TICKS_PER_BEAT, Ticks};
use eframe::egui::{
    self, Align, Align2, FontId, Layout, Painter, Rect, Sense, Stroke, Ui, UiBuilder,
};
use foss_daw_ui_kit::gradient::hex;
use foss_daw_ui_kit::widgets::{self as w, Icon};
use foss_daw_ui_kit::{Theme, TimelineView, fonts};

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
        let looping = self.project.looping();
        if let Some(range) = self.project.loop_range() {
            draw_loop(&on_timeline, view, ruler, range, looping, &theme);
        }
        draw_ruler(&on_timeline, view, ruler, &theme);
        self.ruler_input(ui, ruler);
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
                    self.selected_track = None; // the tracks after it move up
                    for command in self.project.remove_track(index) {
                        self.send(command);
                    }
                }
                rows
            })
            .inner;
        self.update_region_drag(ui, left, &rows);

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

    /// Click or drag on the ruler to move the playhead; Shift+drag to set the loop. Both
    /// snap to the grid, unless Alt is held.
    fn ruler_input(&mut self, ui: &mut Ui, ruler: Rect) {
        let response = ui.interact(ruler, ui.scope_id().with("ruler"), Sense::click_and_drag());
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        let Some(pos) = response.interact_pointer_pos() else {
            self.loop_drag = None;
            return;
        };
        let at = |app: &Self| {
            let beat = app.timeline.beat_at(pos.x, ruler.left());
            snap(&app.timeline, beat, f64::round, app.free_placement)
        };
        let shift = ui.input(|i| i.modifiers.shift);
        if response.drag_started() && shift {
            self.loop_drag = Some(at(self));
        }
        if let Some(origin) = self.loop_drag {
            let tick = at(self);
            let range = (origin.min(tick), origin.max(tick));
            if response.dragged() && self.project.loop_range() != Some(range) {
                let command = self.project.set_loop_range(origin, tick);
                self.send(command);
            }
            if response.drag_stopped() {
                self.loop_drag = None;
            }
        } else if (response.is_pointer_button_down_on() && !shift) || response.clicked() {
            let tick = at(self);
            if tick != self.play_start {
                self.locate(tick);
            }
        }
    }

    /// One track's row. Adds its lane to `rows`; returns true if "Remove track" was picked.
    fn track_row(&mut self, ui: &mut Ui, index: usize, rows: &mut Vec<(usize, Rect)>) -> bool {
        let theme = Theme::get(ui.ctx());
        let (colors, sizes) = (&theme.colors, &theme.sizes);
        let (row, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), sizes.track_height),
            Sense::hover(),
        );
        ui.painter().hline(
            row.x_range(),
            row.bottom() - 0.5,
            Stroke::new(1.0, colors.border),
        );
        let header = Rect::from_x_y_ranges(
            row.left()..=row.left() + sizes.track_header_width,
            row.top()..=row.bottom() - 1.0,
        );
        ui.painter().vline(
            header.right(),
            row.y_range(),
            Stroke::new(1.0, colors.border),
        );

        let lane = Rect::from_x_y_ranges(header.right()..=row.right(), row.y_range());
        rows.push((index, lane));
        self.lane(ui, index, lane);
        self.track_header(ui, index, header)
    }

    /// A track's header, as in the design: a strip in the track's colour with its kind's
    /// icon, the name with M and S under it, and the volume knob. Click to select the
    /// track; right-click for more. Returns true if "Remove track" was picked.
    fn track_header(&mut self, ui: &mut Ui, index: usize, header: Rect) -> bool {
        let theme = Theme::get(ui.ctx());
        let colors = &theme.colors;
        let selected = self.selected_track == Some(index);
        let track = &self.project.tracks()[index];
        let (name, color, is_audio) = (
            track.name.clone(),
            colors.tracks[usize::from(track.color) % colors.tracks.len()],
            self.project.region_kind(index) == Some(RegionKind::Audio),
        );
        let has_editor = self.project.has_editor(index);

        // The whole header first, so the buttons on it get their own clicks.
        let response = ui.interact(
            header,
            ui.scope_id().with(("header", index)),
            Sense::click(),
        );
        if response.clicked() {
            self.selected_track = Some(index);
        }
        let mut remove = false;
        response.context_menu(|ui| {
            ui.set_min_width(180.0);
            if w::menu_item(ui, "Open editor", None, has_editor).clicked() {
                self.toggle_editor(index);
                ui.close();
            }
            if w::menu_item(ui, "Remove track", None, true).clicked() {
                remove = true;
                ui.close();
            }
        });

        let painter = ui.painter();
        let fill = if selected {
            colors.surface
        } else {
            colors.panel
        };
        painter.rect_filled(header, 0.0, fill);

        // The colour strip, with the kind's icon. Clicking it opens the instrument.
        let strip = Rect::from_x_y_ranges(header.left()..=header.left() + 20.0, header.y_range());
        painter.rect_filled(strip, 0.0, color);
        let (icon, kind) = if is_audio {
            (Icon::AudioTrack, "Audio track")
        } else {
            (Icon::MidiTrack, "MIDI track")
        };
        w::paint_icon(painter, icon, strip.center(), 14.0, hex(0x15181C));
        let strip_response =
            ui.interact(strip, ui.scope_id().with(("strip", index)), Sense::click());
        if has_editor {
            let strip_response = strip_response
                .on_hover_text("Open the instrument's window")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if strip_response.clicked() {
                self.toggle_editor(index);
            }
        } else {
            strip_response.on_hover_text(kind);
        }

        // The name, with M and S under it.
        let knob_size = 36.0;
        let right = header.right() - 10.0;
        let text_left = strip.right() + 10.0;
        let column = Rect::from_x_y_ranges(
            text_left..=right - knob_size - 10.0,
            header.center().y - 22.5..=header.center().y + 22.5,
        );
        let mut inside = ui.new_child(
            UiBuilder::new()
                .max_rect(column)
                .layout(Layout::top_down(Align::Min)),
        );
        inside.spacing_mut().item_spacing = egui::vec2(3.0, 5.0);
        let font = if selected {
            fonts::strong(13.0)
        } else {
            fonts::body(13.0)
        };
        inside.add(
            egui::Label::new(egui::RichText::new(&name).font(font).color(colors.text))
                .truncate()
                .selectable(false),
        );
        inside.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            self.mute_solo_buttons(ui, index, 23.0);
        });

        // The volume knob, on the right.
        let knob = Rect::from_center_size(
            egui::pos2(right - knob_size / 2.0, header.center().y),
            egui::Vec2::splat(knob_size),
        );
        let mut knob_ui = ui.new_child(UiBuilder::new().max_rect(knob));
        self.volume_knob(&mut knob_ui, index, knob_size);
        remove
    }

    /// Opens or closes a track's plugin window.
    fn toggle_editor(&mut self, index: usize) {
        let result = self.project.toggle_editor(index);
        self.error = result.err();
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

/// The loop's stretch on the ruler: bright while looping is on, faint while it's off.
fn draw_loop(
    painter: &Painter,
    view: &TimelineView,
    ruler: Rect,
    (start, end): (Ticks, Ticks),
    on: bool,
    theme: &Theme,
) {
    let x = |tick: Ticks| view.x_of(tick as f64 / TICKS_PER_BEAT as f64, ruler.left());
    let band = Rect::from_x_y_ranges(x(start)..=x(end), ruler.y_range());
    let color = if on {
        theme.colors.accent
    } else {
        theme.colors.text_dim
    };
    painter.rect_filled(band, 0.0, color.gamma_multiply(0.35));
    for edge in [band.left(), band.right()] {
        painter.vline(edge, ruler.y_range(), Stroke::new(1.5, color));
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
