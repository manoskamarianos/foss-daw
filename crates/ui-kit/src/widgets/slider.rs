use super::{drag_value, wheel_value};
use crate::gradient::{self, Direction, Stop, hex, rgba};
use crate::level::{db_to_gain, gain_to_position, position_to_gain};
use crate::{Theme, anim};
use egui::{Color32, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

/// The scale's long ticks, in dB, as in the design.
const MAJOR_TICKS: [f32; 10] = [
    6.0, 3.0, -3.0, -6.0, -12.0, -18.0, -24.0, -36.0, -48.0, -60.0,
];
/// ...and its short ones in between.
const MINOR_TICKS: [f32; 19] = [
    5.0, 4.0, 2.0, 1.0, -1.0, -2.0, -4.0, -5.0, -8.0, -10.0, -15.0, -21.0, -27.0, -30.0, -33.0,
    -40.0, -44.0, -52.0, -56.0,
];

/// How tall the fader's cap is.
const HANDLE_HEIGHT: f32 = 44.0;
/// How far the wheel moves the fader, along its scale, per point scrolled: a notch
/// (about 50 points) is about 1 dB near 0 dB.
const WHEEL_STEP: f32 = 0.0005;

/// The cap top to bottom, with its ridges: the design's `linear-gradient`.
const CAP: [Stop; 12] = [
    (0.0, Color32::from_rgb(0x8C, 0x94, 0x9D)),
    (0.04, Color32::from_rgb(0x66, 0x6E, 0x77)),
    (0.24, Color32::from_rgb(0x4A, 0x52, 0x5A)),
    (0.27, Color32::from_rgb(0x3C, 0x43, 0x4B)),
    (0.29, Color32::from_rgb(0x14, 0x17, 0x1B)),
    (0.36, Color32::from_rgb(0x1E, 0x23, 0x28)),
    (0.52, Color32::from_rgb(0x35, 0x3C, 0x44)),
    (0.69, Color32::from_rgb(0x59, 0x61, 0x6A)),
    (0.71, Color32::from_rgb(0x98, 0xA0, 0xA8)),
    (0.74, Color32::from_rgb(0x4A, 0x52, 0x5A)),
    (0.90, Color32::from_rgb(0x30, 0x36, 0x3D)),
    (1.0, Color32::from_rgb(0x14, 0x17, 0x1B)),
];

/// Shading across the cap, left to right, so it looks rounded at the sides.
const CAP_SIDES: [Stop; 6] = [
    (0.0, Color32::from_rgba_premultiplied(4, 5, 7, 128)),
    (0.09, Color32::from_rgba_premultiplied(26, 26, 26, 26)),
    (0.22, Color32::TRANSPARENT),
    (0.78, Color32::TRANSPARENT),
    (0.91, Color32::from_rgba_premultiplied(1, 2, 2, 46)),
    (1.0, Color32::from_rgba_premultiplied(4, 5, 7, 140)),
];

/// A vertical volume fader, like a mixer channel's. `gain` is linear (1.0 is 0 dB), shown
/// on the console scale from [`crate::level`]: up to +6 dB, 0 dB about ¾ of the way up.
/// Drag to move, Shift for fine control, double-click to go back to 0 dB.
pub fn fader(ui: &mut Ui, gain: &mut f32) -> Response {
    let height = Theme::get(ui.ctx()).sizes.fader_height;
    fader_sized(ui, gain, height)
}

/// A [`fader`] `height` points tall, for a mixer that grows with its window.
pub fn fader_sized(ui: &mut Ui, gain: &mut f32, height: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let size = vec2(sizes.fader_width, height);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    // Dragging moves along the scale, not the gain, so every part of it feels the same.
    let mut position = gain_to_position(*gain);
    drag_value(
        ui,
        &mut response,
        &mut position,
        &(0.0..=1.0),
        gain_to_position(1.0),
        height,
    );
    wheel_value(ui, &mut response, &mut position, &(0.0..=1.0), WHEEL_STEP);
    if response.changed() {
        *gain = position_to_gain(position);
    }

    if ui.is_rect_visible(rect) {
        let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
        let painter = ui.painter();
        // As in the design: the groove runs the fader's full height, like the meter beside
        // it, and the handle's middle travels all of it, so the handle sticks out at the ends.
        let handle_size = vec2(26.0 * rect.width() / 38.0, HANDLE_HEIGHT);
        let travel = rect;
        let y_of = |position: f32| travel.bottom() - travel.height() * position;
        let level_y = y_of(position);

        // Laid out as in the design, on a 38 px wide fader: the scale on the left, the
        // groove right of it, and the cap centred on the groove.
        let x = |design_x: f32| rect.left() + design_x * rect.width() / 38.0;
        let tick_y = |db: f32| y_of(gain_to_position(db_to_gain(db)));
        for db in MINOR_TICKS {
            painter.hline(
                x(9.0)..=x(16.0),
                tick_y(db),
                Stroke::new(1.0, colors.text_dim.gamma_multiply(0.55)),
            );
        }
        for db in MAJOR_TICKS {
            painter.hline(
                x(2.0)..=x(16.0),
                tick_y(db),
                Stroke::new(1.25, colors.text_dim),
            );
        }
        // 0 dB, the spot you come back to, stands out.
        painter.hline(x(2.0)..=x(18.0), tick_y(0.0), Stroke::new(2.0, colors.text));

        let groove = Rect::from_x_y_ranges(x(21.0)..=x(25.0), travel.y_range());
        painter.rect_filled(groove, 2.0, colors.text_dim);

        // The cap you grab, as in the design: brushed metal with ridges, shadows under it,
        // and a white line across the middle to read the level by.
        let handle = Rect::from_center_size(pos2(groove.center().x, level_y), handle_size);
        let radius = 4.5;
        gradient::shadow(painter, handle, radius, 7, 9, rgba(12, 16, 20, 0.38));
        gradient::shadow(painter, handle, radius, 2, 2, rgba(12, 16, 20, 0.35));
        painter.rect_filled(handle.expand(1.0), radius + 1.0, rgba(12, 16, 20, 0.55));
        gradient::rounded_rect(painter, handle, radius, Direction::Down, &CAP);
        gradient::rounded_rect(painter, handle, radius, Direction::Right, &CAP_SIDES);
        if hover > 0.0 {
            painter.rect_filled(handle, radius, Color32::WHITE.gamma_multiply(0.06 * hover));
        }
        let line = handle.x_range();
        painter.hline(line, level_y + 1.0, Stroke::new(1.0, rgba(8, 10, 13, 0.55)));
        painter.hline(line, level_y, Stroke::new(2.0, hex(0xF4F6F7)));
    }
    response
}
