//! Text buttons and toggles, in the design's styles: a raised button with a thin border, a
//! dark "primary" one for the main action, and small square toggles for Mute and Solo.

use crate::{Theme, anim, fonts};
use egui::{Color32, Response, Sense, Stroke, StrokeKind, Ui, vec2};

/// A push button with a text label: raised, with a border.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    draw(ui, text, None, Style::Secondary)
}

/// The main action of a group, like "Export": filled dark.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    draw(ui, text, None, Style::Primary)
}

/// A button that stays on or off. Clicking flips `on`. On, it's filled with the accent.
pub fn toggle(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    flip(draw(ui, text, Some(*on), Style::Secondary), on)
}

/// What a small square toggle lights up as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Amber, for Mute.
    Mute,
    /// The accent, for Solo and most others.
    Accent,
    /// Red, for record arm.
    Signal,
}

/// A small square toggle with a letter, like a track's M and S, `size` pixels square: 26
/// in the mixer, 23 in track headers.
pub fn small_toggle(ui: &mut Ui, on: &mut bool, text: &str, tone: Tone, size: f32) -> Response {
    flip(
        draw(ui, text, Some(*on), Style::Small(tone, size, size)),
        on,
    )
}

/// A [`small_toggle`] `width` wide, like the mixer's M and S, which share a strip's width.
pub fn small_toggle_wide(
    ui: &mut Ui,
    on: &mut bool,
    text: &str,
    tone: Tone,
    width: f32,
    height: f32,
) -> Response {
    flip(
        draw(ui, text, Some(*on), Style::Small(tone, height, width)),
        on,
    )
}

fn flip(mut response: Response, on: &mut bool) -> Response {
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Primary,
    Secondary,
    /// A tone, a height and a width.
    Small(Tone, f32, f32),
}

/// Shared by all of them: `on` is `None` for a plain button.
fn draw(ui: &mut Ui, text: &str, on: Option<bool>, style: Style) -> Response {
    let theme = Theme::get(ui.ctx());
    let (colors, sizes) = (&theme.colors, &theme.sizes);
    let small = match style {
        Style::Small(_, height, width) => Some((height, width)),
        _ => None,
    };
    let font = if let Some((size, _)) = small {
        fonts::strong((size * 0.46).round())
    } else {
        fonts::body(sizes.text_size)
    };
    let galley = ui
        .painter()
        // No colour of its own, so the one it's drawn with below (lit, dimmed) is used.
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let size = if let Some((height, width)) = small {
        vec2((galley.size().x + 10.0).max(width), height)
    } else {
        let padding = sizes.control_height * 0.5;
        vec2(galley.size().x + padding * 2.0, sizes.control_height)
    };
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
    let lit = anim::fade(ui, response.id.with("on"), on.unwrap_or(false));
    let pressed = response.is_pointer_button_down_on();

    let (base, base_ink) = match style {
        Style::Primary => (colors.text, colors.surface_hover),
        Style::Secondary => (colors.surface, colors.text),
        Style::Small(..) => (colors.surface, colors.text_dim),
    };
    let (lit_fill, lit_ink) = match style {
        Style::Small(Tone::Mute, ..) => (colors.mute, colors.text),
        Style::Small(Tone::Signal, ..) => (colors.error, colors.text_on_accent),
        _ => (colors.accent, colors.text_on_accent),
    };
    let mut fill = match style {
        Style::Primary => anim::mix(base, colors.accent, hover),
        _ => anim::mix(base, colors.surface_hover, hover),
    };
    fill = anim::mix(fill, lit_fill, lit);
    if pressed {
        fill = anim::mix(fill, colors.well, 0.5);
    }
    let mut ink = anim::mix(base_ink, lit_ink, lit);
    // The border goes when it's lit or filled, as in the design.
    let mut border = match style {
        Style::Primary => Color32::TRANSPARENT,
        _ => colors.border.gamma_multiply(1.0 - lit),
    };
    if !ui.is_enabled() {
        fill = colors.well;
        ink = colors.text_dim;
        border = Color32::TRANSPARENT;
    }

    let rounding = if small.is_some() { 5.0 } else { sizes.rounding };
    ui.painter().rect(
        rect,
        rounding,
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, ink);
    response
}
