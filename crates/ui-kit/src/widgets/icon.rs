//! Icons, drawn as lines and shapes so they stay sharp at any size, and the buttons that
//! show them. The shapes follow the design's icons, on a 16-unit grid.

use crate::{Theme, anim};
use egui::{Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Menu,
    Browser,
    ToStart,
    Play,
    Pause,
    Record,
    Loop,
    Metronome,
    Follow,
    Keys,
    /// A plus sign, for adding.
    Plus,
    /// A waveform: an audio track.
    AudioTrack,
    /// A small keyboard: a MIDI (instrument) track.
    MidiTrack,
}

/// Draws `icon` in a square of `size` pixels centred on `center`.
pub fn paint_icon(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let scale = size / 16.0;
    let origin = center - vec2(8.0, 8.0) * scale;
    let p = |x: f32, y: f32| origin + vec2(x, y) * scale;
    let stroke = Stroke::new(1.5 * scale.max(0.8), color);
    let line = |points: &[(f32, f32)]| {
        let points: Vec<Pos2> = points.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(Shape::line(points, stroke));
    };
    let fill = |points: &[(f32, f32)]| {
        let points: Vec<Pos2> = points.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };

    match icon {
        Icon::Menu => {
            for y in [4.5, 8.0, 11.5] {
                line(&[(2.5, y), (13.5, y)]);
            }
        }
        Icon::Browser => {
            line(&[
                (2.0, 3.0),
                (14.0, 3.0),
                (14.0, 13.0),
                (2.0, 13.0),
                (2.0, 3.0),
            ]);
            line(&[(6.5, 3.0), (6.5, 13.0)]);
            for y in [5.8, 8.0, 10.2] {
                line(&[(3.8, y), (4.8, y)]);
            }
        }
        Icon::ToStart => {
            fill(&[(3.0, 3.0), (4.8, 3.0), (4.8, 13.0), (3.0, 13.0)]);
            fill(&[(13.0, 3.3), (13.0, 12.7), (5.8, 8.0)]);
        }
        Icon::Play => fill(&[(4.0, 2.5), (13.5, 8.0), (4.0, 13.5)]),
        Icon::Pause => {
            fill(&[(4.0, 3.0), (7.0, 3.0), (7.0, 13.0), (4.0, 13.0)]);
            fill(&[(9.0, 3.0), (12.0, 3.0), (12.0, 13.0), (9.0, 13.0)]);
        }
        Icon::Record => {
            painter.circle_filled(p(8.0, 8.0), 5.2 * scale, color);
        }
        Icon::Loop => {
            // Two arrows chasing each other round a rounded box.
            let mut top = vec![(3.0, 8.0), (3.0, 6.5)];
            top.extend(arc((5.5, 6.5), 2.5, 180.0, 270.0));
            top.push((13.0, 4.0));
            line(&top);
            line(&[(11.0, 2.0), (13.0, 4.0), (11.0, 6.0)]);
            let mut bottom = vec![(13.0, 8.0), (13.0, 9.5)];
            bottom.extend(arc((10.5, 9.5), 2.5, 0.0, 90.0));
            bottom.push((3.0, 12.0));
            line(&bottom);
            line(&[(5.0, 14.0), (3.0, 12.0), (5.0, 10.0)]);
        }
        Icon::Metronome => {
            line(&[
                (5.8, 2.4),
                (10.2, 2.4),
                (12.7, 13.6),
                (3.3, 13.6),
                (5.8, 2.4),
            ]);
            line(&[(4.1, 10.4), (11.9, 10.4)]);
            line(&[(8.0, 10.4), (12.7, 3.3)]);
        }
        Icon::Follow => {
            // A playhead with an arrow running ahead of it.
            line(&[(4.0, 2.5), (4.0, 13.5)]);
            line(&[(7.0, 8.0), (13.0, 8.0)]);
            line(&[(10.5, 5.5), (13.0, 8.0), (10.5, 10.5)]);
        }
        Icon::Plus => {
            line(&[(8.0, 2.7), (8.0, 13.3)]);
            line(&[(2.7, 8.0), (13.3, 8.0)]);
        }
        Icon::AudioTrack => {
            for (x, half) in [(2.0, 0.0), (5.0, 3.0), (8.0, 6.0), (11.0, 3.0), (14.0, 0.0)] {
                if half == 0.0 {
                    painter.circle_filled(p(x, 8.0), 0.8 * scale, color);
                } else {
                    line(&[(x, 8.0 - half), (x, 8.0 + half)]);
                }
            }
        }
        Icon::MidiTrack => {
            line(&[
                (2.5, 3.5),
                (13.5, 3.5),
                (13.5, 12.5),
                (2.5, 12.5),
                (2.5, 3.5),
            ]);
            line(&[(6.0, 3.5), (6.0, 8.5)]);
            line(&[(10.0, 3.5), (10.0, 8.5)]);
        }
        Icon::Keys => {
            line(&[
                (1.5, 3.5),
                (14.5, 3.5),
                (14.5, 12.5),
                (1.5, 12.5),
                (1.5, 3.5),
            ]);
            for x in [4.2, 6.7, 9.3, 11.8] {
                painter.circle_filled(p(x, 6.5), 0.9 * scale, color);
            }
            line(&[(5.0, 9.7), (11.0, 9.7)]);
        }
    }
}

