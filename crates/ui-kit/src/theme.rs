//! The theme: every color and size the components use, in one place.
//!
//! Themes are plain data, so they can be saved to and loaded from JSON files. Users can
//! make their own by editing a copy of the default.
//!
//! The default is the light theme from the app's design; [`Theme::dark`] is the earlier
//! dark one.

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
    /// Raised things: controls, and panels that sit on top.
    #[serde(with = "hex")]
    pub surface: Color32,
    /// Controls when hovered or pressed.
    #[serde(with = "hex")]
    pub surface_hover: Color32,
    /// Sunken areas: text fields, lanes, the inside of meters.
    #[serde(with = "hex")]
    pub well: Color32,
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
    /// Text and icons drawn on the accent color, or on the error color.
    #[serde(with = "hex")]
    pub text_on_accent: Color32,
    /// A Mute button that's on.
    #[serde(with = "hex")]
    pub mute: Color32,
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
    /// The colors tracks can have, in families of two shades: light, then dark.
    #[serde(with = "hex_list")]
    pub tracks: Vec<Color32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sizes {
    /// Space between controls.
    pub spacing: f32,
    /// Corner rounding of controls and panels.
    pub rounding: f32,
    /// Corner rounding of small things: clips, fader tracks, tags.
    pub rounding_small: f32,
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

/// The colors tracks can have: amber, teal, blue and pink, each light then dark.
fn track_colors() -> Vec<Color32> {
    [
        "#F5B547", "#F0914A", "#62D0C0", "#3FB5A8", "#8FB4FF", "#6E9BF5", "#FF98A6", "#F07B8E",
    ]
    .iter()
    .map(|hex| Color32::from_hex(hex).expect("a valid color"))
    .collect()
}

/// The design's light theme: cool greys, a dark slate accent, and Signal red for
/// recording, errors and the playhead.
impl Default for Colors {
    fn default() -> Self {
        let hex = |hex: &str| Color32::from_hex(hex).expect("a valid color");
        Self {
            background: hex("#BEC3C8"), // Canvas
            panel: hex("#CFD3D7"),      // Panel
            surface: hex("#E2E5E8"),    // Raised
            surface_hover: hex("#ECEEF0"),
            well: hex("#AEB4BA"),     // Well
            border: hex("#A2A8AF"),   // Line
            text: hex("#15181C"),     // Ink
            text_dim: hex("#3B424A"), // Muted ink
            accent: hex("#2A3037"),   // Accent
            text_on_accent: hex("#FFFFFF"),
            mute: hex("#F0B429"),  // Mute on
            error: hex("#C22F08"), // Signal
            warning: hex("#F0B429"),
            meter_low: hex("#12B02B"), // Level
            meter_mid: hex("#F0B429"),
            meter_high: hex("#C22F08"),
            grid: hex("#B3B8BD"),
            grid_bar: hex("#9CA2A9"),
            playhead: hex("#C22F08"),
            region: hex("#8FB4FF"),
            note: hex("#2A3037"),
            key_white: hex("#E2E5E8"),
            key_black: hex("#2A3037"),
            tracks: track_colors(),
        }
    }
}

impl Colors {
    /// The earlier dark theme's colors.
    pub fn dark() -> Self {
        Self {
            background: Color32::from_rgb(24, 25, 28),
            panel: Color32::from_rgb(31, 32, 36),
            surface: Color32::from_rgb(38, 40, 45),
            surface_hover: Color32::from_rgb(52, 55, 62),
            well: Color32::from_rgb(20, 21, 24),
            border: Color32::from_rgb(62, 65, 72),
            text: Color32::from_rgb(222, 224, 228),
            text_dim: Color32::from_rgb(140, 144, 152),
            accent: Color32::from_rgb(255, 150, 60),
            text_on_accent: Color32::from_rgb(20, 20, 22),
            mute: Color32::from_rgb(235, 195, 80),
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
            tracks: track_colors(),
        }
    }
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            spacing: 6.0,
            rounding: 8.0,
            rounding_small: 4.0,
            control_height: 28.0,
            knob_diameter: 44.0,
            fader_width: 38.0,
            fader_height: 160.0,
            meter_width: 6.0,
            text_size: 13.0,
            heading_size: 15.0,
            fade_time: 0.12,
            track_height: 48.0,
            track_header_width: 360.0,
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
    /// The earlier dark theme.
    pub fn dark() -> Self {
        Self {
            colors: Colors::dark(),
            sizes: Sizes::default(),
        }
    }

    /// Whether the background is light, so egui's own parts get their light look.
    pub fn is_light(&self) -> bool {
        let [r, g, b, _] = self.colors.background.to_array();
        (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) > 128.0
    }

    /// The current theme. Cheap: it's shared, not copied.
    pub fn get(ctx: &Context) -> Arc<Theme> {
        ctx.data(|data| data.get_temp::<Arc<Theme>>(theme_id()))
            .unwrap_or_default()
    }

    /// Makes this the current theme, for our components and for egui's own containers
    /// (panels, scroll bars, text fields), so they match.
    pub fn apply(self, ctx: &Context) {
        crate::fonts::install(ctx);
        let mut visuals = if self.is_light() {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        visuals.panel_fill = self.colors.background;
        visuals.window_fill = self.colors.surface;
        // Text fields, as in the design: raised, with a thin border that darkens when focused.
        visuals.extreme_bg_color = self.colors.surface;
        visuals.text_edit_bg_color = Some(self.colors.surface);
        visuals.override_text_color = Some(self.colors.text);
        visuals.selection.bg_fill = self.colors.accent.gamma_multiply(0.5);
        visuals.selection.stroke.color = self.colors.accent;
        visuals.widgets.inactive.bg_fill = self.colors.surface;
        visuals.widgets.inactive.weak_bg_fill = self.colors.surface;
        visuals.widgets.hovered.bg_fill = self.colors.surface_hover;
        visuals.widgets.hovered.weak_bg_fill = self.colors.surface_hover;
        visuals.widgets.active.bg_fill = self.colors.surface_hover;
        visuals.widgets.active.weak_bg_fill = self.colors.surface_hover;
        let radius = egui::CornerRadius::same(self.sizes.rounding as u8);
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = radius;
        }
        visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, self.colors.border);
        visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, self.colors.text_dim);
        visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, self.colors.accent);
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
            .replace("\"#2a3037\"", "\"orange\"");
        let error = Theme::from_json(&json).unwrap_err();
        assert!(error.contains("\"orange\" isn't a hex color"), "{error}");
    }

    #[test]
    fn the_dark_theme_survives_a_round_trip_too() {
        let json = Theme::dark().to_json();
        assert_eq!(Theme::from_json(&json).unwrap().to_json(), json);
    }

    #[test]
    fn the_default_is_light_and_the_dark_one_is_dark() {
        assert!(Theme::default().is_light());
        assert!(!Theme::dark().is_light());
    }

    #[test]
    fn there_are_four_track_colour_families_of_two() {
        assert_eq!(Theme::default().colors.tracks.len(), 8);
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

/// Lists of colors, as a list of hex texts.
mod hex_list {
    use egui::Color32;
    use serde::{Deserialize, Deserializer, Serializer, de::Error, ser::SerializeSeq};

    pub fn serialize<S: Serializer>(colors: &[Color32], serializer: S) -> Result<S::Ok, S::Error> {
        let mut list = serializer.serialize_seq(Some(colors.len()))?;
        for color in colors {
            let hex = color.to_hex();
            list.serialize_element(hex.strip_suffix("ff").unwrap_or(&hex))?;
        }
        list.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Color32>, D::Error> {
        Vec::<String>::deserialize(deserializer)?
            .iter()
            .map(|text| {
                Color32::from_hex(text).map_err(|_| {
                    D::Error::custom(format!("\"{text}\" isn't a hex color like \"#ff963c\""))
                })
            })
            .collect()
    }
}
