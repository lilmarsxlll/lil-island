//! Окно с ползунком размера островка.

use eframe::egui::Context;

use super::Palette;
use super::slider_window::{Output, Slider};

/// Пользователь видит числа от 20 до 50.
pub const SLIDER: Slider = Slider {
    title: "Размер островка",
    label: "Размер",
    range: 20.0..=50.0,
};
/// Какое из них означает масштаб 1.0.
const SIZE_AT_SCALE_ONE: f32 = 20.0;

/// Принимает и возвращает масштаб.
pub fn show(ctx: &Context, palette: &Palette, scale: f32) -> Output {
    let output = SLIDER.show(ctx, palette, scale * SIZE_AT_SCALE_ONE);
    Output {
        value: output.value.map(|size| size / SIZE_AT_SCALE_ONE),
        ..output
    }
}
