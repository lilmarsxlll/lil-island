//! Размер окна и его место на экране.

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use island_core::config::Position;
use island_platform::Monitor;

/// Прозрачные поля вокруг островка, чтобы пружине было куда вылететь.
const PADDING: f32 = 12.0;

/// Размер окна под островок размера `island`.
pub fn window_size(island: [f32; 2], scale: f32) -> Vec2 {
    (Vec2::from(island) * scale + Vec2::splat(2.0 * PADDING)).ceil()
}

/// Прямоугольник островка внутри окна: прижат к той же стороне, что и окно к экрану.
pub fn island_rect(window: Rect, island: Vec2, position: &Position) -> Rect {
    let area = window.shrink(PADDING);
    let min = area.min + (area.size() - island) * Vec2::from(position.anchor.factors());
    Rect::from_min_size(min, island)
}

/// Левый верхний угол окна в логических пикселях.
pub fn window_position(
    window: Vec2,
    position: &Position,
    monitors: &[Monitor],
    pixels_per_point: f32,
) -> Option<Pos2> {
    // Если второй монитор отключили, возвращаемся на основной.
    let monitor = monitors.get(position.monitor).or(monitors.first())?;
    // TODO: у мониторов бывает разный масштаб, здесь берется масштаб текущего.
    let origin = pos2(monitor.left as f32, monitor.top as f32) / pixels_per_point;
    let size = vec2(monitor.width as f32, monitor.height as f32) / pixels_per_point;

    let [x, y] = position.anchor.factors();
    let [dx, dy] = position.offset;
    // Отступ считается от края экрана, прозрачные поля окна в него не входят.
    let inset = |factor: f32, offset: f32| {
        if factor == 1.0 {
            PADDING - offset
        } else if factor == 0.0 {
            offset - PADDING
        } else {
            offset
        }
    };
    Some(origin + (size - window) * vec2(x, y) + vec2(inset(x, dx), inset(y, dy)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use island_core::config::Anchor;

    const MONITORS: [Monitor; 2] = [
        Monitor {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
        Monitor {
            left: 1920,
            top: 0,
            width: 1280,
            height: 1024,
        },
    ];

    fn place(monitor: usize, anchor: Anchor, offset: [f32; 2]) -> Rect {
        let position = Position {
            monitor,
            anchor,
            offset,
        };
        let window = window_size([100.0, 40.0], 1.0);
        let min = window_position(window, &position, &MONITORS, 1.0).unwrap();
        let window = Rect::from_min_size(min, window);
        island_rect(window, vec2(100.0, 40.0), &position)
    }

    #[test]
    fn island_keeps_requested_distance_from_screen_edges() {
        let top = place(0, Anchor::TopCenter, [0.0, 8.0]);
        assert_eq!((top.center().x, top.top()), (960.0, 8.0));
        let corner = place(0, Anchor::BottomRight, [10.0, 20.0]);
        assert_eq!((corner.right(), corner.bottom()), (1910.0, 1060.0));
    }

    #[test]
    fn second_monitor_is_used_and_missing_one_falls_back() {
        assert_eq!(place(1, Anchor::TopLeft, [0.0, 0.0]).left(), 1920.0);
        assert_eq!(place(7, Anchor::TopLeft, [0.0, 0.0]).left(), 0.0);
    }
}
