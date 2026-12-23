//! Полоса с ползунком: таймлайн и громкость.

use std::f32::consts::PI;

use eframe::egui::{
    Color32, CornerRadius, Mesh, Painter, Rect, Sense, Shape, Ui, epaint::RectShape, pos2, vec2,
};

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

/// Блик, который бежит по заполненной части полосы. `phase` от 0.0 до 1.0 это путь слева направо,
/// `half` половина ширины блика, `strength` его непрозрачность.
pub fn shine(painter: &Painter, rect: Rect, value: f32, phase: f32, half: f32, strength: f32) {
    let width = rect.width() * value.clamp(0.0, 1.0);
    // Концы полосы скруглены, а блик прямой: туда его не пускаем.
    let inside = Rect::from_min_size(rect.min, vec2(width, rect.height()))
        .shrink2(vec2(rect.height() / 4.0, 0.0));
    if !inside.is_positive() {
        return;
    }
    // У краев блик гаснет, иначе он возникал бы из ниоткуда.
    let color = Color32::WHITE.gamma_multiply(strength * (phase * PI).sin());
    let center = inside.left() + inside.width() * phase;
    let mut mesh = Mesh::default();
    for (x, color) in [
        (center - half, Color32::TRANSPARENT),
        (center, color),
        (center + half, Color32::TRANSPARENT),
    ] {
        mesh.colored_vertex(pos2(x, inside.top()), color);
        mesh.colored_vertex(pos2(x, inside.bottom()), color);
    }
    for i in [0, 2] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 2, i + 3);
    }
    painter
        .with_clip_rect(inside.intersect(painter.clip_rect()))
        .add(Shape::mesh(mesh));
}
