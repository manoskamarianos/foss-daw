use super::{drag_value, fraction, wheel_value};
use crate::gradient::{self, Direction, Stop, hex, rgba};
use crate::{Theme, anim};
use egui::{Color32, Response, Sense, Stroke, Ui, Vec2, vec2};
use std::ops::RangeInclusive;

/// The knob turns from −135° to +135°, 0° being straight up.
const SWEEP_DEGREES: f32 = 270.0;
/// Tick marks round the edge, lit up to the value.
const TICKS: usize = 10;
/// The cap's rim, top to bottom: the design's `linear-gradient`.
const CAP: [Stop; 5] = [
    (0.0, Color32::from_rgb(0x8C, 0x94, 0x9D)),
    (0.14, Color32::from_rgb(0x59, 0x61, 0x6A)),
    (0.45, Color32::from_rgb(0x3C, 0x43, 0x4B)),
    (0.80, Color32::from_rgb(0x23, 0x28, 0x2E)),
    (1.0, Color32::from_rgb(0x14, 0x17, 0x1B)),
];

/// A rotary knob, drawn like the design's: a dark cap with a white pointer, and tick marks
/// round it lit up to the value. A knob whose default is the middle of its range (like pan
/// or width) lights from the middle. Drag up/down (or left/right) to turn, Shift for fine control,
/// double-click to reset to `default`.
pub fn knob(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, default: f32) -> Response {
    let diameter = Theme::get(ui.ctx()).sizes.knob_diameter;
    knob_sized(ui, value, range, default, diameter)
}

/// A [`knob`] `diameter` pixels across, like the small ones in track headers.
pub fn knob_sized(
    ui: &mut Ui,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default: f32,
    diameter: f32,
) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let size = Vec2::splat(diameter);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    drag_value(ui, &mut response, value, &range, default, 200.0);
    // A notch of the wheel (about 50 points) turns it a fortieth of the way.
    wheel_value(ui, &mut response, value, &range, 0.0005);
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
    let center = rect.center();
    // The design's knob is drawn on a 44-unit square.
    let unit = diameter / 44.0;
    let painter = ui.painter();

    // Which part of the sweep is lit: from the start, or from the middle when that's where
    // the knob rests.
    let at = fraction(*value, &range);
    let (from, to) = if (fraction(default, &range) - 0.5).abs() < 1e-4 {
        (at.min(0.5), at.max(0.5))
    } else {
        (0.0, at)
    };
    for tick in 0..=TICKS {
        let f = tick as f32 / TICKS as f32;
        let lit = f >= from - 1e-4 && f <= to + 1e-4;
        let direction = pointing(f);
        let (color, width) = if lit {
            (colors.text, 2.0)
        } else {
            (colors.text_dim.gamma_multiply(0.4), 1.5)
        };
        painter.line_segment(
            [
                center + direction * 18.5 * unit,
                center + direction * 21.0 * unit,
            ],
            Stroke::new(width * unit.max(0.7), color),
        );
    }

    // The cap, as in the design: a metal rim lit from above, over a soft shadow, with a
    // flat middle.
    let rim = 15.4 * unit;
    gradient::circle_shadow(
        painter,
        center + vec2(0.0, 2.0 * unit),
        rim,
        3.0 * unit,
        rgba(12, 16, 20, 0.4),
    );
    gradient::circle(painter, center, rim, Direction::Down, &CAP);
    painter.circle_stroke(center, rim + 0.5, Stroke::new(1.0, rgba(12, 16, 20, 0.55)));
    let middle = hex(0x353C44);
    painter.circle_filled(
        center,
        11.9 * unit,
        anim::mix(middle, hex(0x4A525A), 0.5 * hover),
    );

    let direction = pointing(at);
    painter.line_segment(
        [
            center + direction * 5.0 * unit,
            center + direction * 13.5 * unit,
        ],
        Stroke::new(2.5 * unit.max(0.7), hex(0xF4F6F7)),
    );
    response
}

/// The direction the knob points at `fraction` of its sweep, on screen (y down).
fn pointing(fraction: f32) -> Vec2 {
    let angle = (-SWEEP_DEGREES / 2.0 + fraction * SWEEP_DEGREES).to_radians();
    vec2(angle.sin(), -angle.cos())
}
