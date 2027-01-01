//! A level meter: a filled bar for the RMS (how loud it sounds), a mark for the recent
//! peak, and a number for the highest peak so far.

use crate::Theme;
use crate::level::{db_number, db_to_gain, gain_to_position};
use egui::{FontId, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

/// How long the peak mark stays put before it starts to fall, in seconds.
const HOLD_SECONDS: f64 = 1.5;
/// How fast the peak mark falls once it lets go.
const FALL_DB_PER_SECOND: f32 = 20.0;
/// From here up the bar turns the theme's "mid" color: close to the top.
const MID_DB: f32 = -6.0;

/// What a meter shows, kept between frames. Feed it the engine's readings once a frame
/// with [`MeterState::update`].
#[derive(Clone, Debug, Default)]
pub struct MeterState {
    rms: f32,
    /// Where the peak mark is.
    hold: f32,
    /// When the peak mark last went up.
    held_at: f64,
    /// When `update` last ran, to know how far the mark falls.
    updated_at: f64,
    /// The highest peak since the number was last reset.
    max: f32,
}

impl MeterState {
    /// Takes in new readings: `peak` and `rms` are linear (1.0 is 0 dB), and `now` is the
    /// time in seconds (egui's `input.time`).
    pub fn update(&mut self, peak: f32, rms: f32, now: f64) {
        let elapsed = (now - self.updated_at).max(0.0) as f32;
        self.updated_at = now;
        self.rms = rms;
        self.max = self.max.max(peak);
        if peak >= self.hold {
            self.hold = peak;
            self.held_at = now;
        } else if now - self.held_at > HOLD_SECONDS {
            let fallen = self.hold * db_to_gain(-FALL_DB_PER_SECOND * elapsed);
            self.hold = fallen.max(peak);
        }
    }

    /// Whether there's anything to see, so the screen needs redrawing to keep it moving.
    pub fn is_active(&self) -> bool {
        const SILENT: f32 = 1e-5; // −100 dB
        self.rms > SILENT || self.hold > SILENT
    }

    /// Forgets the highest peak, as clicking the number does.
    pub fn reset_max(&mut self) {
        self.max = 0.0;
    }
}

/// Draws a meter. Its height is the fader's, so the two line up side by side, and it uses
/// the same scale: 0 dB on the meter sits level with 0 dB on the fader.
pub fn meter(ui: &mut Ui, state: &MeterState) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let size = vec2(sizes.meter_width, sizes.fader_height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let y_of = |gain: f32| rect.bottom() - rect.height() * gain_to_position(gain);
        painter.rect_filled(rect, 2.0, colors.surface);

        let color = |gain: f32| {
            if gain >= 1.0 {
                colors.meter_high
            } else if gain >= db_to_gain(MID_DB) {
                colors.meter_mid
            } else {
                colors.meter_low
            }
        };
        let bar = Rect::from_min_max(pos2(rect.left(), y_of(state.rms)), rect.max);
        painter.rect_filled(bar, 2.0, color(state.rms));

        // 0 dB, for reference.
        painter.hline(rect.x_range(), y_of(1.0), Stroke::new(1.0, colors.border));
        if state.hold > 0.0 {
            painter.hline(
                rect.x_range(),
                y_of(state.hold),
                Stroke::new(2.0, color(state.hold.max(db_to_gain(MID_DB)))),
            );
        }
    }
    response
}

/// The highest peak so far, in dB, red once it has gone over 0 dB. Click it to reset.
pub fn peak_number(ui: &mut Ui, state: &mut MeterState) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let color = if state.max >= 1.0 {
        colors.meter_high
    } else {
        colors.text_dim
    };
    let font = FontId::monospace(sizes.text_size * 0.85);
    let galley = ui
        .painter()
        .layout_no_wrap(db_number(state.max), font, color);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    ui.painter().galley(rect.min, galley, color);

    if response.clicked() {
        state.reset_max();
    }
    response.on_hover_text("Highest peak. Click to reset")
}

/// A small "CPU" bar: how busy the audio engine is, `load` from 0 to 1. It turns red near
/// the top, where sound starts to break up.
pub fn cpu_meter(ui: &mut Ui, load: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let label =
        ui.painter()
            .layout_no_wrap("CPU".to_owned(), crate::fonts::body(12.0), colors.text_dim);
    let bar = egui::vec2(44.0, 5.0);
    let size = egui::vec2(label.size().x + 7.0 + bar.x, label.size().y.max(bar.y));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    let text_top = rect.center().y - label.size().y / 2.0;
    painter.galley(egui::pos2(rect.left(), text_top), label, colors.text_dim);
    let track = egui::Rect::from_min_size(
        egui::pos2(rect.right() - bar.x, rect.center().y - bar.y / 2.0),
        bar,
    );
    painter.rect_filled(track, 3.0, colors.well);
    let fill = if load > 0.8 {
        colors.error
    } else {
        colors.text_dim
    };
    let mut used = track;
    used.set_width(bar.x * load.clamp(0.0, 1.0));
    painter.rect_filled(used, 3.0, fill);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_peak_mark_holds_then_falls() {
        let mut state = MeterState::default();
        state.update(0.8, 0.3, 0.0);
        state.update(0.1, 0.1, 1.0);
        assert_eq!(state.hold, 0.8, "still holding after 1 s");

        state.update(0.1, 0.1, 2.0);
        assert!(state.hold < 0.8, "should be falling after 1.5 s");
        assert!(state.hold >= 0.1, "never below the current peak");
    }

    #[test]
    fn the_number_keeps_the_highest_peak_until_reset() {
        let mut state = MeterState::default();
        state.update(1.2, 0.5, 0.0);
        state.update(0.1, 0.1, 10.0);
        assert_eq!(state.max, 1.2);

        state.reset_max();
        assert_eq!(state.max, 0.0);
    }
}
