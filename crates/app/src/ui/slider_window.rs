//! Маленькое окно с ползунками, открывается из меню трея.

use std::ops::RangeInclusive;

use eframe::egui::{
    Align2, CentralPanel, Frame, Rect, Ui, ViewportBuilder, emath::remap_clamp, pos2, vec2,
};

use super::{Palette, text, track_bar};

pub struct Slider {
    pub label: &'static str,
    /// Выбирать можно только целые числа.
    pub range: RangeInclusive<f32>,
}

const WIDTH: f32 = 320.0;
const PADDING: f32 = 18.0;
/// Высота одного ползунка с подписями.
const ROW: f32 = 68.0;
const GAP: f32 = 20.0;

/// Окно, в котором помещается столько ползунков.
pub fn window(title: &str, rows: u8) -> ViewportBuilder {
    let rows = f32::from(rows);
    let height = 2.0 * PADDING + rows * ROW + (rows - 1.0) * GAP;
    ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([WIDTH, height])
}

/// Рисует фон окна и содержимое поверх него.
pub fn panel<R>(ui: &mut Ui, palette: &Palette, contents: impl FnOnce(&Ui) -> R) -> R {
    CentralPanel::default()
        .frame(Frame::NONE.fill(palette.background.to_opaque()))
        .show(ui, |ui| contents(ui))
        .inner
}

pub struct Output {
    /// Новое значение, если ползунок двигают.
    pub value: Option<f32>,
    /// Ползунок отпустили, значение пора сохранить.
    pub released: bool,
}

impl Slider {
    /// Вызывать каждый кадр. `row` это номер ползунка в окне сверху вниз.
    pub fn show(&self, ui: &Ui, palette: &Palette, row: u8, value: f32) -> Output {
        let area = ui.max_rect().shrink2(vec2(24.0, PADDING));
        let top = area.top() + f32::from(row) * (ROW + GAP);
        let area = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), ROW));
        let output = self.contents(ui, palette, area, value);
        Output {
            value: output
                .dragged
                .or(output.released)
                .map(|fraction| self.value_at(fraction)),
            released: output.released.is_some(),
        }
    }

    fn contents(&self, ui: &Ui, palette: &Palette, area: Rect, value: f32) -> track_bar::Output {
        let label = |x, y, anchor, value: &str, size, color| {
            text(
                ui.painter(),
                pos2(x, y),
                anchor,
                value,
                size,
                color,
                area.width(),
            );
        };
        let (left, right) = (area.left(), area.right());
        let top = area.top() + 8.0;
        let number = value.round().to_string();
        let (from, to) = (Align2::LEFT_CENTER, Align2::RIGHT_CENTER);
        label(left, top, from, self.label, 15.0, palette.text);
        label(right, top, to, &number, 15.0, palette.accent);
        let bar = Rect::from_center_size(area.center(), vec2(area.width(), 8.0));
        let bottom = area.bottom() - 6.0;
        let (min, max) = (self.range.start().to_string(), self.range.end().to_string());
        label(left, bottom, from, &min, 12.0, palette.text_muted);
        label(right, bottom, to, &max, 12.0, palette.text_muted);
        let fraction = self.fraction_at(value);
        track_bar::show(ui, self.label, bar, fraction, true, palette)
    }

    /// Положение ползунка от 0.0 до 1.0. В файле может стоять значение и за его пределами.
    fn fraction_at(&self, value: f32) -> f32 {
        remap_clamp(value, self.range.clone(), 0.0..=1.0)
    }

    fn value_at(&self, fraction: f32) -> f32 {
        remap_clamp(fraction, 0.0..=1.0, self.range.clone()).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_gives_whole_numbers_and_stays_in_range() {
        let slider = Slider {
            label: "",
            range: 20.0..=50.0,
        };
        assert_eq!(
            [0.0, 0.49, 1.0].map(|f| slider.value_at(f)),
            [20.0, 35.0, 50.0]
        );
        assert_eq!(
            [10.0, 20.0, 35.0, 80.0].map(|v| slider.fraction_at(v)),
            [0.0, 0.0, 0.5, 1.0]
        );
    }
}
