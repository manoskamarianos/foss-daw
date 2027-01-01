//! The piano roll: one region's notes, with time left to right and pitch bottom to top.
//! It opens at the bottom when a region is double-clicked.
//!
//! - Double-click an empty spot: a new note, one grid step long.
//! - Click: select. Drag the middle: move (in time and pitch). Drag an edge: resize.
//! - Delete / Backspace: delete the selected note.
//! - Click (or drag along) the keyboard on the left to hear the pitches.
//! - Ctrl + wheel zooms, Shift + wheel scrolls along time; the wheel scrolls the pitches.
//! - Everything snaps to the grid you see; hold Alt to place freely.

use super::DawApp;
use super::arrange::{draw_grid, draw_ruler};
use super::regions::{Part, beats, grid_ticks, part_at, snap};
use crate::project::{NoteId, RegionId, Snap, Ticks};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Rect, Sense, Stroke, Ui};
use foss_daw_engine::Command;
use foss_daw_ui_kit::{Theme, TimelineView, widgets as w};

/// MIDI has 128 pitches, 0 to 127.
const PITCHES: u8 = 128;
/// The pitch shown in the middle when the piano roll opens: the C above middle C.
const START_PITCH: u8 = 72;
/// How loud the keyboard plays, from 0 to 1.
const KEYBOARD_VELOCITY: f32 = 0.8;

/// The open piano roll's own state.
pub(super) struct PianoRoll {
    pub(super) region: RegionId,
    /// Its own zoom and scroll, apart from the arrange view's.
    view: TimelineView,
    pub(super) selected: Option<NoteId>,
    drag: Option<NoteDrag>,
    /// The key held down on the keyboard, which is sounding: its track and pitch. The
    /// track is kept so the note can be let go even if the region is gone by then.
    sounding: Option<(usize, u8)>,
    /// Scroll to `START_PITCH` on the first frame.
    scroll_to_start: bool,
}

impl PianoRoll {
    pub(super) fn open(region: RegionId, start_beat: f64) -> Self {
        Self {
            region,
            view: TimelineView {
                start: start_beat,
                pixels_per_beat: 48.0,
            },
            selected: None,
            drag: None,
            sounding: None,
            scroll_to_start: true,
        }
    }
}

/// A note being dragged: what's being changed, and how things were when it started.
#[derive(Clone, Copy)]
struct NoteDrag {
    note: NoteId,
    part: Part,
    grab_beat: f64,
    grab_pitch: i32,
    start: Ticks,
    end: Ticks,
    pitch: u8,
}

fn is_black_key(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

/// "C4" for 60 (middle C), "C-1" for 0.
fn note_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    format!("{}{}", NAMES[(pitch % 12) as usize], pitch as i32 / 12 - 1)
}

impl DawApp {
    /// The piano roll panel. Closes itself if its region is gone.
    pub(super) fn piano_roll(&mut self, ui: &mut Ui) {
        // Taken out while it's drawn, so it and the project can both be changed.
        let Some(mut roll) = self.piano_roll.take() else {
            return;
        };
        let keep_open =
            self.project.region(roll.region).is_some() && self.draw_piano_roll(ui, &mut roll);
        if keep_open {
            self.piano_roll = Some(roll);
        } else {
            self.stop_sounding(&mut roll);
        }
    }

    /// Returns false when the close button was clicked.
    fn draw_piano_roll(&mut self, ui: &mut Ui, roll: &mut PianoRoll) -> bool {
        let theme = Theme::get(ui.ctx());
        let (colors, sizes) = (&theme.colors, &theme.sizes);
        let track = self.project.region_track(roll.region);

        let mut keep_open = true;
        ui.horizontal(|ui| {
            w::label(ui, "Piano roll");
            if let Some(track) = track {
                w::dim_label(ui, &self.project.tracks()[track].name);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                keep_open = !w::button(ui, "×").on_hover_text("Close").clicked();
            });
        });

        let area = ui.available_rect_before_wrap();
        let left = area.left() + sizes.keyboard_width;
        let ruler = Rect::from_x_y_ranges(
            left..=area.right(),
            area.top()..=area.top() + sizes.ruler_height,
        );
        let notes_area = Rect::from_x_y_ranges(left..=area.right(), ruler.bottom()..=area.bottom());

        // Before the scroll area below takes the wheel.
        roll.view.handle_input(ui, notes_area);
        let free = ui.input(|i| i.modifiers.alt);

