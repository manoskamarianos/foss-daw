//! Text, in the theme's colors and sizes.

use crate::Theme;
use egui::{Color32, Response, RichText, Ui};

fn styled(ui: &mut Ui, text: &str, color: Color32, size: f32) -> Response {
    ui.label(RichText::new(text).color(color).size(size))
}

pub fn label(ui: &mut Ui, text: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    styled(ui, text, theme.colors.text, theme.sizes.text_size)
}

/// Less important text: hints, units, secondary info.
pub fn dim_label(ui: &mut Ui, text: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    styled(ui, text, theme.colors.text_dim, theme.sizes.text_size)
}

pub fn heading(ui: &mut Ui, text: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    styled(ui, text, theme.colors.text, theme.sizes.heading_size)
}

pub fn error_text(ui: &mut Ui, text: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    styled(ui, text, theme.colors.error, theme.sizes.text_size)
}

pub fn warning_text(ui: &mut Ui, text: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    styled(ui, text, theme.colors.warning, theme.sizes.text_size)
}

/// Numbers that change while you watch (times, positions): every digit has the same
/// width, so the text doesn't jitter.
pub fn value_label(ui: &mut Ui, text: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    ui.label(
        RichText::new(text)
            .monospace()
            .color(theme.colors.text)
            .size(theme.sizes.text_size),
    )
}

/// A name in a fixed `width`, cut short with "…" when it doesn't fit (hover shows it all).
pub fn name_label(ui: &mut Ui, text: &str, width: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let rich = RichText::new(text)
        .color(theme.colors.text)
        .size(theme.sizes.text_size);
    ui.add_sized(
        [width, theme.sizes.control_height],
        egui::Label::new(rich).truncate(),
    )
}

/// A title with a smaller line under it, like the project's name and "Saved".
pub fn title_and_status(ui: &mut Ui, title: &str, status: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    let painter = ui.painter();
    let title = painter.layout_no_wrap(
        title.to_owned(),
        crate::fonts::strong(theme.sizes.text_size),
        theme.colors.text,
    );
    let status = painter.layout_no_wrap(
        status.to_owned(),
        crate::fonts::light(11.0),
        theme.colors.text_dim,
    );
    let size = egui::vec2(title.size().x.max(status.size().x), 31.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    painter.galley(
        rect.left_top() + egui::vec2(0.0, 0.0),
        title,
        theme.colors.text,
    );
    painter.galley(
        rect.left_top() + egui::vec2(0.0, 17.0),
        status,
        theme.colors.text_dim,
    );
    response
}

/// One cell of a readout: a value in small numbers, with its name under it. Drawn into
/// `rect`, after a dividing line on its left.
pub fn readout_cell(ui: &Ui, rect: egui::Rect, value: &str, name: &str) {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let painter = ui.painter();
    painter.vline(
        rect.left(),
        rect.y_range(),
        egui::Stroke::new(1.0, colors.border),
    );
    let x = rect.left() + 10.0;
    let top = rect.center().y - 15.0;
    painter.text(
        egui::pos2(x, top + 1.0),
        egui::Align2::LEFT_TOP,
        value,
        crate::fonts::value(12.0),
        colors.text,
    );
    painter.text(
        egui::pos2(x, top + 16.0),
        egui::Align2::LEFT_TOP,
        name,
        crate::fonts::light(11.0),
        colors.text_dim,
    );
}
