use super::drag_value;
use crate::level::{gain_to_position, position_to_gain};
use crate::{Theme, anim};
use egui::{Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// A vertical volume fader, like a mixer channel's. `gain` is linear (1.0 is 0 dB), shown
/// on the console scale from [`crate::level`]: up to +6 dB, 0 dB about ¾ of the way up.
/// Drag to move, Shift for fine control, double-click to go back to 0 dB.
pub fn fader(ui: &mut Ui, gain: &mut f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let size = vec2(sizes.fader_width, sizes.fader_height);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    // Dragging moves along the scale, not the gain, so every part of it feels the same.
    let mut position = gain_to_position(*gain);
    drag_value(
        ui,
        &mut response,
        &mut position,
        &(0.0..=1.0),
        gain_to_position(1.0),
        sizes.fader_height,
    );
    if response.changed() {
        *gain = position_to_gain(position);
    }

    if ui.is_rect_visible(rect) {
        let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
        let painter = ui.painter();
        let y_of = |position: f32| rect.bottom() - rect.height() * position;
        let level_y = y_of(position);

        // A narrow groove, filled with the accent color up to the value.
        let groove = Rect::from_center_size(rect.center(), vec2(4.0, rect.height()));
        painter.rect_filled(groove, 2.0, colors.border);
        let filled = Rect::from_min_max(pos2(groove.left(), level_y), groove.max);
        painter.rect_filled(filled, 2.0, colors.accent);

        // A tick at 0 dB, the spot you come back to.
        let zero = y_of(gain_to_position(1.0));
        painter.hline(rect.x_range(), zero, Stroke::new(1.0, colors.text_dim));

        // The handle you grab.
        let handle =
            Rect::from_center_size(pos2(rect.center().x, level_y), vec2(rect.width(), 10.0));
        painter.rect(
            handle,
            sizes.rounding_small,
            anim::mix(colors.surface_hover, colors.text_dim, hover),
            Stroke::new(1.0, colors.border),
            StrokeKind::Inside,
        );
    }
    response
}
