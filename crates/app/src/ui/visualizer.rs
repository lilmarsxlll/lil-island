//! Визуализатор: полосы, которые прыгают под музыку. Слева басы, справа верхние частоты.

use eframe::egui::ecolor::Hsva;
use eframe::egui::{Color32, CornerRadius, Painter, Rect, epaint::RectShape, vec2};
use island_core::{BARS, Bars};

use super::{Palette, shadow};

/// Какую часть места занимает полоса, остальное промежуток до следующей.
const BAR_SHARE: f32 = 0.55;
/// Насколько цвет первой полосы сдвинут по цветовому кругу и во сколько раз он бледнее: у желтого она
/// выходит розовой.
const HUE_SHIFT: f32 = -0.14;
const SATURATION: f32 = 0.85;

/// Полосы растут от середины `rect` вверх и вниз, а в тишине превращаются в точки.
pub fn paint(painter: &Painter, rect: Rect, bars: &Bars, palette: &Palette) {
    let step = rect.width() / (BARS as f32 - 1.0 + BAR_SHARE);
    let width = step * BAR_SHARE;
    let radius = CornerRadius::same((width / 2.0).ceil() as u8);
    let [first, last] = colors(palette.accent);
    for (i, level) in bars.iter().enumerate() {
        let height = width + (rect.height() - width) * level.clamp(0.0, 1.0);
        let center = rect.left_center() + vec2(step * i as f32 + width / 2.0, 0.0);
        let bar = Rect::from_center_size(center, vec2(width, height));
        let color = first.lerp_to_gamma(last, i as f32 / (BARS as f32 - 1.0));
        shadow::rect(painter, bar, radius, width, width / 6.0);
        // Без округления до пикселей: с ним высота менялась бы рывками.
        painter.add(RectShape::filled(bar, radius, color).with_round_to_pixels(false));
    }
}

/// Цвета крайних полос.
fn colors(accent: Color32) -> [Color32; 2] {
    let mut first = Hsva::from(accent);
    first.h = (first.h + HUE_SHIFT).rem_euclid(1.0);
    first.s *= SATURATION;
    [first.into(), accent]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_bar_is_pink_for_the_usual_yellow_and_gray_stays_gray() {
        let [first, last] = colors(Color32::from_rgb(0xff, 0xcc, 0x33));
        assert!(
            first.r() > 200 && first.g() < 150 && first.b() > first.g(),
            "{first:?}"
        );
        assert_eq!(last, Color32::from_rgb(0xff, 0xcc, 0x33));
        let [first, _] = colors(Color32::from_gray(200));
        assert!(
            first.r() == first.g() && first.g() == first.b(),
            "{first:?}"
        );
    }
}
