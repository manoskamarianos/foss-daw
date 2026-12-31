use super::{drag_value, fraction};
use crate::{Theme, anim};
use egui::{Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::ops::RangeInclusive;

/// A vertical fader, like a mixer channel's volume. Drag to move, Shift for fine control,
/// double-click to reset to `default`.
pub fn fader(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, default: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let size = vec2(sizes.fader_width, sizes.fader_height);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    drag_value(
        ui,
        &mut response,
        value,
        &range,
        default,
        sizes.fader_height,
    );

    if ui.is_rect_visible(rect) {
        let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
        let painter = ui.painter();
        let level_y = rect.bottom() - rect.height() * fraction(*value, &range);

        // A narrow groove, filled with the accent color up to the value.
        let groove = Rect::from_center_size(rect.center(), vec2(4.0, rect.height()));
        painter.rect_filled(groove, 2.0, colors.border);
        let filled = Rect::from_min_max(pos2(groove.left(), level_y), groove.max);
        painter.rect_filled(filled, 2.0, colors.accent);

        // The handle you grab.
        let handle =
            Rect::from_center_size(pos2(rect.center().x, level_y), vec2(rect.width(), 10.0));
        painter.rect(
            handle,
            sizes.rounding,
            anim::mix(colors.surface_hover, colors.text_dim, hover),
            Stroke::new(1.0, colors.border),
            StrokeKind::Inside,
        );
    }
    response
}

/// A vertical level meter. `level` goes from 0 (silent) to 1 (full scale); above 1 is
/// clipping, shown in the theme's "high" color.
pub fn meter(ui: &mut Ui, level: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let size = vec2(sizes.meter_width, sizes.fader_height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 2.0, colors.surface);
        let shown = level.clamp(0.0, 1.0);
        let color = if level >= 1.0 {
            colors.meter_high
        } else if level >= 0.7 {
            colors.meter_mid
        } else {
            colors.meter_low
        };
        let top = rect.bottom() - rect.height() * shown;
        painter.rect_filled(
            Rect::from_min_max(pos2(rect.left(), top), rect.max),
            2.0,
            color,
        );
    }
    response
}
