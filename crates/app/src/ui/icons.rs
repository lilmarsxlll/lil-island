//! Иконки, нарисованные фигурами: не зависят от шрифтов и масштаба.

use eframe::egui::{Color32, Painter, Rect, Shape, Stroke, pos2, vec2};

use super::shadow;

pub type Icon = fn(&Painter, Rect, Color32);

pub fn with_shadow(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    shadow::under(painter, color, rect.height(), |painter, shift| {
        icon(painter, rect.translate(shift), Color32::BLACK);
    });
    icon(painter, rect, color);
}

fn polygon(painter: &Painter, rect: Rect, points: &[[f32; 2]], color: Color32) {
    let points = points
        .iter()
        .map(|&[x, y]| rect.lerp_inside([x, y]))
        .collect();
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

pub fn play(painter: &Painter, rect: Rect, color: Color32) {
    polygon(painter, rect, &[[0.1, 0.0], [1.0, 0.5], [0.1, 1.0]], color);
}

pub fn pause(painter: &Painter, rect: Rect, color: Color32) {
    for x in [0.12, 0.6] {
        let min = rect.lerp_inside([x, 0.0]);
        let bar = Rect::from_min_size(min, rect.size() * vec2(0.28, 1.0));
        painter.rect_filled(bar, 1.0, color);
    }
}

pub fn next(painter: &Painter, rect: Rect, color: Color32) {
    polygon(painter, rect, &[[0.0, 0.0], [0.8, 0.5], [0.0, 1.0]], color);
    let bar = Rect::from_min_max(rect.lerp_inside([0.82, 0.0]), rect.lerp_inside([1.0, 1.0]));
    painter.rect_filled(bar, 0.0, color);
}

pub fn previous(painter: &Painter, rect: Rect, color: Color32) {
    polygon(painter, rect, &[[1.0, 0.0], [1.0, 1.0], [0.2, 0.5]], color);
    let bar = Rect::from_min_max(rect.lerp_inside([0.0, 0.0]), rect.lerp_inside([0.18, 1.0]));
    painter.rect_filled(bar, 0.0, color);
}

pub fn heart(painter: &Painter, rect: Rect, color: Color32) {
    let color = color.to_opaque();
    let radius = rect.width() * 0.27;
    for x in [0.27, 0.73] {
        painter.circle_filled(rect.lerp_inside([x, 0.33]), radius, color);
    }
    let points = [[0.5, 0.3], [0.94, 0.5], [0.5, 0.97], [0.06, 0.5]];
    polygon(painter, rect, &points, color);
}

pub fn speaker(painter: &Painter, rect: Rect, color: Color32) {
    let body = [[0.0, 0.32], [0.3, 0.32], [0.3, 0.68], [0.0, 0.68]];
    polygon(painter, rect, &body, color);
    let cone = [[0.25, 0.34], [0.62, 0.05], [0.62, 0.95], [0.25, 0.66]];
    polygon(painter, rect, &cone, color);
    let x = rect.lerp_inside([0.85, 0.0]).x;
    let y = rect.y_range().shrink(rect.height() * 0.3);
    painter.vline(x, y, Stroke::new(rect.width() * 0.1, color));
}

pub fn note(painter: &Painter, rect: Rect, color: Color32) {
    let radius = rect.width() * 0.22;
    let head = rect.lerp_inside([0.3, 0.8]);
    painter.circle_filled(head, radius, color);
    let stroke = Stroke::new(rect.width() * 0.12, color);
    let x = head.x + radius - stroke.width / 2.0;
    let top = pos2(x, rect.top());
    painter.line_segment([pos2(x, head.y), top], stroke);
    painter.line_segment([top, rect.lerp_inside([0.95, 0.2])], stroke);
}
