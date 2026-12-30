//! Regions in the arrange view: drawing them, and editing them with the mouse.
//!
//! - Double-click an empty spot on an instrument track: a new one-bar region.
//! - Click: select. Drag the middle: move (also onto another instrument track).
//! - Drag an edge: trim. Right-click: split or delete. Delete / Backspace: delete.
//! - Everything snaps to the grid you see; hold Alt to place freely.

use super::{BEATS_PER_BAR, DawApp, arrange::MIN_LINE_GAP};
use crate::project::{RegionId, TICKS_PER_BEAT, Ticks};
use eframe::egui::{self, Align2, CursorIcon, FontId, Key, Rect, Sense, Stroke, Ui};
use foss_daw_ui_kit::{Theme, widgets as w};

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
enum Part {
    Body,
    LeftEdge,
    RightEdge,
}

fn beats(ticks: Ticks) -> f64 {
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
                self.selected = Some(region.id);
            }
            if response.drag_started() {
                // Where the press began, not where the drag was noticed a few pixels later.
                let origin = ui.input(|i| i.pointer.press_origin());
                if let Some(origin) = origin.or(response.interact_pointer_pos()) {
                    self.selected = Some(region.id);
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
                self.selected = Some(region.id);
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

    /// Delete or Backspace deletes the selected region.
    pub(super) fn region_keys(&mut self, ui: &Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return; // typing in a text field
        }
        let pressed = ui.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace));
        if pressed && let Some(id) = self.selected.take() {
            self.project.delete_region(id);
        }
    }

    /// `beat` in ticks, on the grid you see (`round` picks the nearest line; `floor` the
    /// one to the left). With Alt held, it isn't snapped.
    fn snap(&self, beat: f64, round: fn(f64) -> f64) -> Ticks {
        let ticks = beat * TICKS_PER_BEAT as f64;
        if self.free_placement {
            return ticks.round() as Ticks;
        }
        let step = self.timeline.grid_step(MIN_LINE_GAP, BEATS_PER_BAR) * TICKS_PER_BEAT as f64;
        (round(ticks / step) * step) as Ticks
    }
}

/// Which part of a region `x` is over: an edge (for trimming) or the middle (for moving).
fn part_at(rect: Rect, x: f32) -> Part {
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