/// Points along a quarter circle, from `from` to `to` degrees (0 is right, 90 down).
fn arc(center: (f32, f32), radius: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    (0..=6)
        .map(|step| {
            let angle = (from + (to - from) * step as f32 / 6.0).to_radians();
            (
                center.0 + radius * angle.cos(),
                center.1 + radius * angle.sin(),
            )
        })
        .collect()
}

/// How an icon button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    /// No fill until it's on, then the accent.
    Plain,
    /// Always filled in the text color: the one button that matters most (Play).
    Solid,
    /// Red icon; red fill when on (Record).
    Signal,
}

/// A button showing an icon.
pub fn icon_button(ui: &mut Ui, icon: Icon) -> Response {
    draw(ui, icon, None, Look::Plain, 34.0)
}

/// An icon button that stays on or off. Clicking flips `on`.
pub fn icon_toggle(ui: &mut Ui, on: &mut bool, icon: Icon) -> Response {
    flip(draw(ui, icon, Some(*on), Look::Plain, 34.0), on)
}

/// The Play button: wider, and filled, so it stands out.
pub fn play_button(ui: &mut Ui, playing: bool) -> Response {
    let icon = if playing { Icon::Pause } else { Icon::Play };
    draw(ui, icon, None, Look::Solid, 46.0)
}

/// The Record button: red.
pub fn record_toggle(ui: &mut Ui, on: &mut bool) -> Response {
    flip(draw(ui, Icon::Record, Some(*on), Look::Signal, 34.0), on)
}

fn flip(mut response: Response, on: &mut bool) -> Response {
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

fn draw(ui: &mut Ui, icon: Icon, on: Option<bool>, look: Look, width: f32) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
    let lit = anim::fade(ui, response.id.with("on"), on.unwrap_or(false));
    let hover_fill = colors.text.gamma_multiply(0.08);

    let (mut fill, mut ink) = match look {
        Look::Plain => (
            anim::mix(Color32::TRANSPARENT, hover_fill, hover),
            colors.text,
        ),
        Look::Solid => (colors.text, colors.panel),
        Look::Signal => (
            anim::mix(Color32::TRANSPARENT, hover_fill, hover),
            colors.error,
        ),
    };
    let lit_fill = if look == Look::Signal {
        colors.error
    } else {
        colors.accent
    };
    fill = anim::mix(fill, lit_fill, lit);
    ink = anim::mix(ink, colors.text_on_accent, lit);
    if response.is_pointer_button_down_on() {
        fill = anim::mix(fill, colors.accent, 0.3);
    }
    if !ui.is_enabled() {
        fill = fill.gamma_multiply(0.5);
        ink = ink.gamma_multiply(0.35);
    }
    let painter = ui.painter();
    painter.rect_filled(rect, theme.sizes.rounding, fill);
    paint_icon(painter, icon, rect.center(), 16.0, ink);
    response
}

/// A row of numbered (or short) buttons in a sunken well, one of them chosen, like the
/// screen switcher. Returns each button's response, for hints and clicks.
pub fn segmented(ui: &mut Ui, labels: &[String], chosen: usize) -> Vec<Response> {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let (item, pad, gap) = (vec2(34.0, 28.0), 3.0, 2.0);
    let count = labels.len() as f32;
    let size = vec2(
        item.x * count + gap * (count - 1.0).max(0.0) + pad * 2.0,
        item.y + pad * 2.0,
    );
    let (outer, whole) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(outer, 9.0, colors.well);

    let font = crate::fonts::body(theme.sizes.text_size);
    labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let min = pos2(
                outer.left() + pad + index as f32 * (item.x + gap),
                outer.top() + pad,
            );
            let rect = Rect::from_min_size(min, item);
            let response = ui.interact(rect, whole.id.with(index), Sense::click());
            let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
            let fill = if index == chosen {
                colors.surface
            } else {
                anim::mix(
                    Color32::TRANSPARENT,
                    colors.surface.gamma_multiply(0.5),
                    hover,
                )
            };
            ui.painter().rect_filled(rect, 6.0, fill);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                font.clone(),
                colors.text,
            );
            response
        })
        .collect()
}

/// A small raised button with an icon and a word, like the design's "+ Track".
pub fn labelled_button(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    let theme = Theme::get(ui.ctx());
    let colors = &theme.colors;
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        crate::fonts::body(12.0),
        Color32::PLACEHOLDER,
    );
    let size = vec2(7.0 + 12.0 + 5.0 + galley.size().x + 10.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hover = anim::fade(ui, response.id.with("hover"), response.hovered());
    let mut fill = anim::mix(colors.surface, colors.surface_hover, hover);
    if response.is_pointer_button_down_on() {
        fill = anim::mix(fill, colors.well, 0.5);
    }
    let painter = ui.painter();
    painter.rect(
        rect,
        7.0,
        fill,
        Stroke::new(1.0, colors.border),
        egui::StrokeKind::Inside,
    );
    paint_icon(
        painter,
        icon,
        pos2(rect.left() + 7.0 + 6.0, rect.center().y),
        12.0,
        colors.text,
    );
    let text_pos = pos2(
        rect.left() + 7.0 + 12.0 + 5.0,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(text_pos, galley, colors.text);
    response
}
