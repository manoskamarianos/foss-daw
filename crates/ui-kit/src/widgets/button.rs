use crate::{Theme, anim};
use egui::{FontId, Response, Sense, Stroke, StrokeKind, Ui, vec2};

/// A push button with a text label.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    draw(ui, text, None)
}

/// A button that stays on or off. Clicking flips `on`.
pub fn toggle(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let mut response = draw(ui, text, Some(*on));
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

/// Shared by both: `on` is `None` for a plain button.
fn draw(ui: &mut Ui, text: &str, on: Option<bool>) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let font = FontId::proportional(sizes.text_size);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, colors.text);
    let padding = sizes.control_height * 0.5;
    let size = vec2(galley.size().x + padding * 2.0, sizes.control_height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    if ui.is_rect_visible(rect) {
        let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
        let lit = anim::fade(ui, response.id.with("on"), on.unwrap_or(false));
        let pressed = response.is_pointer_button_down_on();

        let mut fill = anim::mix(colors.surface, colors.surface_hover, hover);
        fill = anim::mix(fill, colors.accent, lit * 0.85);
        if pressed {
            fill = anim::mix(fill, colors.accent, 0.4);
        }
        let text_color = anim::mix(colors.text, colors.text_on_accent, lit);
        ui.painter().rect(
            rect,
            sizes.rounding,
            fill,
            Stroke::new(1.0, colors.border),
            StrokeKind::Inside,
        );
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, text_color);
    }
    response
}
