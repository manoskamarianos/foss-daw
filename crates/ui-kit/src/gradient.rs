//! Gradients, like CSS's `linear-gradient`: colour stops along a direction, filling a
//! rounded rectangle or a circle.
//!
//! egui draws everything as triangles, and blends the colours between a triangle's
//! corners. So a gradient is a shape cut into thin strips across its direction, each
//! strip's edges coloured from the stops.

use egui::epaint::{Mesh, Shadow, Vertex, WHITE_UV};
use egui::{Color32, Painter, Pos2, Rect, pos2};

/// How wide the smoothed edge is, in pixels.
const FEATHER: f32 = 1.0;

/// A colour at a point along the gradient, from 0 (the start) to 1 (the end).
pub type Stop = (f32, Color32);

/// Which way the colours run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Top to bottom.
    Down,
    /// Left to right.
    Right,
}

/// The colour `at` a point from 0 to 1, between the stops around it. Before the first
/// stop it's the first colour, after the last the last one.
pub fn sample(stops: &[Stop], at: f32) -> Color32 {
    let Some(&(first_at, first)) = stops.first() else {
        return Color32::TRANSPARENT;
    };
    if at <= first_at {
        return first;
    }
    for pair in stops.windows(2) {
        let ((a_at, a), (b_at, b)) = (pair[0], pair[1]);
        if at <= b_at {
            let t = if b_at > a_at {
                (at - a_at) / (b_at - a_at)
            } else {
                1.0
            };
            return a.lerp_to_gamma(b, t);
        }
    }
    stops
        .last()
        .map_or(Color32::TRANSPARENT, |&(_, color)| color)
}

/// Fills `rect`, with corners rounded by `radius`, with a gradient.
pub fn rounded_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    direction: Direction,
    stops: &[Stop],
) {
    let radius = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    // How far in from the sides the shape is at a point `d` along the short way, for the
    // rounded corners.
    let inset = |d: f32, length: f32| {
        let from_end = d.min(length - d);
        if from_end >= radius {
            0.0
        } else {
            let dy = radius - from_end;
            radius - (radius * radius - dy * dy).max(0.0).sqrt()
        }
    };
    match direction {
        Direction::Down => strips(painter, rect, Direction::Down, stops, |d| {
            inset(d, rect.height())
        }),
        Direction::Right => {
            // Across the colours, the rounded corners cut the top and bottom instead.
            strips(painter, rect, Direction::Right, stops, |d| {
                inset(d, rect.width())
            })
        }
    }
}

/// Fills a circle with a gradient.
pub fn circle(painter: &Painter, center: Pos2, radius: f32, direction: Direction, stops: &[Stop]) {
    let rect = Rect::from_center_size(center, egui::Vec2::splat(radius * 2.0));
    strips(painter, rect, direction, stops, |d| {
        let off = d - radius;
        radius - (radius * radius - off * off).max(0.0).sqrt()
    });
}

/// A soft shadow under a rounded rectangle, like CSS's `box-shadow`.
pub fn shadow(painter: &Painter, rect: Rect, radius: f32, offset_y: i8, blur: u8, color: Color32) {
    let shadow = Shadow {
        offset: [0, offset_y],
        blur,
        spread: 0,
        color,
    };
    painter.add(shadow.as_shape(rect, radius as u8));
}

/// A soft shadow under a circle: a ring that fades out over `blur` pixels.
pub fn circle_shadow(painter: &Painter, center: Pos2, radius: f32, blur: f32, color: Color32) {
    const POINTS: usize = 48;
    let mut mesh = Mesh::default();
    for i in 0..POINTS {
        let angle = i as f32 / POINTS as f32 * std::f32::consts::TAU;
        let direction = egui::vec2(angle.cos(), angle.sin());
        mesh.vertices
            .push(vertex(center + direction * (radius - blur / 2.0), color));
        mesh.vertices.push(vertex(
            center + direction * (radius + blur),
            Color32::TRANSPARENT,
        ));
    }
    // The middle, so the shadow shows through anything see-through on top.
    let middle = mesh.vertices.len() as u32;
    mesh.vertices.push(vertex(center, color));
    for i in 0..POINTS as u32 {
        let (inner, outer) = (i * 2, i * 2 + 1);
        let (next_inner, next_outer) = (
            (i * 2 + 2) % (POINTS as u32 * 2),
            (i * 2 + 3) % (POINTS as u32 * 2),
        );
        mesh.add_triangle(inner, outer, next_outer);
        mesh.add_triangle(inner, next_outer, next_inner);
        mesh.add_triangle(middle, inner, next_inner);
    }
    painter.add(mesh);
}

