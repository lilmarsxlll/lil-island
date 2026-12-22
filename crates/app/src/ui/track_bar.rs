//! Полоса с ползунком: таймлайн и громкость.

use eframe::egui::{CornerRadius, Painter, Rect, Sense, Ui, pos2, vec2};

use super::Palette;

pub struct Output {
    /// Значение под курсором, пока ползунок тянут.
    pub dragged: Option<f32>,
    /// Итоговое значение в момент отпускания или клика.
    pub released: Option<f32>,
}

pub fn show(
    ui: &Ui,
    name: &str,
    rect: Rect,
    value: f32,
    enabled: bool,
    palette: &Palette,
) -> Output {
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let response = ui.interact(
        rect.expand2(vec2(0.0, 8.0)),
        ui.scope_id().with(name),
        sense,
    );
    let under_pointer = response
        .interact_pointer_pos()
        .map(|p| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0));

    let dragged = under_pointer.filter(|_| response.dragged());
    let released = under_pointer.filter(|_| response.drag_stopped() || response.clicked());
    paint(
        ui.painter(),
        rect,
        dragged.or(released).unwrap_or(value),
        palette,
    );
    Output { dragged, released }
}

pub fn paint(painter: &Painter, rect: Rect, value: f32, palette: &Palette) {
    let radius = CornerRadius::same((rect.height() / 2.0) as u8);
    painter.rect_filled(rect, radius, palette.surface);
    let right = rect.left() + rect.width() * value.clamp(0.0, 1.0);
    let filled = Rect::from_min_max(rect.min, pos2(right, rect.bottom()));
    painter.rect_filled(filled, radius, palette.accent);
}
