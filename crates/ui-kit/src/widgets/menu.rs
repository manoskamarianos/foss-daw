//! Menu rows, as in the design's main menu and clip menu: a label on the left, its
//! shortcut on the right, a soft highlight under the mouse.

use crate::{Theme, anim, fonts};
use egui::{Align2, Response, Sense, Stroke, Ui, pos2, vec2};

/// How tall a menu row is.
pub const MENU_ROW: f32 = 30.0;

/// An entry that runs something. A disabled one is greyed out and can't be clicked.
pub fn menu_item(ui: &mut Ui, label: &str, shortcut: Option<&str>, enabled: bool) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), MENU_ROW), sense);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hover = anim::fade(ui, response.id.with("hover"), enabled && response.hovered());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, colors.panel.gamma_multiply(hover));
    let ink = if enabled {
        colors.text
    } else {
        colors.text_dim.gamma_multiply(0.6)
    };
    painter.text(
        pos2(rect.left() + 9.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        fonts::light(13.0),
        ink,
    );
    if let Some(shortcut) = shortcut {
        painter.text(
            pos2(rect.right() - 9.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            fonts::light(12.0),
            colors.text_dim,
        );
    }
    response
}

/// A group on the menu's left side, like "File", with an arrow to say it opens. The open
/// one is filled.
pub fn menu_group(ui: &mut Ui, label: &str, open: bool) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), MENU_ROW), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let lit = anim::fade(ui, response.id.with("open"), open);
    let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
    let fill = anim::mix(
        colors.surface.gamma_multiply(0.5 * hover),
        colors.accent,
        lit,
    );
    let ink = anim::mix(colors.text, colors.text_on_accent, lit);
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, fill);
    painter.text(
        pos2(rect.left() + 9.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        fonts::body(13.0),
        ink,
    );
    // The arrow, on the design's 10-unit grid.
    let origin = pos2(rect.right() - 9.0 - 10.0, rect.center().y - 5.0);
    let p = |x: f32, y: f32| origin + vec2(x, y);
    painter.line(
        vec![p(3.5, 2.0), p(6.5, 5.0), p(3.5, 8.0)],
        Stroke::new(1.5, ink),
    );
    response
}

/// A thin line between groups of entries.
pub fn menu_rule(ui: &mut Ui) {
    let theme = Theme::get(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover());
    ui.painter().hline(
        rect.left() + 9.0..=rect.right() - 9.0,
        rect.center().y,
        Stroke::new(1.0, theme.colors.border),
    );
}
