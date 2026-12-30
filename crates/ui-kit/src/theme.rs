//! The theme: every color and size the components use, in one place.
//!
//! Themes are plain data, so they can be saved to and loaded from JSON files. Users can
//! make their own by editing a copy of the default.

use egui::{Color32, Context, Id, Visuals};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Theme {
    pub colors: Colors,
    pub sizes: Sizes,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Colors {
    /// Behind everything.
    #[serde(with = "hex")]
    pub background: Color32,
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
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
}

impl Default for Theme {
    /// The built-in dark theme.
    fn default() -> Self {
        Self {
            colors: Colors {
                background: Color32::from_rgb(24, 25, 28),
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
            },
            sizes: Sizes {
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
            },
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

    /// Reads a theme from JSON. Missing or unknown fields are an error, so typos are caught.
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
