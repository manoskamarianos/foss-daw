//! The fonts: Geist for text and Geist Mono for numbers (meters, positions, values).
//!
//! They're built into the app, so it looks the same everywhere. Both are free under the
//! SIL Open Font License: see `assets/fonts/OFL.txt`.

use egui::{Context, FontData, FontDefinitions, FontFamily, FontId};
use std::sync::Arc;

const GEIST_REGULAR: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const GEIST_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
const GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
const MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
const MONO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/GeistMono-Medium.ttf");

/// The family for titles: Geist at weight 600.
const STRONG: &str = "Geist SemiBold";
/// The family for secondary text: Geist at weight 400.
const LIGHT: &str = "Geist Regular";
/// The family for small values: Geist Mono at weight 400.
const MONO_LIGHT: &str = "Geist Mono Regular";

/// Makes the Geist fonts the ones egui draws with. egui's own fonts stay behind them, for
/// the characters Geist doesn't have.
pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallback_text = fonts.families[&FontFamily::Proportional].clone();
    let fallback_mono = fonts.families[&FontFamily::Monospace].clone();
    for (name, bytes) in [
        ("Geist-Regular", GEIST_REGULAR),
        ("Geist-Medium", GEIST_MEDIUM),
        ("Geist-SemiBold", GEIST_SEMIBOLD),
        ("GeistMono-Regular", MONO_REGULAR),
        ("GeistMono-Medium", MONO_MEDIUM),
    ] {
        fonts
            .font_data
            .insert(name.to_string(), Arc::new(FontData::from_static(bytes)));
    }
    let family = |first: &str, fallback: &[String]| {
        std::iter::once(first.to_string())
            .chain(fallback.iter().cloned())
            .collect::<Vec<_>>()
    };
    // Body text is Geist Medium (500), as in the design.
    fonts.families.insert(
        FontFamily::Proportional,
        family("Geist-Medium", &fallback_text),
    );
    fonts.families.insert(
        FontFamily::Monospace,
        family("GeistMono-Medium", &fallback_mono),
    );
    fonts.families.insert(
        FontFamily::Name(STRONG.into()),
        family("Geist-SemiBold", &fallback_text),
    );
    fonts.families.insert(
        FontFamily::Name(LIGHT.into()),
        family("Geist-Regular", &fallback_text),
    );
    fonts.families.insert(
        FontFamily::Name(MONO_LIGHT.into()),
        family("GeistMono-Regular", &fallback_mono),
    );
    ctx.set_fonts(fonts);
}

/// Body text: Geist 500.
pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Titles: Geist 600.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

/// Secondary text: Geist 400.
pub fn light(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(LIGHT.into()))
}

/// Big numbers, like the playhead position and meter readings: Geist Mono 500.
pub fn number(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Small values, like "152ms": Geist Mono 400.
pub fn value(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MONO_LIGHT.into()))
}
