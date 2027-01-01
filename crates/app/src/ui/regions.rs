//! Regions in the arrange view: drawing them, and editing them with the mouse.
//!
//! - Double-click an empty spot on an instrument track: a new one-bar region. Audio
//!   regions come from the browser's "Add audio".
//! - Click: select. Drag the middle: move (also onto another track of the same kind).
//! - Double-click a MIDI region: open it in the piano roll.
//! - Drag an edge: trim. Right-click: split or delete. Delete / Backspace: delete.
//! - Everything snaps to the grid you see; hold Alt to place freely.

use super::commands::Action;
use super::piano_roll::PianoRoll;
use super::{BEATS_PER_BAR, DawApp, arrange::MIN_LINE_GAP};
use crate::project::{AudioContent, PEAK_BLOCK, Region, RegionId, Snap, TICKS_PER_BEAT, Ticks};
use eframe::egui::{self, Align2, Color32, CursorIcon, Painter, Rect, Sense, Stroke, Ui};
use foss_daw_ui_kit::{Theme, TimelineView, fonts, widgets as w};

/// How close to a region's edge (in pixels) a drag trims instead of moving.
const EDGE: f32 = 6.0;

/// The clips' corners, as in the design.
const CLIP_RADIUS: f32 = 5.0;
/// The thin row along a clip's top that holds its name.
const NAME_ROW: f32 = 16.0;
/// The dark ink on clips, the same on every track colour and in every theme.
const CLIP_INK: Color32 = Color32::from_rgb(0x15, 0x18, 0x1C);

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
            self.selected_track = Some(track);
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
        if self.selected_track == Some(track) {
            painter.rect_filled(lane, 0.0, Color32::WHITE.gamma_multiply(0.24));
        }
        let track_color = {
            let index = usize::from(self.project.tracks()[track].color);
            colors.tracks[index % colors.tracks.len()]
        };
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
            if response.clicked() || response.drag_started() {
                self.select_region(region.id);
                self.selected_track = Some(track);
            }
            if response.double_clicked() && region.audio.is_none() {
                self.piano_roll = Some(PianoRoll::open(region.id, beats(region.start)));
                self.layout.reveal(super::layout::PanelKind::PianoRoll);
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
            let delete_keys = self.keymap.keys_for(Action::Delete, ui.ctx());
            response.context_menu(|ui| {
                ui.set_width(180.0);
                if w::menu_item(ui, "Split here", None, true).clicked() {
                    self.project.split_region(region.id, self.split_at);
                    ui.close();
                }
                if w::menu_item(ui, "Delete", delete_keys.as_deref(), true).clicked() {
                    self.project.delete_region(region.id);
                    ui.close();
                }
            });

            // As in the design: the track's colour, the name in a thin row along the top, and
            // the sound (or notes) under it in dark ink. Selected, it gets a dark outline.
            let selected = self.selected == Some(region.id);
            painter.rect_filled(rect, CLIP_RADIUS, track_color);
            if selected {
                painter.rect_stroke(
                    rect,
                    CLIP_RADIUS,
                    Stroke::new(2.0, colors.text),
                    egui::StrokeKind::Outside,
                );
            }
            let on_clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
            on_clip.text(
                rect.left_top() + egui::vec2(6.0, 1.0 + NAME_ROW / 2.0),
                Align2::LEFT_CENTER,
                self.region_name(&region),
                fonts::body(11.0),
                CLIP_INK,
            );
            let body = Rect::from_min_max(rect.left_top() + egui::vec2(0.0, NAME_ROW), rect.max);
            let ink = CLIP_INK.gamma_multiply(0.8);
            match self.project.audio_content(&region) {
                Some(content) => self.draw_waveform(&painter, &region, content, body, left, ink),
                None => self.draw_note_preview(&painter, region.id, body, left, ink),
            }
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
    /// Selects a region; a note selected in the piano roll is let go, so Delete is clear.
    fn select_region(&mut self, id: RegionId) {
        self.selected = Some(id);
        if let Some(roll) = &mut self.piano_roll {
            roll.selected = None;
        }
    }

    /// What a region is labelled with: its file's name for audio.
    fn region_name(&self, region: &Region) -> String {
        match self.project.audio_content(region) {
            Some(content) => std::path::Path::new(&content.path)
                .file_name()
                .map_or(content.path.clone(), |n| n.to_string_lossy().into_owned()),
            None => "Region".to_string(),
        }
    }

    /// An audio region's waveform: for each column of pixels, a line from the lowest to the
    /// highest sample under it.
    fn draw_waveform(
        &self,
        painter: &Painter,
        region: &Region,
        content: &AudioContent,
        rect: Rect,
        left: f32,
        ink: Color32,
    ) {
        let Some(span) = region.audio else {
            return;
        };
        // A little room at the bottom, as in the design.
        let inner = Rect::from_min_max(rect.min, rect.right_bottom() - egui::vec2(0.0, 3.0));
        let on_region = painter.with_clip_rect(inner.intersect(painter.clip_rect()));
        let visible = on_region.clip_rect();
        let frames_per_beat = self.project.sample_rate() as f64 * 60.0 / self.project.tempo();
        let start_beat = beats(region.start);
        let frame_at = |x: f32| {
            let beat = self.timeline.beat_at(x, left);
            (span.offset as f64 + (beat - start_beat) * frames_per_beat).max(0.0) as u64
        };
        let end = span.offset + span.length;
        let (middle, half) = (inner.center().y, inner.height() / 2.0);
        let stroke = Stroke::new(1.0, ink);
        let mut x = visible.left().floor();
        while x < visible.right() {
            let (from, to) = (frame_at(x).max(span.offset), frame_at(x + 1.0).min(end));
            if to > from {
                let (low, high) = peak(content, from, to);
                let top = middle - high.clamp(-1.0, 1.0) * half;
                let bottom = (middle - low.clamp(-1.0, 1.0) * half).max(top + 1.0);
                on_region.vline(x + 0.5, top..=bottom, stroke);
            }
            x += 1.0;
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
        ink: Color32,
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
        // Room at the top and bottom, so the highest and lowest notes show whole.
        let inner = rect.shrink2(egui::vec2(0.0, 4.0));
        let span = (high - low).max(1) as f32;
        let on_region = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        for note in notes {
            let y = inner.bottom() - (note.pitch - low) as f32 / span * inner.height();
            let x0 = self.timeline.x_of(beats(origin + note.start), left);
            let x1 = self.timeline.x_of(beats(origin + note.end()), left);
            on_region.hline(x0..=x1.max(x0 + 1.0), y, Stroke::new(3.0, ink));
        }
    }

    /// `beat` in ticks, on the arrange view's grid. See [`snap`].
    fn snap(&self, beat: f64, round: fn(f64) -> f64) -> Ticks {
        snap(
            &self.timeline,
            beat,
            round,
            self.free_placement,
            self.project.snap(),
        )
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

/// `beat` in ticks, snapped as `setting` says (`round` picks the nearest point; `floor` the
/// one to the left). Adaptive snaps to the grid `view` shows. With `free` (Alt held), or
/// with snap off, it isn't snapped.
pub(super) fn snap(
    view: &TimelineView,
    beat: f64,
    round: fn(f64) -> f64,
    free: bool,
    setting: Snap,
) -> Ticks {
    let ticks = beat * TICKS_PER_BEAT as f64;
    let step = match setting {
        _ if free => return ticks.round() as Ticks,
        Snap::Off => return ticks.round() as Ticks,
        Snap::Adaptive => grid_ticks(view),
        fixed => fixed.ticks().map_or(1.0, |t| t as f64),
    };
    (round(ticks / step) * step) as Ticks
}

/// How many ticks apart the grid lines `view` shows are.
pub(super) fn grid_ticks(view: &TimelineView) -> f64 {
    view.grid_step(MIN_LINE_GAP, BEATS_PER_BAR) * TICKS_PER_BEAT as f64
}

/// The lowest and highest sample in frames `from..to` of the audio. Long stretches use the
/// summed-up peaks, so drawing a whole song stays quick.
fn peak(content: &AudioContent, from: u64, to: u64) -> (f32, f32) {
    let fold = |(low, high): (f32, f32), (a, b): (f32, f32)| (low.min(a), high.max(b));
    if to - from >= PEAK_BLOCK as u64 {
        let blocks = from as usize / PEAK_BLOCK..(to as usize).div_ceil(PEAK_BLOCK);
        let blocks = content.peaks.get(blocks).unwrap_or(&[]);
        blocks.iter().copied().fold((0.0, 0.0), fold)
    } else {
        let samples = content
            .samples
            .get(from as usize * 2..to as usize * 2)
            .unwrap_or(&[]);
        samples.iter().map(|&s| (s, s)).fold((0.0, 0.0), fold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_follows_the_setting() {
        let view = TimelineView::default();
        let beat = 1.3; // a little past the second beat
        let at = |setting, free| snap(&view, beat, f64::round, free, setting);
        assert_eq!(at(Snap::Bar, false), 0, "nearest bar is the first");
        assert_eq!(at(Snap::Quarter, false), TICKS_PER_BEAT);
        assert_eq!(
            at(Snap::Sixteenth, false),
            TICKS_PER_BEAT + TICKS_PER_BEAT / 4
        );
        let exact = (beat * TICKS_PER_BEAT as f64).round() as Ticks;
        assert_eq!(at(Snap::Off, false), exact);
        assert_eq!(at(Snap::Bar, true), exact, "Alt places freely");
    }

    #[test]
    fn peaks_cover_short_and_long_stretches() {
        // A ramp from -1 to almost 1 over 1,000 frames.
        let samples: Vec<f32> = (0..1_000)
            .flat_map(|n| [n as f32 / 500.0 - 1.0; 2])
            .collect();
        let content = AudioContent::new("ramp.wav".into(), samples.into());

        let (low, high) = peak(&content, 500, 510); // short: from the samples
        assert!((low - 0.0).abs() < 1e-6 && (high - 0.018).abs() < 1e-6);
        let (low, high) = peak(&content, 0, 1_000); // long: from the peaks
        assert_eq!(low, -1.0);
        assert!(high > 0.99);
    }
}
