//! A dialog, as in the design's Export dialog: a raised card with a title, over the dimmed
//! window, which can't be used until the dialog closes.

use crate::{Theme, fonts};
use egui::{Color32, Context, Frame, Id, Margin, Modal, Shadow, Stroke, Ui};

/// Shows a dialog with `title`, and `content` under it. Returns what `content` returns,
/// and whether the dimmed window behind was clicked (a way to cancel).
pub fn dialog<R>(
    ctx: &Context,
    id: Id,
    title: &str,
    content: impl FnOnce(&mut Ui) -> R,
) -> (R, bool) {
    let theme = Theme::get(ctx);
    let colors = &theme.colors;
    let frame = Frame::new()
        .fill(colors.surface)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(14)
        .inner_margin(Margin::same(20))
        .shadow(Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(46),
        });
    let response = Modal::new(id)
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(60))
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.spacing_mut().item_spacing.y = 18.0;
            ui.label(
                egui::RichText::new(title)
                    .font(fonts::strong(17.0))
                    .color(colors.text),
            );
            content(ui)
        });
    let clicked_behind = response.backdrop_response.clicked();
    (response.inner, clicked_behind)
}
