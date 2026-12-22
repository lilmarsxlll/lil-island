//! Окно с ползунком размера островка, открывается из меню трея.

use std::ops::RangeInclusive;

use eframe::egui::{
    Align2, CentralPanel, Context, Frame, Rect, Ui, ViewportBuilder, ViewportId,
    emath::remap_clamp, pos2, vec2,
};

use super::{Palette, text, track_bar};

/// Что видит пользователь. 20 это масштаб 1.0.
const SIZES: RangeInclusive<f32> = 20.0..=50.0;
const SIZE_AT_SCALE_ONE: f32 = 20.0;

pub struct Output {
    /// Новый масштаб, если ползунок двигают.
    pub scale: Option<f32>,
    /// Ползунок отпустили, масштаб пора сохранить.
    pub released: bool,
    pub closed: bool,
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("size")
}

/// Вызывать каждый кадр, пока окно открыто.
pub fn show(ctx: &Context, palette: &Palette, scale: f32) -> Output {
    let builder = ViewportBuilder::default()
        .with_title("Размер островка")
        .with_inner_size([320.0, 104.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_always_on_top();
    ctx.show_viewport_immediate(id(), builder, |ui, _| {
        let background = Frame::NONE.fill(palette.background.to_opaque());
        let output = CentralPanel::default()
            .frame(background)
            .show(ui, |ui| slider(ui, palette, scale))
            .inner;
        Output {
            scale: output.dragged.or(output.released).map(scale_at),
            released: output.released.is_some(),
            closed: ui.input(|input| input.viewport().close_requested()),
        }
    })
}

fn slider(ui: &Ui, palette: &Palette, scale: f32) -> track_bar::Output {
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
    let size = (scale * SIZE_AT_SCALE_ONE).round();
    let (left, right) = (area.left(), area.right());
    let top = area.top() + 8.0;
    label(left, top, Align2::LEFT_CENTER, "Размер", 15.0, palette.text);
    label(
        right,
        top,
        Align2::RIGHT_CENTER,
        &size.to_string(),
        15.0,
        palette.accent,
    );
    let bar = Rect::from_center_size(area.center(), vec2(area.width(), 8.0));
    let bottom = area.bottom() - 6.0;
    let (min, max) = (SIZES.start().to_string(), SIZES.end().to_string());
    let muted = palette.text_muted;
    label(left, bottom, Align2::LEFT_CENTER, &min, 12.0, muted);
    label(right, bottom, Align2::RIGHT_CENTER, &max, 12.0, muted);
    track_bar::show(ui, "size", bar, fraction_at(scale), true, palette)
}

/// Положение ползунка от 0.0 до 1.0. В файле может стоять масштаб и за пределами ползунка.
fn fraction_at(scale: f32) -> f32 {
    remap_clamp(scale * SIZE_AT_SCALE_ONE, SIZES, 0.0..=1.0)
}

/// Масштаб для положения ползунка, размер округляется до целого.
fn scale_at(fraction: f32) -> f32 {
    remap_clamp(fraction, 0.0..=1.0, SIZES).round() / SIZE_AT_SCALE_ONE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_covers_scales_from_one_to_two_and_a_half() {
        assert_eq!([0.0, 0.5, 1.0].map(scale_at), [1.0, 1.75, 2.5]);
        assert_eq!([1.0, 1.75, 2.5].map(fraction_at), [0.0, 0.5, 1.0]);
        // Такое можно вписать в файл руками.
        assert_eq!([0.5, 4.0].map(fraction_at), [0.0, 1.0]);
    }
}
