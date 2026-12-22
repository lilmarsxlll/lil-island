//! Полоса с ползунком: таймлайн и громкость.

use eframe::egui::{CornerRadius, Painter, Rect, Sense, Ui, epaint::RectShape, pos2, vec2};

use super::{Palette, shadow};

pub struct Output {
    /// Мышь над ползунком или тянет его.
    pub active: bool,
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
    let hit = rect.expand2(vec2(0.0, 8.0));
    show_with_hit(ui, name, rect, hit, value, enabled, palette)
}

/// То же, но место, где ползунок отвечает на мышь, задано отдельно и не зависит от его толщины.
pub fn show_with_hit(
    ui: &Ui,
    name: &str,
    rect: Rect,
    hit: Rect,
    value: f32,
    enabled: bool,
    palette: &Palette,
) -> Output {
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let response = ui.interact(hit, ui.scope_id().with(name), sense);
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
    Output {
        active: response.hovered() || response.dragged(),
        dragged,
        released,
    }
}

pub fn paint(painter: &Painter, rect: Rect, value: f32, palette: &Palette) {
    // Лишнее скругление egui уберет сам.
    let radius = CornerRadius::same((rect.height() / 2.0).ceil() as u8);
    // Без округления до пикселей: с ним толщина менялась бы рывками.
    let fill = |rect, color| {
        painter.add(RectShape::filled(rect, radius, color).with_round_to_pixels(false));
    };
    shadow::rect(painter, rect, radius, rect.height(), rect.height() / 6.0);
    fill(rect, palette.surface);
    let right = rect.left() + rect.width() * value.clamp(0.0, 1.0);
    let filled = Rect::from_min_max(rect.min, pos2(right, rect.bottom()));
    fill(filled, palette.accent);
}
