//! Окно с размерами: весь островок, он же свернутый и он же при наведении.

use eframe::egui::{Ui, ViewportBuilder};

use super::Palette;
use super::compact::{COMPACT_HEIGHT, COMPACT_WIDTH};
use super::expanded::{EXPANDED_HEIGHT, EXPANDED_WIDTH};
use super::slider_window::{self, Slider};

/// Пользователь видит числа от 20 до 50.
const SCALE: Slider = Slider {
    label: "Размер",
    range: 20.0..=50.0,
};
/// Какое из них означает масштаб 1.0.
const SIZE_AT_SCALE_ONE: f32 = 20.0;

const COMPACT: [Slider; 2] = [
    Slider {
        label: "Ширина свернутого",
        range: COMPACT_WIDTH,
    },
    Slider {
        label: "Высота свернутого",
        range: COMPACT_HEIGHT,
    },
];
const EXPANDED: [Slider; 2] = [
    Slider {
        label: "Ширина при наведении",
        range: EXPANDED_WIDTH,
    },
    Slider {
        label: "Высота при наведении",
        range: EXPANDED_HEIGHT,
    },
];

#[derive(Default)]
pub struct Output {
    pub scale_changed: bool,
    pub compact_changed: bool,
    pub expanded_changed: bool,
    /// Ползунок отпустили, размеры пора сохранить.
    pub released: bool,
}

pub fn window() -> ViewportBuilder {
    slider_window::window("Размер островка", 5)
}

/// Вызывать каждый кадр. Меняет масштаб, размер свернутого островка и окна при наведении.
pub fn show(
    ui: &mut Ui,
    palette: &Palette,
    scale: &mut f32,
    compact: &mut [f32; 2],
    expanded: &mut [f32; 2],
) -> Output {
    slider_window::panel(ui, palette, |ui| {
        let mut result = Output::default();
        let output = SCALE.show(ui, palette, 0, *scale * SIZE_AT_SCALE_ONE);
        if let Some(size) = output.value {
            *scale = size / SIZE_AT_SCALE_ONE;
            result.scale_changed = true;
        }
        result.released |= output.released;
        for (first_row, sliders, size, changed) in [
            (1, COMPACT, compact, &mut result.compact_changed),
            (3, EXPANDED, expanded, &mut result.expanded_changed),
        ] {
            for (row, (slider, value)) in (first_row..).zip(sliders.iter().zip(size)) {
                let output = slider.show(ui, palette, row, *value);
                if let Some(new) = output.value {
                    *value = new;
                    *changed = true;
                }
                result.released |= output.released;
            }
        }
        result
    })
}
