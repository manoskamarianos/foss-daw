use super::{drag_value, fraction};
use crate::{Theme, anim};
use egui::{Pos2, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use std::f32::consts::PI;
use std::ops::RangeInclusive;

/// Where the knob's sweep starts and how far it turns: from 7 o'clock, 300° clockwise.
const START_ANGLE: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;

/// A rotary knob. Drag up/down (or left/right) to turn, Shift for fine control,
/// double-click to reset to `default`.
pub fn knob(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, default: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let size = Vec2::splat(sizes.knob_diameter);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    drag_value(ui, &mut response, value, &range, default, 200.0);

    if ui.is_rect_visible(rect) {
        let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
        let center = rect.center();
        let radius = sizes.knob_diameter * 0.5 - 3.0;
        let painter = ui.painter();

        painter.circle_filled(
            center,
            radius,
            anim::mix(colors.surface, colors.surface_hover, hover),
        );

        // The track of the sweep, then the filled part up to the value.
        let arc_width = 3.0;
        let track = arc(center, radius, START_ANGLE, START_ANGLE + SWEEP);
        painter.line(track, Stroke::new(arc_width, colors.border));
        let end = START_ANGLE + SWEEP * fraction(*value, &range);
        painter.line(
            arc(center, radius, START_ANGLE, end),
            Stroke::new(arc_width, colors.accent),
        );

        // The pointer, from the middle toward the value.
        let pointer = vec2(end.cos(), end.sin());
        painter.line_segment(
            [
                center + pointer * radius * 0.25,
                center + pointer * radius * 0.8,
            ],
            Stroke::new(2.0, colors.text),
        );
    }
    response
}

/// Points along a circle from angle `from` to `to` (radians, clockwise on screen).
fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let steps = (((to - from).abs() * radius / 3.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            let angle = from + (to - from) * i as f32 / steps as f32;
            pos2(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            )
        })
        .collect()
}
