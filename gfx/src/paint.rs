//! Nice shapes: rounded rectangles, gradients and soft shadows.

use macroquad::models::Vertex;
use macroquad::prelude::*;

/// (x, y, width, height) in screen pixels.
pub type Area = (f32, f32, f32, f32);

const STEPS: usize = 8;

/// Outline of a rounded rectangle, clockwise.
pub fn outline((x, y, w, h): Area, radius: f32) -> Vec<(f32, f32)> {
    let r = radius.clamp(0.0, (w.min(h) / 2.0).max(0.0));
    let corners =
        [(x + w - r, y + r, -0.25f32), (x + w - r, y + h - r, 0.0), (x + r, y + h - r, 0.25), (x + r, y + r, 0.5)];
    corners
        .iter()
        .flat_map(|&(cx, cy, from)| {
            (0..=STEPS).map(move |i| {
                let a = (from + 0.25 * i as f32 / STEPS as f32) * std::f32::consts::TAU;
                (cx + r * a.cos(), cy + r * a.sin())
            })
        })
        .collect()
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, a.a + (b.a - a.a) * t)
}

/// Lighter (`amount` > 0) or darker (< 0), with the same opacity.
pub fn shade(c: Color, amount: f32) -> Color {
    let target = if amount > 0.0 { Color::new(1.0, 1.0, 1.0, c.a) } else { Color::new(0.0, 0.0, 0.0, c.a) };
    mix(c, target, amount.abs())
}

/// Fill with a vertical gradient.
pub fn fill(area: Area, radius: f32, top: Color, bottom: Color) {
    let points = outline(area, radius);
    let color_at = |y: f32| mix(top, bottom, (y - area.1) / area.3.max(1.0));
    let vertex = |x: f32, y: f32| Vertex::new(x, y, 0.0, 0.0, 0.0, color_at(y));
    let mut vertices = vec![vertex(area.0 + area.2 / 2.0, area.1 + area.3 / 2.0)];
    vertices.extend(points.iter().map(|&(x, y)| vertex(x, y)));
    let n = points.len() as u16;
    let indices = (0..n).flat_map(|i| [0, i + 1, (i + 1) % n + 1]).collect();
    draw_mesh(&Mesh { vertices, indices, texture: None });
}

/// Border of `width` pixels inside the outline.
pub fn stroke(area: Area, radius: f32, width: f32, color: Color) {
    let outer = outline(area, radius);
    let inner_area = (area.0 + width, area.1 + width, area.2 - 2.0 * width, area.3 - 2.0 * width);
    let inner = outline(inner_area, radius - width);
    let vertices = outer.iter().chain(&inner).map(|&(x, y)| Vertex::new(x, y, 0.0, 0.0, 0.0, color)).collect();
    let n = outer.len() as u16;
    let indices = (0..n)
        .flat_map(|i| {
            let j = (i + 1) % n;
            [i, j, n + i, j, n + j, n + i]
        })
        .collect();
    draw_mesh(&Mesh { vertices, indices, texture: None });
}

/// Soft shadow below the area. `strength` from 0 to 1; `unit` = pixels per virtual unit.
pub fn shadow(area: Area, radius: f32, strength: f32, unit: f32) {
    const LAYERS: usize = 6;
    if strength <= 0.0 {
        return;
    }
    for i in 1..=LAYERS {
        let grow = i as f32 * 2.0 * unit;
        let spread = (area.0 - grow, area.1 - grow + 6.0 * unit, area.2 + 2.0 * grow, area.3 + 2.0 * grow);
        let c = Color::new(0.0, 0.0, 0.0, strength / LAYERS as f32 * 0.55);
        fill(spread, radius + grow, c, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_stays_inside_and_accepts_big_radius() {
        for r in [0.0, 12.0, 500.0] {
            let p = outline((10.0, 20.0, 100.0, 40.0), r);
            assert_eq!(p.len(), 4 * (STEPS + 1));
            assert!(p.iter().all(|&(x, y)| (9.9..=110.1).contains(&x) && (19.9..=60.1).contains(&y)), "{r}");
        }
    }
}
