//! Small animation helpers. egui redraws every frame something changes, so an animation
//! is just a value that moves a bit each frame, and drawing with it.

use crate::Theme;
use egui::{Color32, Id, Ui};

/// A smooth 0 → 1 (and back) as `on` switches, taking the theme's fade time.
/// Use it for hover glows, presses and toggles.
pub fn fade(ui: &Ui, id: Id, on: bool) -> f32 {
    let time = Theme::get(ui.ctx()).sizes.fade_time;
    ui.ctx()
        .animate_bool_with_time_and_easing(id, on, time, ease_out_cubic)
}

/// Starts fast and slows down at the end: feels responsive.
pub fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The color `t` of the way from `a` to `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_starts_at_0_and_ends_at_1() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(
            ease_out_cubic(0.5) > 0.5,
            "ease-out is past halfway at half time"
        );
    }
}