        let painter = ui.painter().with_clip_rect(ruler.union(notes_area));
        draw_ruler(&painter, &roll.view, ruler, &theme);
        painter.hline(
            area.x_range(),
            ruler.bottom(),
            Stroke::new(1.0, colors.border),
        );
        ui.allocate_space(egui::vec2(area.width(), sizes.ruler_height));

        let row = sizes.note_height;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("piano roll")
            .auto_shrink(false);
        if roll.scroll_to_start {
            roll.scroll_to_start = false;
            let rows_above = (PITCHES - 1 - START_PITCH) as f32;
            scroll = scroll.vertical_scroll_offset(rows_above * row - notes_area.height() / 2.0);
        }
        scroll.show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), row * PITCHES as f32),
                Sense::hover(),
            );
            let keys = Rect::from_x_y_ranges(rect.left()..=left, rect.y_range());
            let grid = Rect::from_x_y_ranges(left..=rect.right(), rect.y_range());
            let visible = ui.clip_rect();
            let painter = ui.painter().with_clip_rect(visible);
            let on_grid = painter.with_clip_rect(grid.intersect(visible));
            let pitch_top = |pitch: u8| rect.top() + (PITCHES - 1 - pitch) as f32 * row;
            let pitch_at = |y: f32| PITCHES as i32 - 1 - ((y - rect.top()) / row).floor() as i32;

            // One row per pitch: darker for black keys, a stronger line under each C.
            for pitch in 0..PITCHES {
                let top = pitch_top(pitch);
                if top > visible.bottom() || top + row < visible.top() {
                    continue;
                }
                let black = is_black_key(pitch);
                let lane = Rect::from_x_y_ranges(grid.x_range(), top..=top + row);
                on_grid.rect_filled(
                    lane,
                    0.0,
                    if black {
                        colors.panel
                    } else {
                        colors.background
                    },
                );
                let line = if pitch % 12 == 0 {
                    colors.grid_bar
                } else {
                    colors.grid
                };
                painter.hline(rect.x_range(), top + row, Stroke::new(1.0, line));

                let key = Rect::from_x_y_ranges(keys.x_range(), top..=top + row);
                let fill = if roll.sounding.map(|(_, p)| p) == Some(pitch) {
                    colors.accent
                } else if black {
                    colors.key_black
                } else {
                    colors.key_white
                };
                painter.rect_filled(key.shrink2(egui::vec2(0.0, 0.5)), 0.0, fill);
                if pitch % 12 == 0 {
                    painter.text(
                        key.right_center() - egui::vec2(4.0, 0.0),
                        Align2::RIGHT_CENTER,
                        note_name(pitch),
                        FontId::proportional(row * 0.8),
                        colors.key_black,
                    );
                }
            }
            draw_grid(&on_grid, &roll.view, grid, &theme);

            // Shade the time outside the region: notes there are hidden by a trim.
            let (origin, notes) = match self.project.region_notes(roll.region) {
                Some((origin, notes)) => (origin, notes.to_vec()),
                None => return,
            };
            let region = self.project.region(roll.region).cloned();
            let Some(region) = region else { return };
            let region_x = roll.view.x_of(beats(region.start), left)
                ..=roll.view.x_of(beats(region.end()), left);
            let shade = Color32::from_black_alpha(110);
            on_grid.rect_filled(
                Rect::from_x_y_ranges(grid.left()..=*region_x.start(), grid.y_range()),
                0.0,
                shade,
            );
            on_grid.rect_filled(
                Rect::from_x_y_ranges(*region_x.end()..=grid.right(), grid.y_range()),
                0.0,
                shade,
            );

            // The keyboard: hold a key to hear it, drag along to play the others.
            let keyboard = ui.interact(
                keys,
                ui.scope_id().with("keyboard"),
                Sense::click_and_drag(),
            );
            let held = keyboard
                .is_pointer_button_down_on()
                .then(|| ui.input(|i| i.pointer.latest_pos()))
                .flatten()
                .map(|pos| pitch_at(pos.y).clamp(0, PITCHES as i32 - 1) as u8);
            if held != roll.sounding.map(|(_, p)| p)
                && let Some(track) = track
            {
                self.stop_sounding(roll);
                if let Some(pitch) = held {
                    self.send(Command::NoteOn {
                        track,
                        note: pitch,
                        velocity: KEYBOARD_VELOCITY,
                    });
                    roll.sounding = Some((track, pitch));
                }
            }

            // The empty grid: double-click to add a note, click to deselect.
            let background = ui.interact(grid, ui.scope_id().with("grid"), Sense::click());
            if background.clicked() {
                roll.selected = None;
            }
            if background.double_clicked()
                && let Some(pos) = background.interact_pointer_pos()
            {
                let start = snap(
                    &roll.view,
                    roll.view.beat_at(pos.x, left),
                    f64::floor,
                    free,
                    Snap::Adaptive,
                );
                let length = grid_ticks(&roll.view) as Ticks;
                let pitch = pitch_at(pos.y).clamp(0, PITCHES as i32 - 1) as u8;
                roll.selected = self.project.add_note(roll.region, start, length, pitch);
                self.selected = None; // notes and regions aren't selected at the same time
            }

            for note in &notes {
                let x_range = roll.view.x_of(beats(origin + note.start), left)
                    ..=roll.view.x_of(beats(origin + note.end()), left);
                let top = pitch_top(note.pitch);
                let rect = Rect::from_x_y_ranges(x_range, top + 1.0..=top + row - 1.0);
                if !rect.intersects(visible) || !rect.intersects(grid) {
                    continue;
                }
                let response = ui.interact(
                    rect.intersect(grid),
                    ui.scope_id().with(("note", note.id)),
                    Sense::click_and_drag(),
                );
                if let Some(pos) = response.hover_pos() {
                    ui.ctx().set_cursor_icon(match part_at(rect, pos.x) {
                        Part::Body => CursorIcon::Grab,
                        Part::LeftEdge | Part::RightEdge => CursorIcon::ResizeHorizontal,
                    });
                }
                if response.clicked() {
                    roll.selected = Some(note.id);
                    self.selected = None;
                }
                if response.drag_started() {
                    let origin_pos = ui.input(|i| i.pointer.press_origin());
                    if let Some(pos) = origin_pos.or(response.interact_pointer_pos()) {
                        roll.selected = Some(note.id);
                        self.selected = None;
                        roll.drag = Some(NoteDrag {
                            note: note.id,
                            part: part_at(rect, pos.x),
                            grab_beat: roll.view.beat_at(pos.x, left),
                            grab_pitch: pitch_at(pos.y),
                            start: origin + note.start,
                            end: origin + note.end(),
                            pitch: note.pitch,
                        });
                    }
                }

                // Notes outside the region are hidden by a trim, so they're drawn faded.
                let inside =
                    note.end() + origin > region.start && note.start + origin < region.end();
                let fill = if inside {
                    colors.note
                } else {
                    colors.note.gamma_multiply(0.35)
                };
                let stroke = if roll.selected == Some(note.id) {
                    Stroke::new(2.0, colors.text)
                } else {
                    Stroke::new(1.0, colors.background)
                };
                on_grid.rect(rect, 2.0, fill, stroke, egui::StrokeKind::Inside);
            }

            self.update_note_drag(ui, roll, left, free, pitch_at);

            let x = roll.view.x_of(self.position_beats(), left);
            on_grid.vline(x, grid.y_range(), Stroke::new(1.5, colors.playhead));
        });
        keep_open
    }

    /// Carries on a note drag, from where it was when the drag started.
    fn update_note_drag(
        &mut self,
        ui: &Ui,
        roll: &mut PianoRoll,
        left: f32,
        free: bool,
        pitch_at: impl Fn(f32) -> i32,
    ) {
        let Some(drag) = roll.drag else {
            return;
        };
        if !ui.input(|i| i.pointer.primary_down()) {
            roll.drag = None; // let go
            return;
        }
        let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let moved = roll.view.beat_at(pos.x, left) - drag.grab_beat;
        let (region, note) = (roll.region, drag.note);
        match drag.part {
            Part::Body => {
                let start = snap(
                    &roll.view,
                    beats(drag.start) + moved,
                    f64::round,
                    free,
                    Snap::Adaptive,
                );
                let pitch = (drag.pitch as i32 + pitch_at(pos.y) - drag.grab_pitch)
                    .clamp(0, PITCHES as i32 - 1) as u8;
                self.project.move_note(region, note, start, pitch);
            }
            Part::LeftEdge => {
                let start = snap(
                    &roll.view,
                    beats(drag.start) + moved,
                    f64::round,
                    free,
                    Snap::Adaptive,
                );
                self.project.trim_note_start(region, note, start);
            }
            Part::RightEdge => {
                let end = snap(
                    &roll.view,
                    beats(drag.end) + moved,
                    f64::round,
                    free,
                    Snap::Adaptive,
                );
                self.project.trim_note_end(region, note, end);
            }
        }
    }

    /// Lets go of the keyboard key that's sounding, if any.
    fn stop_sounding(&mut self, roll: &mut PianoRoll) {
        if let Some((track, pitch)) = roll.sounding.take() {
            self.send(Command::NoteOff { track, note: pitch });
        }
    }
}
