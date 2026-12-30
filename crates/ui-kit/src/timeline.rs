//! The view of a zoomable, scrollable timeline: which stretch of time is on screen, and
//! how big it is. Shared by every view that shows time left to right (the arrange view,
//! and later the piano roll).
//!
//! Time is in beats here, as a plain number: this file knows nothing about tempo,
//! ticks or regions.

use egui::{Rect, Ui};

/// The closest and farthest zoom, in pixels per beat.
pub const MIN_PIXELS_PER_BEAT: f32 = 2.0;
pub const MAX_PIXELS_PER_BEAT: f32 = 400.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineView {
    /// The beat at the left edge. Never below 0: nothing comes before the start.
    pub start: f64,
    pub pixels_per_beat: f32,
}

impl Default for TimelineView {
    fn default() -> Self {
        Self {
            start: 0.0,
            pixels_per_beat: 24.0,
        }
    }
}

impl TimelineView {
    /// The x position of `beat`, in a timeline whose left edge is at `left`.
    pub fn x_of(&self, beat: f64, left: f32) -> f32 {
        left + ((beat - self.start) * self.pixels_per_beat as f64) as f32
    }

    /// The beat at x position `x`.
    pub fn beat_at(&self, x: f32, left: f32) -> f64 {
        self.start + ((x - left) / self.pixels_per_beat) as f64
    }

    /// How many beats fit in `width` pixels.
    pub fn beats_in(&self, width: f32) -> f64 {
        (width / self.pixels_per_beat) as f64
    }

    /// Zooms by `factor` (above 1 zooms in), keeping the beat under `anchor_x` where it
    /// is, so the spot under the mouse stays under the mouse.
    pub fn zoom(&mut self, factor: f32, anchor_x: f32, left: f32) {
        let anchor = self.beat_at(anchor_x, left);
        self.pixels_per_beat =
            (self.pixels_per_beat * factor).clamp(MIN_PIXELS_PER_BEAT, MAX_PIXELS_PER_BEAT);
        self.start = anchor - ((anchor_x - left) / self.pixels_per_beat) as f64;
        self.start = self.start.max(0.0);
    }

    /// Moves the view by `pixels`: positive shows later time.
    pub fn scroll(&mut self, pixels: f32) {
        self.start = (self.start + (pixels / self.pixels_per_beat) as f64).max(0.0);
    }

    /// Like turning a page: if `beat` is off screen, moves the view so it's near the left
    /// edge. Returns true if the view moved.
    pub fn follow(&mut self, beat: f64, width: f32) -> bool {
        let end = self.start + self.beats_in(width);
        if beat >= self.start && beat < end {
            return false;
        }
        // A little room on the left, so you see what just played.
        self.start = (beat - self.beats_in(width) * 0.05).max(0.0);
        true
    }

    /// Applies the mouse wheel when the pointer is over `rect` (the timeline's area):
    /// Ctrl + wheel (or a pinch) zooms around the pointer, Shift + wheel (or sideways
    /// swiping) scrolls along time. Takes the sideways movement, so a scroll area around
    /// the tracks only gets the up and down. Returns true if the user scrolled along time.
    pub fn handle_input(&mut self, ui: &Ui, rect: Rect) -> bool {
        let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) else {
            return false;
        };
        if !rect.contains(pointer) {
            return false;
        }
        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0 {
            self.zoom(zoom, pointer.x, rect.left());
        }
        let sideways = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.x));
        if sideways != 0.0 {
            // Content follows the fingers: swiping left shows later time.
            self.scroll(-sideways);
            return true;
        }
        false
    }

    /// The grid for this zoom: how many beats apart lines are, picked so they're at
    /// least `min_gap` pixels apart. Steps are 1/4, 1/2, 1 beat, then whole bars
    /// doubling (1, 2, 4, 8… bars), with `beats_per_bar` beats in a bar.
    pub fn grid_step(&self, min_gap: f32, beats_per_bar: f64) -> f64 {
        let mut step = 0.25;
        while step * (self.pixels_per_beat as f64) < min_gap as f64 {
            step = if step < 1.0 {
                step * 2.0
            } else if step < beats_per_bar {
                beats_per_bar
            } else {
                step * 2.0
            };
        }
        step
    }

    /// Every multiple of `step` (in beats) visible in `width` pixels, with its x position.
    pub fn lines(&self, step: f64, left: f32, width: f32) -> impl Iterator<Item = (f64, f32)> {
        let first = (self.start / step).floor() as i64;
        let last = ((self.start + self.beats_in(width)) / step).ceil() as i64;
        (first..=last).map(move |n| {
            let beat = n as f64 * step;
            (beat, self.x_of(beat, left))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_and_beats_convert_both_ways() {
        let view = TimelineView {
            start: 8.0,
            pixels_per_beat: 10.0,
        };
        assert_eq!(view.x_of(8.0, 100.0), 100.0);
        assert_eq!(view.x_of(10.0, 100.0), 120.0);
        assert_eq!(view.beat_at(120.0, 100.0), 10.0);
    }

    #[test]
    fn zooming_keeps_the_beat_under_the_mouse_in_place() {
        let mut view = TimelineView {
            start: 4.0,
            pixels_per_beat: 10.0,
        };
        let under_mouse = view.beat_at(150.0, 100.0);
        view.zoom(2.0, 150.0, 100.0);
        assert_eq!(view.pixels_per_beat, 20.0);
        assert!((view.beat_at(150.0, 100.0) - under_mouse).abs() < 1e-9);
    }

    #[test]
    fn the_view_never_goes_before_the_start_or_past_the_zoom_limits() {
        let mut view = TimelineView::default();
        view.scroll(-1000.0);
        assert_eq!(view.start, 0.0);
        view.zoom(1000.0, 0.0, 0.0);
        assert_eq!(view.pixels_per_beat, MAX_PIXELS_PER_BEAT);
        view.zoom(0.0001, 0.0, 0.0);
        assert_eq!(view.pixels_per_beat, MIN_PIXELS_PER_BEAT);
    }

    #[test]
    fn following_turns_the_page_only_when_the_beat_is_off_screen() {
        let mut view = TimelineView {
            start: 0.0,
            pixels_per_beat: 10.0,
        };
        assert!(
            !view.follow(50.0, 1000.0),
            "beat 50 is on screen (0 to 100)"
        );
        assert!(view.follow(120.0, 1000.0));
        assert!(view.start < 120.0 && view.start > 110.0, "{}", view.start);
        assert!(
            view.follow(0.0, 1000.0),
            "going back to the start turns back"
        );
        assert_eq!(view.start, 0.0);
    }

    #[test]
    fn the_grid_gets_coarser_as_you_zoom_out() {
        let at = |pixels_per_beat| TimelineView {
            start: 0.0,
            pixels_per_beat,
        };
        assert_eq!(at(100.0).grid_step(8.0, 4.0), 0.25); // sixteenths
        assert_eq!(at(20.0).grid_step(8.0, 4.0), 0.5);
        assert_eq!(at(10.0).grid_step(8.0, 4.0), 1.0); // beats
        assert_eq!(at(4.0).grid_step(8.0, 4.0), 4.0); // bars
        assert_eq!(at(0.5).grid_step(8.0, 4.0), 16.0); // every 4 bars
    }
}
