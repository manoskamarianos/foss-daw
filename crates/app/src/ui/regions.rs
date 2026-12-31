//! Regions in the arrange view: drawing them, and editing them with the mouse.
//!
//! - Double-click an empty spot on an instrument track: a new one-bar region.
//! - Click: select. Drag the middle: move (also onto another instrument track).
//! - Drag an edge: trim. Right-click: split or delete. Delete / Backspace: delete.
//! - Everything snaps to the grid you see; hold Alt to place freely.

use super::piano_roll::PianoRoll;
use super::{BEATS_PER_BAR, DawApp, arrange::MIN_LINE_GAP};
use crate::project::{RegionId, TICKS_PER_BEAT, Ticks};
use eframe::egui::{self, Align2, CursorIcon, FontId, Key, Painter, Rect, Sense, Stroke, Ui};
use foss_daw_ui_kit::{Theme, TimelineView, widgets as w};

/// How close to a region's edge (in pixels) a drag trims instead of moving.
const EDGE: f32 = 6.0;

/// A region being dragged: what's being changed, and how things were when it started.
#[derive(Clone, Copy)]
pub(super) struct RegionDrag {
    id: RegionId,
    part: Part,
    /// The beat under the mouse when the drag started.
    grab_beat: f64,
    start: Ticks,
    end: Ticks,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Part {
    Body,
    LeftEdge,
    RightEdge,
}

pub(super) fn beats(ticks: Ticks) -> f64 {
    ticks as f64 / TICKS_PER_BEAT as f64
}

impl DawApp {
    /// Draws one track's lane, with its regions, and reacts to clicks on them.
    pub(super) fn lane(&mut self, ui: &mut Ui, track: usize, lane: Rect) {
        if !self.project.accepts_regions(track) {
            return;
        }
        let theme = Theme::get(ui.ctx());
        let colors = &theme.colors;
        let left = lane.left();

        let background = ui.interact(lane, ui.scope_id().with(("lane", track)), Sense::click());
        if background.clicked() {
            self.selected = None;
        }
        if background.double_clicked()
            && let Some(pos) = background.interact_pointer_pos()
        {
            // A bar long, starting at the grid line left of the click.
            let start = self.snap(self.timeline.beat_at(pos.x, left), f64::floor);
            let bar = (BEATS_PER_BAR * TICKS_PER_BEAT as f64) as Ticks;
            self.selected = self.project.add_region(track, start, bar);
        }

        let painter = ui.painter().with_clip_rect(lane.intersect(ui.clip_rect()));
        let regions = self.project.tracks()[track].regions.clone();
        for region in regions {
            let x_range = self.timeline.x_of(beats(region.start), left)
                ..=self.timeline.x_of(beats(region.end()), left);
            let rect = Rect::from_x_y_ranges(x_range, lane.y_range()).shrink2(egui::vec2(0.0, 2.0));
            if rect.right() < lane.left() || rect.left() > lane.right() {
                continue; // off screen
            }
            let response = ui.interact(
                rect.intersect(lane),
                ui.scope_id().with(("region", region.id)),
                Sense::click_and_drag(),
            );

            if let Some(pos) = response.hover_pos() {
                let icon = match part_at(rect, pos.x) {
                    Part::Body if response.dragged() => CursorIcon::Grabbing,
                    Part::Body => CursorIcon::Grab,
                    Part::LeftEdge | Part::RightEdge => CursorIcon::ResizeHorizontal,
                };
                ui.ctx().set_cursor_icon(icon);
            }
            if response.clicked() {
                self.select_region(region.id);
            }
            if response.double_clicked() {
                self.piano_roll = Some(PianoRoll::open(region.id, beats(region.start)));
                self.bottom = Some(super::Bottom::PianoRoll);
            }
            if response.drag_started() {
                // Where the press began, not where the drag was noticed a few pixels later.
                let origin = ui.input(|i| i.pointer.press_origin());
                if let Some(origin) = origin.or(response.interact_pointer_pos()) {
                    self.select_region(region.id);
                    self.drag = Some(RegionDrag {
                        id: region.id,
                        part: part_at(rect, origin.x),
                        grab_beat: self.timeline.beat_at(origin.x, left),
                        start: region.start,
                        end: region.end(),
                    });
                }
            }
            if response.secondary_clicked() {
                self.select_region(region.id);
                if let Some(pos) = response.interact_pointer_pos() {
                    self.split_at = self.snap(self.timeline.beat_at(pos.x, left), f64::round);
                }
            }
            response.context_menu(|ui| {
                if w::button(ui, "Split here").clicked() {
                    self.project.split_region(region.id, self.split_at);
                    ui.close();
                }
                if w::button(ui, "Delete").clicked() {
                    self.project.delete_region(region.id);
                    ui.close();
                }
            });

            let selected = self.selected == Some(region.id);
            let stroke = if selected {
                Stroke::new(2.0, colors.text)
            } else {
                Stroke::new(1.0, colors.border)
            };
            painter.rect(
                rect,
                theme.sizes.rounding,
                colors.region,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter
                .with_clip_rect(rect.intersect(painter.clip_rect()))
                .text(
                    rect.left_top() + egui::vec2(6.0, 4.0),
                    Align2::LEFT_TOP,
                    "Region",
                    FontId::proportional(theme.sizes.text_size * 0.9),
                    colors.text,
                );
            self.draw_note_preview(&painter, region.id, rect, left, &theme);
        }
    }

    /// Carries on a region drag, after every row has been drawn (so we know which track
    /// is under the mouse). `rows` are the tracks' lanes on screen.
    pub(super) fn update_region_drag(&mut self, ui: &Ui, left: f32, rows: &[(usize, Rect)]) {
        let Some(drag) = self.drag else {
            return;
        };
        if self.project.region(drag.id).is_none() {
            self.drag = None; // deleted mid-drag
            return;
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.drag = None; // let go
            return;
        }
        let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let moved = self.timeline.beat_at(pos.x, left) - drag.grab_beat;
        match drag.part {
            Part::Body => {
                let start = self.snap(beats(drag.start) + moved, f64::round);
                let track = rows
                    .iter()
                    .find(|(_, lane)| lane.y_range().contains(pos.y))
                    .map(|(track, _)| *track);
                let current = self
                    .project
                    .tracks()
                    .iter()
                    .position(|t| t.regions.iter().any(|r| r.id == drag.id));
                if let Some(track) = track.or(current) {
                    self.project.move_region(drag.id, start, track);
                }
            }
            Part::LeftEdge => {
                let start = self.snap(beats(drag.start) + moved, f64::round);
                self.project.trim_region_start(drag.id, start);
            }
            Part::RightEdge => {
                let end = self.snap(beats(drag.end) + moved, f64::round);
                self.project.trim_region_end(drag.id, end);
            }
        }
    }

    /// Delete or Backspace deletes the selected note in the piano roll, or else the
    /// selected region.
    pub(super) fn region_keys(&mut self, ui: &Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return; // typing in a text field
        }
        let pressed = ui.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace));
        if !pressed {
            return;
        }
        // A note goes first, but only if the piano roll is showing.
        let roll_shown = self.bottom == Some(super::Bottom::PianoRoll);
        if roll_shown
            && let Some(roll) = &mut self.piano_roll
            && let Some(note) = roll.selected.take()
        {
            self.project.delete_note(roll.region, note);
        } else if let Some(id) = self.selected.take() {
            self.project.delete_region(id);
        }
    }

    /// Selects a region; a note selected in the piano roll is let go, so Delete is clear.
    fn select_region(&mut self, id: RegionId) {
        self.selected = Some(id);
        if let Some(roll) = &mut self.piano_roll {
            roll.selected = None;
        }
    }

    /// Small bars for a region's notes, so you can see what's in it. Pitches are spread
    /// over the region's height, from its lowest note to its highest. `left` is the
    /// lane's left edge.
    fn draw_note_preview(
        &self,
        painter: &Painter,
        region: RegionId,
        rect: Rect,
        left: f32,
        theme: &Theme,
    ) {
        let Some((origin, notes)) = self.project.region_notes(region) else {
            return;
        };
        let (Some(low), Some(high)) = (
            notes.iter().map(|n| n.pitch).min(),
            notes.iter().map(|n| n.pitch).max(),
        ) else {
            return; // no notes
        };
        // Below the name, with a little room at the edges.
        let inner = Rect::from_min_max(
            rect.left_top() + egui::vec2(0.0, 18.0),
            rect.right_bottom() - egui::vec2(0.0, 3.0),
        );
        let span = (high - low).max(1) as f32;
        let on_region = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        for note in notes {
            let y = inner.bottom() - (note.pitch - low) as f32 / span * inner.height();
            let x0 = self.timeline.x_of(beats(origin + note.start), left);
            let x1 = self.timeline.x_of(beats(origin + note.end()), left);
            on_region.hline(
                x0..=x1.max(x0 + 1.0),
                y,
                Stroke::new(2.0, theme.colors.note),
            );
        }
    }

    /// `beat` in ticks, on the arrange view's grid. See [`snap`].
    fn snap(&self, beat: f64, round: fn(f64) -> f64) -> Ticks {
        snap(&self.timeline, beat, round, self.free_placement)
    }
}

/// Which part of a region `x` is over: an edge (for trimming) or the middle (for moving).
pub(super) fn part_at(rect: Rect, x: f32) -> Part {
    // Small regions keep a middle to grab.
    let edge = EDGE.min(rect.width() / 4.0);
    if x < rect.left() + edge {
        Part::LeftEdge
    } else if x > rect.right() - edge {
        Part::RightEdge
    } else {
        Part::Body
    }
}

/// `beat` in ticks, on the grid `view` shows (`round` picks the nearest line; `floor` the
/// one to the left). With `free` (Alt held), it isn't snapped.
pub(super) fn snap(view: &TimelineView, beat: f64, round: fn(f64) -> f64, free: bool) -> Ticks {
    let ticks = beat * TICKS_PER_BEAT as f64;
    if free {
        return ticks.round() as Ticks;
    }
    (round(ticks / grid_ticks(view)) * grid_ticks(view)) as Ticks
}

/// How many ticks apart the grid lines `view` shows are.
pub(super) fn grid_ticks(view: &TimelineView) -> f64 {
    view.grid_step(MIN_LINE_GAP, BEATS_PER_BAR) * TICKS_PER_BEAT as f64
}
