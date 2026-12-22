//! Мягкие тени под текстом, значками, ползунками и самим островком.

use eframe::egui::{
    Color32, CornerRadius, Painter, Rect, Vec2, emath::remap_clamp, epaint::RectShape, vec2,
};

/// Непрозрачность одного слоя тени под текстом и значками. Слои накладываются друг на друга.
const LAYER: f32 = 0.1;
/// Непрозрачность тени под обложкой, ползунками и островком.
const RECT: f32 = 0.5;

/// egui размывает только прямоугольники, поэтому тень фигуры собрана из ее бледных копий вокруг.
/// `size` это размер шрифта или сторона значка, `paint` рисует фигуру черным с этим сдвигом.
///
/// `color` это цвет самой фигуры. Под темной тени нет: она слилась бы с фигурой и смазала ее.
pub fn under(painter: &Painter, color: Color32, size: f32, paint: impl Fn(&Painter, Vec2)) {
    let strength = remap_clamp(color.intensity(), 0.4..=0.6, 0.0..=1.0);
    if strength == 0.0 {
        return;
    }
    let mut painter = painter.clone();
    painter.multiply_opacity(LAYER * strength);
    let down = vec2(0.0, size * 0.05);
    for (count, radius) in [(6_u8, 0.05), (10, 0.12)] {
        for index in 0..count {
            let angle = std::f32::consts::TAU * f32::from(index) / f32::from(count);
            paint(&painter, down + Vec2::angled(angle) * size * radius);
        }
    }
}

/// Тень прямоугольника выходит за его край на половину `blur` и на `down` вниз.
pub fn rect(painter: &Painter, rect: Rect, radius: CornerRadius, blur: f32, down: f32) {
    painter.add(
        RectShape::filled(
            rect.translate(vec2(0.0, down)),
            radius,
            Color32::BLACK.gamma_multiply(RECT),
        )
        .with_blur_width(blur)
        .with_round_to_pixels(false),
    );
}
