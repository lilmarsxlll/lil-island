//! Окно с размерами: весь островок и окно, которое открывается при наведении.

use eframe::egui::{Ui, ViewportBuilder};

use super::Palette;
use super::expanded::{EXPANDED_HEIGHT, EXPANDED_WIDTH};
use super::slider_window::{self, Slider};

/// Пользователь видит числа от 20 до 50.
const SCALE: Slider = Slider {
    label: "Размер",
    range: 20.0..=50.0,
};
/// Какое из них означает масштаб 1.0.
const SIZE_AT_SCALE_ONE: f32 = 20.0;

const WIDTH: Slider = Slider {
    label: "Ширина при наведении",
    range: EXPANDED_WIDTH,
};
const HEIGHT: Slider = Slider {
    label: "Высота при наведении",
    range: EXPANDED_HEIGHT,
};

#[derive(Default)]
pub struct Output {
    pub scale_changed: bool,
    pub expanded_changed: bool,
    /// Ползунок отпустили, размеры пора сохранить.
    pub released: bool,
}

pub fn window() -> ViewportBuilder {
    slider_window::window("Размер островка", 3)
}

/// Вызывать каждый кадр. Меняет масштаб и размер окна при наведении.
pub fn show(
    ui: &mut Ui,
    palette: &Palette,
    scale: &mut f32,
    [width, height]: &mut [f32; 2],
) -> Output {
    slider_window::panel(ui, palette, |ui| {
        let mut result = Output::default();
        let output = SCALE.show(ui, palette, 0, *scale * SIZE_AT_SCALE_ONE);
        if let Some(size) = output.value {
            *scale = size / SIZE_AT_SCALE_ONE;
            result.scale_changed = true;
        }
        result.released |= output.released;
        for (row, slider, value) in [(1, WIDTH, width), (2, HEIGHT, height)] {
            let output = slider.show(ui, palette, row, *value);
            if let Some(size) = output.value {
                *value = size;
                result.expanded_changed = true;
            }
            result.released |= output.released;
        }
        result
    })
}
