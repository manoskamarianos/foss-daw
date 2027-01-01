//! Our components. Each one draws itself with the theme's colors and sizes, so changing
//! how one looks changes it everywhere in the app.
//!
//! They return egui's `Response`, so callers check `.clicked()`, `.changed()` and so on
//! exactly as with egui's own widgets.

mod button;
mod dialog;
mod field;
mod icon;
mod knob;
mod menu;
mod meter;
mod select;
mod slider;
mod text;

pub use button::{Tone, button, primary_button, small_toggle, toggle};
pub use dialog::dialog;
pub use field::{number_field, text_field};
pub use icon::{
    Icon, icon_button, icon_toggle, labelled_button, paint_icon, play_button, record_toggle,
    segmented,
};
pub use knob::{knob, knob_sized};
pub use menu::{MENU_ROW, menu_group, menu_item, menu_rule};
pub use meter::{MeterState, cpu_meter, level_bar, meter, peak_number};
pub use select::select;
pub use slider::fader;
pub use text::{
    dim_label, error_text, heading, label, name_label, readout_cell, title_and_status, value_label,
    warning_text,
};

use egui::{Response, Ui};
use std::ops::RangeInclusive;

/// The drag behavior knobs and faders share: drag to change, hold Shift for fine changes,
/// double-click to reset to `default`. `pixels` is how far a full sweep takes.
fn drag_value(
    ui: &Ui,
    response: &mut Response,
    value: &mut f32,
    range: &RangeInclusive<f32>,
    default: f32,
    pixels: f32,
) {
    let (min, max) = (*range.start(), *range.end());
    let before = *value;
    if response.double_clicked() {
        *value = default;
    } else if response.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.1
        } else {
            1.0
        };
        // Dragging up (negative y) increases the value; so does dragging right.
        let delta = response.drag_delta();
        let moved = delta.x - delta.y;
        *value += moved / pixels * (max - min) * fine;
    }
    *value = value.clamp(min, max);
    if *value != before {
        response.mark_changed();
    }
}

/// How far `value` is from the start of `range` to its end, from 0 to 1.
fn fraction(value: f32, range: &RangeInclusive<f32>) -> f32 {
    let (min, max) = (*range.start(), *range.end());
    if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}
