//! The theme: every color and size the components use, in one place.
//!
//! Themes are plain data, so they can be saved to and loaded from JSON files. Users can
//! make their own by editing a copy of the default.

use egui::{Color32, Context, Id, Visuals};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Missing fields take their default value, so old theme files keep working when new
/// fields are added. Unknown fields are an error, so typos are caught.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub colors: Colors,
    pub sizes: Sizes,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    /// Behind everything.
    #[serde(with = "hex")]
    pub background: Color32,
    /// Behind fixed panels, like the transport bar and the browser.
    #[serde(with = "hex")]
    pub panel: Color32,
    /// Panels and controls.
    #[serde(with = "hex")]
    pub surface: Color32,
    /// Controls when hovered or pressed.
    #[serde(with = "hex")]
    pub surface_hover: Color32,
    #[serde(with = "hex")]
    pub border: Color32,
    #[serde(with = "hex")]
    pub text: Color32,
    /// Less important text, like hints and units.
    #[serde(with = "hex")]
    pub text_dim: Color32,
    /// The highlight color: active toggles, knob arcs, fader fills.
    #[serde(with = "hex")]
    pub accent: Color32,
    #[serde(with = "hex")]
    pub error: Color32,
    #[serde(with = "hex")]
    pub warning: Color32,
    /// Level meter colors, from quiet to clipping.
    #[serde(with = "hex")]
    pub meter_low: Color32,
    #[serde(with = "hex")]
    pub meter_mid: Color32,
    #[serde(with = "hex")]
    pub meter_high: Color32,
    /// Beat lines in timelines.
    #[serde(with = "hex")]
    pub grid: Color32,
    /// Bar lines in timelines: stronger than beat lines.
    #[serde(with = "hex")]
    pub grid_bar: Color32,
    /// The line showing where playback is.
    #[serde(with = "hex")]
    pub playhead: Color32,
    /// The blocks on a track's timeline.
    #[serde(with = "hex")]
    pub region: Color32,
    /// Notes in the piano roll, and in the previews inside regions.
    #[serde(with = "hex")]
    pub note: Color32,
    /// The piano roll's keyboard.
    #[serde(with = "hex")]
    pub key_white: Color32,
    #[serde(with = "hex")]
    pub key_black: Color32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sizes {
    /// Space between controls.
    pub spacing: f32,
    /// Corner rounding of controls and panels.
    pub rounding: f32,
    /// Height of buttons, fields and toggles.
    pub control_height: f32,
    pub knob_diameter: f32,
    pub fader_width: f32,
    pub fader_height: f32,
    pub meter_width: f32,
    pub text_size: f32,
    pub heading_size: f32,
    /// How long hover and press fades take, in seconds.
    pub fade_time: f32,
    /// Height of one track row in the arrange view.
    pub track_height: f32,
    /// Width of the track headers (name, knobs, buttons) left of the timeline.
    pub track_header_width: f32,
    /// Height of the bar ruler above timelines.
    pub ruler_height: f32,
    /// Starting width of the browser panel.
    pub browser_width: f32,
    /// Starting height of the piano roll panel.
    pub piano_roll_height: f32,
    /// Height of one pitch row in the piano roll.
    pub note_height: f32,
    /// Width of the piano roll's keyboard.
    pub keyboard_width: f32,
}

/// The built-in dark theme's colors.
impl Default for Colors {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(24, 25, 28),
            panel: Color32::from_rgb(31, 32, 36),
            surface: Color32::from_rgb(38, 40, 45),
            surface_hover: Color32::from_rgb(52, 55, 62),
            border: Color32::from_rgb(62, 65, 72),
            text: Color32::from_rgb(222, 224, 228),
            text_dim: Color32::from_rgb(140, 144, 152),
            accent: Color32::from_rgb(255, 150, 60),
            error: Color32::from_rgb(235, 85, 85),
            warning: Color32::from_rgb(235, 195, 80),
            meter_low: Color32::from_rgb(90, 200, 110),
            meter_mid: Color32::from_rgb(230, 200, 70),
            meter_high: Color32::from_rgb(235, 80, 70),
            grid: Color32::from_rgb(36, 38, 42),
            grid_bar: Color32::from_rgb(54, 57, 64),
            playhead: Color32::from_rgb(240, 240, 240),
            region: Color32::from_rgb(70, 110, 165),
            note: Color32::from_rgb(130, 180, 240),
            key_white: Color32::from_rgb(205, 207, 212),
            key_black: Color32::from_rgb(28, 29, 32),
        }
    }
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            spacing: 6.0,
            rounding: 4.0,
            control_height: 24.0,
            knob_diameter: 36.0,
            fader_width: 22.0,
            fader_height: 120.0,
            meter_width: 8.0,
            text_size: 13.0,
            heading_size: 18.0,
            fade_time: 0.12,
            track_height: 48.0,
            track_header_width: 300.0,
            ruler_height: 24.0,
            browser_width: 240.0,
            piano_roll_height: 320.0,
            note_height: 12.0,
            keyboard_width: 52.0,
        }
    }
}

