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
