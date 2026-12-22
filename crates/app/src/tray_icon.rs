//! Картинка для трея: островок с обложкой внутри, цвет берется из настроек.

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use island_core::config::{Color, Colors};

pub const SIDE: u32 = 32;

/// RGBA без умножения на прозрачность.
pub fn draw(colors: &Colors) -> Vec<u8> {
    let Color([r, g, b, _]) = colors.accent.with_intensity(colors.accent_intensity);
    let island = Rect::from_center_size(pos2(16.0, 16.0), vec2(30.0, 16.0));
    let cover = pos2(9.0, 16.0);
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let point = pos2(x as f32 + 0.5, y as f32 + 0.5);
            // Обложка это прозрачное отверстие, так значок виден на любом фоне.
            let alpha = pill(island, point) * (1.0 - circle(cover, 4.0, point));
            rgba.extend([r, g, b, (alpha * 255.0) as u8]);
        }
    }
    rgba
}

/// Насколько точка внутри фигуры: 0.0 снаружи, 1.0 внутри, на границе плавно.
fn circle(center: Pos2, radius: f32, point: Pos2) -> f32 {
    (radius - center.distance(point) + 0.5).clamp(0.0, 1.0)
}

fn pill(rect: Rect, point: Pos2) -> f32 {
    let radius = rect.height() / 2.0;
    let axis = rect.shrink2(Vec2::splat(radius));
    circle(axis.clamp(point), radius, point)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_a_body_a_hole_and_transparent_corners() {
        let rgba = draw(&Colors {
            accent: Color([1, 2, 3, 0xff]),
            ..Colors::default()
        });
        let pixel = |x: usize, y: usize| &rgba[(y * SIDE as usize + x) * 4..][..4];
        assert_eq!(rgba.len(), (SIDE * SIDE * 4) as usize);
        assert_eq!(pixel(20, 16), [1, 2, 3, 0xff]);
        assert_eq!(pixel(8, 15)[3], 0);
        assert_eq!(pixel(0, 0)[3], 0);
    }
}