/// Where the theme is kept in egui's memory, so every component can find it.
fn theme_id() -> Id {
    Id::unique("foss-daw-theme")
}

impl Theme {
    /// The current theme. Cheap: it's shared, not copied.
    pub fn get(ctx: &Context) -> Arc<Theme> {
        ctx.data(|data| data.get_temp::<Arc<Theme>>(theme_id()))
            .unwrap_or_default()
    }

    /// Makes this the current theme, for our components and for egui's own containers
    /// (panels, scroll bars, text fields), so they match.
    pub fn apply(self, ctx: &Context) {
        let mut visuals = Visuals::dark();
        visuals.panel_fill = self.colors.background;
        visuals.window_fill = self.colors.surface;
        visuals.extreme_bg_color = self.colors.surface; // text field backgrounds
        visuals.override_text_color = Some(self.colors.text);
        visuals.selection.bg_fill = self.colors.accent.gamma_multiply(0.5);
        visuals.selection.stroke.color = self.colors.accent;
        visuals.widgets.inactive.bg_fill = self.colors.surface;
        visuals.widgets.inactive.weak_bg_fill = self.colors.surface;
        visuals.widgets.hovered.bg_fill = self.colors.surface_hover;
        visuals.widgets.hovered.weak_bg_fill = self.colors.surface_hover;
        visuals.widgets.active.bg_fill = self.colors.surface_hover;
        visuals.widgets.active.weak_bg_fill = self.colors.surface_hover;
        ctx.set_visuals(visuals);
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = egui::vec2(self.sizes.spacing, self.sizes.spacing);
            style.spacing.interact_size.y = self.sizes.control_height;
        });

        ctx.data_mut(|data| data.insert_temp(theme_id(), Arc::new(self)));
    }

    /// The frame for fixed panels (transport bar, browser): panel color, inner spacing.
    pub fn panel_frame(&self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.colors.panel)
            .inner_margin(self.sizes.spacing * 1.5)
    }

    /// Reads a theme from JSON. Missing fields get their default; unknown fields (typos) are an error.
    pub fn from_json(json: &str) -> Result<Theme, String> {
        serde_json::from_str(json).map_err(|e| format!("not a valid theme: {e}"))
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a theme is always valid JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_theme_survives_a_round_trip_through_json() {
        let json = Theme::default().to_json();
        let back = Theme::from_json(&json).unwrap();
        assert_eq!(back.to_json(), json);
    }

    #[test]
    fn old_theme_files_without_new_fields_still_load() {
        let theme = Theme::from_json(r##"{ "colors": { "accent": "#3cb4ff" } }"##).unwrap();
        assert_eq!(theme.colors.accent, Color32::from_rgb(0x3c, 0xb4, 0xff));
        assert_eq!(theme.colors.text, Theme::default().colors.text);
    }

    #[test]
    fn misspelled_fields_are_refused() {
        let error = Theme::from_json(r##"{ "colors": { "acent": "#3cb4ff" } }"##).unwrap_err();
        assert!(error.contains("acent"), "{error}");
    }

    #[test]
    fn bad_colors_are_reported_clearly() {
        let json = Theme::default()
            .to_json()
            .replace("\"#ff963c\"", "\"orange\"");
        let error = Theme::from_json(&json).unwrap_err();
        assert!(error.contains("\"orange\" isn't a hex color"), "{error}");
    }

    #[test]
    fn components_get_the_applied_theme() {
        let ctx = Context::default();
        let mut theme = Theme::default();
        theme.colors.accent = Color32::from_rgb(1, 2, 3);
        theme.apply(&ctx);
        assert_eq!(Theme::get(&ctx).colors.accent, Color32::from_rgb(1, 2, 3));
    }
}

/// Theme files store colors as hex text, like `"#ff963c"` (or `"#ff963c80"` with
/// transparency), because that's what people know from other theme editors.
mod hex {
    use egui::Color32;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(color: &Color32, serializer: S) -> Result<S::Ok, S::Error> {
        let hex = color.to_hex(); // "#rrggbbaa"
        let short = hex.strip_suffix("ff").unwrap_or(&hex);
        serializer.serialize_str(short)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Color32, D::Error> {
        let text = String::deserialize(deserializer)?;
        Color32::from_hex(&text)
            .map_err(|_| D::Error::custom(format!("\"{text}\" isn't a hex color like \"#ff963c\"")))
    }
}
