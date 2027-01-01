//! A dropdown, as in the design's Select: a raised box showing the chosen option, with a
//! small arrow. Clicking it opens a menu of the options.

use crate::{Theme, anim, fonts};
use egui::{Align2, Color32, Popup, Response, Sense, Stroke, Ui, pos2, vec2};

/// Picks one of `options`; `chosen` is the index of the one picked. Marked changed when
/// the pick changes.
pub fn select(ui: &mut Ui, chosen: &mut usize, options: &[&str]) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let font = fonts::body(12.0);
    let widest = options
        .iter()
        .map(|option| {
            ui.painter()
                .layout_no_wrap((*option).to_owned(), font.clone(), Color32::PLACEHOLDER)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    let size = vec2(8.0 + widest + 8.0 + 10.0 + 6.0, 28.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());

    if ui.is_rect_visible(rect) {
        let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
        let painter = ui.painter();
        painter.rect(
            rect,
            7.0,
            anim::mix(colors.surface, colors.surface_hover, hover),
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );
        let text = options.get(*chosen).copied().unwrap_or("");
        painter.text(
            pos2(rect.left() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            font,
            colors.text,
        );
        // A small downward arrow.
        let c = pos2(rect.right() - 6.0 - 5.0, rect.center().y);
        painter.line(
            vec![
                c + vec2(-3.0, -1.5),
                c + vec2(0.0, 1.5),
                c + vec2(3.0, -1.5),
            ],
            Stroke::new(1.5, colors.text_dim),
        );
    }

    let mut picked = None;
    Popup::menu(&response).show(|ui| {
        ui.set_width(size.x.max(100.0));
        for (index, option) in options.iter().enumerate() {
            if super::menu_item(ui, option, None, true).clicked() {
                picked = Some(index);
                ui.close();
            }
        }
    });
    if let Some(index) = picked
        && index != *chosen
    {
        *chosen = index;
        response.mark_changed();
    }
    response
}