/// Cuts `rect` into strips a pixel or so wide across `direction`, each as wide as the
/// shape is there. `inset(d)` is how far in from both sides the shape is, `d` pixels
/// along `direction` from its start.
fn strips(
    painter: &Painter,
    rect: Rect,
    direction: Direction,
    stops: &[Stop],
    inset: impl Fn(f32) -> f32,
) {
    let length = match direction {
        Direction::Down => rect.height(),
        Direction::Right => rect.width(),
    };
    if length <= 0.0 || stops.is_empty() {
        return;
    }
    // One strip per pixel, plus an edge at every stop so hard changes stay sharp.
    let mut cuts: Vec<f32> = (0..=length.ceil() as usize)
        .map(|d| (d as f32).min(length))
        .chain(stops.iter().map(|&(at, _)| at.clamp(0.0, 1.0) * length))
        .collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 0.01);

    let mut mesh = Mesh::default();
    for d in cuts {
        let color = sample(stops, d / length);
        let side = inset(d);
        // Each row: a see-through point just outside each side, then the two sides. The
        // half-pixel fade between them smooths the edge, as egui does for its own shapes.
        let (h, f) = (FEATHER / 2.0, FEATHER / 2.0);
        let row = match direction {
            Direction::Down => {
                let y = rect.top() + d;
                [
                    pos2(rect.left() + side - f, y),
                    pos2(rect.left() + side + h, y),
                    pos2(rect.right() - side - h, y),
                    pos2(rect.right() - side + f, y),
                ]
            }
            Direction::Right => {
                let x = rect.left() + d;
                [
                    pos2(x, rect.top() + side - f),
                    pos2(x, rect.top() + side + h),
                    pos2(x, rect.bottom() - side - h),
                    pos2(x, rect.bottom() - side + f),
                ]
            }
        };
        let index = mesh.vertices.len() as u32;
        let colors = [Color32::TRANSPARENT, color, color, Color32::TRANSPARENT];
        for (pos, color) in row.into_iter().zip(colors) {
            mesh.vertices.push(vertex(pos, color));
        }
        if index >= 4 {
            let last = index - 4;
            for band in 0..3 {
                let (a, b) = (last + band, last + band + 1);
                let (c, e) = (index + band, index + band + 1);
                mesh.add_triangle(a, b, c);
                mesh.add_triangle(b, e, c);
            }
        }
    }
    painter.add(mesh);
}

fn vertex(pos: Pos2, color: Color32) -> Vertex {
    Vertex {
        pos,
        uv: WHITE_UV,
        color,
    }
}

/// A colour from the design's `rgba(r, g, b, a)`.
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

/// A colour from the design's `#rrggbb`.
pub fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_blends_between_stops() {
        let stops = [(0.0, Color32::BLACK), (1.0, Color32::WHITE)];
        assert_eq!(sample(&stops, -1.0), Color32::BLACK);
        assert_eq!(sample(&stops, 2.0), Color32::WHITE);
        let middle = sample(&stops, 0.5);
        assert!(middle.r() > 100 && middle.r() < 160, "{middle:?}");
    }

    #[test]
    fn two_stops_at_the_same_place_make_a_hard_edge() {
        let stops = [
            (0.0, Color32::RED),
            (0.5, Color32::RED),
            (0.5, Color32::BLUE),
            (1.0, Color32::BLUE),
        ];
        assert_eq!(sample(&stops, 0.49), Color32::RED);
        assert_eq!(sample(&stops, 0.51), Color32::BLUE);
    }

    #[test]
    fn design_colours_read_right() {
        assert_eq!(hex(0x8C949D), Color32::from_rgb(0x8C, 0x94, 0x9D));
        assert_eq!(rgba(8, 10, 13, 0.5).a(), 128);
    }
}
