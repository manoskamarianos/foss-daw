//! Input fields. These use egui's own text editing and dragging (which are hard to redo
//! well), styled by the theme through `Theme::apply`.

use crate::Theme;
use egui::{DragValue, Response, TextEdit, Ui};
use std::ops::RangeInclusive;

/// A one-line text field, `width` pixels wide.
pub fn text_field(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    let height = Theme::get(ui.ctx()).sizes.control_height;
    ui.add_sized([width, height], TextEdit::singleline(text))
}

/// A number you drag or type, like a tempo. `suffix` is shown after it (e.g. " BPM").
pub fn number_field(
    ui: &mut Ui,
    value: &mut f64,
    range: RangeInclusive<f64>,
    suffix: &str,
) -> Response {
    ui.add(DragValue::new(value).range(range).speed(0.5).suffix(suffix))
}
