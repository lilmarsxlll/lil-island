//! Маленькое окно с одним ползунком, открывается из меню трея.

use std::ops::RangeInclusive;

use eframe::egui::{
    Align2, CentralPanel, Context, Frame, Rect, Ui, ViewportBuilder, ViewportId,
    emath::remap_clamp, pos2, vec2,
};

use super::{Palette, text, track_bar};

pub struct Slider {
    pub title: &'static str,
    pub label: &'static str,
    /// Выбирать можно только целые числа.
    pub range: RangeInclusive<f32>,
}

pub struct Output {
    /// Новое значение, если ползунок двигают.
    pub value: Option<f32>,
    /// Ползунок отпустили, значение пора сохранить.
    pub released: bool,
    pub closed: bool,
}

impl Slider {
    pub fn id(&self) -> ViewportId {
        ViewportId::from_hash_of(self.title)
    }

    /// Вызывать каждый кадр, пока окно открыто.
    pub fn show(&self, ctx: &Context, palette: &Palette, value: f32) -> Output {
        let builder = ViewportBuilder::default()
            .with_title(self.title)
            .with_inner_size([320.0, 104.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_always_on_top();
        ctx.show_viewport_immediate(self.id(), builder, |ui, _| {
            let background = Frame::NONE.fill(palette.background.to_opaque());
            let output = CentralPanel::default()
                .frame(background)
                .show(ui, |ui| self.contents(ui, palette, value))
                .inner;
            Output {
                value: output
                    .dragged
                    .or(output.released)
                    .map(|fraction| self.value_at(fraction)),
                released: output.released.is_some(),
                closed: ui.input(|input| input.viewport().close_requested()),
            }
        })
    }

    fn contents(&self, ui: &Ui, palette: &Palette, value: f32) -> track_bar::Output {
        let area = ui.max_rect().shrink2(vec2(24.0, 18.0));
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
        track_bar::show(ui, "slider", bar, self.fraction_at(value), true, palette)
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
            title: "",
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
