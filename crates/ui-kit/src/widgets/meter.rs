//! A level meter, as in the design: two bars (left and right) in a dark housing, with a
//! dB scale beside them, 0 dB at the top. Each bar is green, then amber, then red going
//! up, and shows as much of that as its level reaches. A thin mark holds the recent peak,
//! and a number keeps the highest peak so far.

use crate::Theme;
use crate::level::{db_number, db_to_gain};
use egui::{Align2, Color32, FontId, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

/// How long the peak mark stays put before it starts to fall, in seconds.
const HOLD_SECONDS: f64 = 1.5;
/// How fast the peak mark falls once it lets go.
const FALL_DB_PER_SECOND: f32 = 20.0;
/// The bar is green below here, as in the design...
const MID_DB: f32 = -12.0;
/// ...amber up to here, and red above.
const HIGH_DB: f32 = -3.0;
/// The scale's numbered marks, in dB below 0. The first, −3, is +3 dB: room above 0 dB,
/// since tracks don't distort there; only what goes out to the speakers does.
const MARKS: [f32; 16] = [
    -3.0, 0.0, 3.0, 6.0, 9.0, 12.0, 15.0, 18.0, 21.0, 24.0, 30.0, 35.0, 40.0, 45.0, 50.0, 60.0,
];
/// The widths, left to right: numbers, gap, ticks, gap, then the housing of two bars.
const NUMBERS: f32 = 14.0;
const TICKS: f32 = 6.0;
const GAP: f32 = 3.0;
/// How far apart the scale's numbers must be to be drawn.
const NUMBER_ROOM: f32 = 11.0;

/// What a meter shows, kept between frames. Feed it the engine's readings once a frame
/// with [`MeterState::update`].
#[derive(Clone, Debug, Default)]
pub struct MeterState {
    /// Left and right.
    rms: [f32; 2],
    /// Where each side's peak mark is.
    hold: [f32; 2],
    /// When each peak mark last went up.
    held_at: [f64; 2],
    /// When `update` last ran, to know how far the marks fall.
    updated_at: f64,
    /// The highest peak since the number was last reset.
    max: f32,
}

impl MeterState {
    /// Takes in new readings, left and right: `peaks` and `rms` are linear (1.0 is 0 dB),
    /// and `now` is the time in seconds (egui's `input.time`).
    pub fn update(&mut self, peaks: [f32; 2], rms: [f32; 2], now: f64) {
        let elapsed = (now - self.updated_at).max(0.0) as f32;
        self.updated_at = now;
        self.rms = rms;
        for (side, &peak) in peaks.iter().enumerate() {
            self.max = self.max.max(peak);
            if peak >= self.hold[side] {
                self.hold[side] = peak;
                self.held_at[side] = now;
            } else if now - self.held_at[side] > HOLD_SECONDS {
                let fallen = self.hold[side] * db_to_gain(-FALL_DB_PER_SECOND * elapsed);
                self.hold[side] = fallen.max(peak);
            }
        }
    }

    /// Whether there's anything to see, so the screen needs redrawing to keep it moving.
    pub fn is_active(&self) -> bool {
        const SILENT: f32 = 1e-5; // −100 dB
        self.rms
            .iter()
            .chain(&self.hold)
            .any(|&level| level > SILENT)
    }

    /// Forgets the highest peak, as clicking the number does.
    pub fn reset_max(&mut self) {
        self.max = 0.0;
    }
}

/// How far above 0 dB the meter goes.
const OVER_DB: f32 = 3.0;

/// How far down from the top `below` dB under 0 sits, from 0 to 1: the design's scale,
/// with more room for the loud end, where mixing happens. Above 0 dB, up to +3, it goes on
/// with the spacing of the top part.
fn drop(below: f32) -> f32 {
    let d = below.max(-OVER_DB);
    let over = OVER_DB * 53.5 / 24.0;
    let percent = if d <= 24.0 {
        d * 53.5 / 24.0
    } else if d <= 30.0 {
        53.5 + (d - 24.0) * 1.5
    } else if d <= 50.0 {
        62.5 + (d - 30.0) * 1.5
    } else {
        (92.5 + (d - 50.0) * 0.75).min(100.0)
    };
    (percent + over) / (100.0 + over)
}

/// How far down from the top a linear `gain` sits.
fn drop_of(gain: f32) -> f32 {
    if gain <= 0.0 {
        1.0
    } else {
        drop(-20.0 * gain.log10())
    }
}

/// How wide a meter is, with its scale.
pub fn meter_width(ui: &Ui) -> f32 {
    let bar = Theme::get(ui.ctx()).sizes.meter_width;
    NUMBERS + GAP + TICKS + GAP + bar * 2.0 + 3.0
}

/// Draws a meter, as tall as the fader so the two stand side by side.
pub fn meter(ui: &mut Ui, state: &MeterState) -> Response {
    let height = Theme::get(ui.ctx()).sizes.fader_height;
    meter_sized(ui, state, height)
}

/// A [`meter`] `height` points tall, to stand beside a [`super::fader_sized`].
pub fn meter_sized(ui: &mut Ui, state: &MeterState, height: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let size = vec2(meter_width(ui), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    let y_at = |drop: f32| rect.top() + rect.height() * drop;

    // The scale: numbers, then long ticks at them and short ones at every dB between.
    let numbers_right = rect.left() + NUMBERS;
    let ticks = rect.left() + NUMBERS + GAP;
    let font = FontId::new(10.0, egui::FontFamily::Name("Geist Mono Regular".into()));
    // On a short meter, numbers that would touch the one above are left out (their ticks
    // stay), and so are the small ticks when they'd run together.
    let mut last_number = f32::NEG_INFINITY;
    for mark in MARKS {
        let y = y_at(drop(mark));
        painter.hline(ticks..=ticks + TICKS, y, Stroke::new(1.25, colors.text_dim));
        if y - last_number < NUMBER_ROOM {
            continue;
        }
        last_number = y;
        painter.text(
            pos2(numbers_right, y),
            Align2::RIGHT_CENTER,
            if mark < 0.0 {
                format!("+{:.0}", -mark)
            } else {
                format!("{mark:.0}")
            },
            font.clone(),
            colors.text_dim,
        );
    }
    let dense = y_at(drop(1.0)) - y_at(drop(0.0)) < 3.0;
    for db in -(OVER_DB as i32)..=60 {
        let db = db as f32;
        if !dense && !MARKS.contains(&db) {
            painter.hline(
                ticks + 3.0..=ticks + TICKS,
                y_at(drop(db)),
                Stroke::new(1.0, colors.text_dim.gamma_multiply(0.55)),
            );
        }
    }

    // The housing, then the two bars in it.
    let housing = Rect::from_x_y_ranges(ticks + TICKS + GAP..=rect.right(), rect.y_range());
    painter.rect_filled(housing, 2.0, colors.text_dim);
    // One colour zone of a bar, from `top` to `bottom` (as drops), cut to the bar.
    let zone = |top: f32, bottom: f32, color: Color32, bar: Rect| {
        let part = Rect::from_x_y_ranges(bar.x_range(), y_at(top)..=y_at(bottom)).intersect(bar);
        if part.height() > 0.0 {
            painter.rect_filled(part, 0.0, color);
        }
    };
    let (mid, high) = (drop(-MID_DB), drop(-HIGH_DB));
    for side in 0..2 {
        let left = housing.left() + 1.0 + side as f32 * (sizes.meter_width + 1.0);
        let top = y_at(drop_of(state.rms[side]));
        let bar = Rect::from_x_y_ranges(left..=left + sizes.meter_width, top..=rect.bottom());
        if bar.height() > 0.0 {
            zone(mid, 1.0, colors.meter_low, bar);
            zone(high, mid, colors.meter_mid, bar);
            zone(0.0, high, colors.meter_high, bar);
        }
        let hold = state.hold[side];
        if hold > 1e-5 {
            let at = drop_of(hold);
            let color = if at <= high {
                colors.meter_high
            } else if at <= mid {
                colors.meter_mid
            } else {
                colors.meter_low
            };
            painter.hline(
                left..=left + sizes.meter_width,
                y_at(at).max(rect.top() + 1.0),
                Stroke::new(2.0, color),
            );
        }
    }
    response
}

/// A small bar of how loud something is, like the one in a track header: the louder
/// side's level, on the meter's scale and in its colours, with no numbers.
pub fn level_bar(ui: &mut Ui, state: &MeterState, size: egui::Vec2) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, colors.well);
    let y_at = |drop: f32| rect.top() + rect.height() * drop;
    let level = state.rms[0].max(state.rms[1]);
    let top = y_at(drop_of(level));
    let (mid, high) = (drop(-MID_DB), drop(-HIGH_DB));
    for (from, to, color) in [
        (mid, 1.0, colors.meter_low),
        (high, mid, colors.meter_mid),
        (0.0, high, colors.meter_high),
    ] {
        let zone = Rect::from_x_y_ranges(rect.x_range(), y_at(from).max(top)..=y_at(to));
        if zone.height() > 0.0 {
            painter.rect_filled(zone, 0.0, color);
        }
    }
    response
}

/// The highest peak so far, in dB, red once it has gone over 0 dB. Click it to reset.
pub fn peak_number(ui: &mut Ui, state: &mut MeterState) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let color = if state.max >= 1.0 {
        colors.meter_high
    } else {
        colors.text_dim
    };
    let font = crate::fonts::value(11.0);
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
        state.update([0.8; 2], [0.3; 2], 0.0);
        state.update([0.1; 2], [0.1; 2], 1.0);
        assert_eq!(state.hold[0], 0.8, "still holding after 1 s");

        state.update([0.1; 2], [0.1; 2], 2.0);
        assert!(state.hold[0] < 0.8, "should be falling after 1.5 s");
        assert!(state.hold[0] >= 0.1, "never below the current peak");
    }

    #[test]
    fn the_scale_matches_the_design() {
        assert_eq!(drop(-3.0), 0.0, "+3 dB at the top");
        let over = 3.0 * 53.5 / 24.0;
        assert!(
            (drop(0.0) - over / (100.0 + over)).abs() < 1e-6,
            "0 dB just under it"
        );
        let at_12 = (26.75 + over) / (100.0 + over);
        assert!(
            (drop(12.0) - at_12).abs() < 1e-4,
            "amber starts about a quarter down"
        );
        assert_eq!(drop(60.0), 1.0, "-60 dB at the bottom");
        assert_eq!(drop_of(2.0), 0.0, "over +3 dB stays at the top");
        assert_eq!(drop_of(0.0), 1.0, "silence at the bottom");
    }

    #[test]
    fn the_number_keeps_the_highest_peak_until_reset() {
        let mut state = MeterState::default();
        state.update([1.2, 0.3], [0.5; 2], 0.0);
        state.update([0.1; 2], [0.1; 2], 10.0);
        assert_eq!(state.max, 1.2);

        state.reset_max();
        assert_eq!(state.max, 0.0);
    }
}
