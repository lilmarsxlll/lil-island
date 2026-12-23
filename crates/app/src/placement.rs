//! Размер окна и его место на экране.

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use island_core::config::{Anchor, Position};
use island_platform::Monitor;

/// Прозрачные поля вокруг островка, чтобы сглаженный край не упирался в границу окна.
const PADDING: f32 = 12.0;
/// Ближе к краю экрана островок мышью не подвести.
const MARGIN: f32 = 8.0;
/// Если до середины экрана осталось меньше, островок встает ровно посередине.
const SNAP: f32 = 20.0;

/// Размер окна под островок размера `island`.
pub fn window_size(island: [f32; 2], scale: f32) -> Vec2 {
    (Vec2::from(island) * scale + Vec2::splat(2.0 * PADDING)).ceil()
}

/// Уменьшает островок, если с этим масштабом он шире или выше экрана.
pub fn fit(
    island: [f32; 2],
    scale: f32,
    position: &Position,
    monitors: &[Monitor],
    pixels_per_point: f32,
) -> [f32; 2] {
    let Some(monitor) = monitors.get(position.monitor).or(monitors.first()) else {
        return island;
    };
    let room = screen(monitor, pixels_per_point).shrink(MARGIN).size() / scale;
    Vec2::from(island).min(room).into()
}

/// Прямоугольник островка внутри окна: прижат к той же стороне, что и окно к экрану.
pub fn island_rect(window: Rect, island: Vec2, position: &Position) -> Rect {
    anchored(window.shrink(PADDING), island, position.anchor)
}

/// Левый верхний угол окна в логических пикселях.
///
/// `pixels_per_point` это масштаб монитора, на котором окно сейчас. Если окно переехало на монитор
/// с другим масштабом, место надо посчитать еще раз.
pub fn window_position(
    window: Vec2,
    position: &Position,
    monitors: &[Monitor],
    pixels_per_point: f32,
) -> Option<Pos2> {
    // Если второй монитор отключили, возвращаемся на основной.
    let monitor = monitors.get(position.monitor).or(monitors.first())?;
    let screen = screen(monitor, pixels_per_point);
    // Отступ считается от края экрана, прозрачные поля окна в него не входят.
    let island = window - Vec2::splat(2.0 * PADDING);

    // Место могли выбрать на большом мониторе. За дальний край маленького островок не уводим.
    let [x, y] = position.anchor.factors();
    let free = (screen.size() - island).max(Vec2::ZERO);
    let limit = free * vec2(x.max(1.0 - x), y.max(1.0 - y));
    let offset = Vec2::from(position.offset).clamp(-limit, limit);

    let corner = anchored(screen, island, position.anchor).min;
    Some(corner + offset * inward(position.anchor) - Vec2::splat(PADDING))
}

/// Место островка, который тянут мышью. Обратное к [`window_position`].
///
/// `corner` это левый верхний угол окна, если бы оно точно шло за курсором. Островок всегда целиком
/// на том мониторе, где курсор: на стыке мониторов с разным масштабом его размер бы прыгал.
pub fn dragged(
    window: Vec2,
    corner: Pos2,
    cursor: Pos2,
    monitors: &[Monitor],
    pixels_per_point: f32,
) -> Option<Position> {
    // Курсор бывает и над панелью задач, она в прямоугольник монитора не входит.
    let (monitor, screen) = monitors
        .iter()
        .map(|monitor| screen(monitor, pixels_per_point))
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let distance = |screen: &Rect| screen.distance_sq_to_pos(cursor);
            distance(a).total_cmp(&distance(b))
        })?;

    let island = window - Vec2::splat(2.0 * PADDING);
    let room = screen.shrink(MARGIN);
    // `clamp` здесь паникует, если островок больше экрана.
    let min = (corner + Vec2::splat(PADDING))
        .min(room.max - island)
        .max(room.min);

    // От ближайшей стороны экрана островок будет раскрываться внутрь, а не за край.
    let start = |anchor| anchored(screen, island, anchor).min;
    let anchor = Anchor::ALL.into_iter().min_by(|&a, &b| {
        let distance = |anchor| start(anchor).distance_sq(min);
        distance(a).total_cmp(&distance(b))
    })?;
    let mut offset = ((min - start(anchor)) * inward(anchor)).round();
    if anchor.factors()[0] == 0.5 && offset.x.abs() < SNAP {
        offset.x = 0.0;
    }
    Some(Position {
        monitor,
        anchor,
        offset: offset.into(),
    })
}

/// Монитор в логических пикселях.
fn screen(monitor: &Monitor, pixels_per_point: f32) -> Rect {
    let min = pos2(monitor.left as f32, monitor.top as f32);
    let size = vec2(monitor.width as f32, monitor.height as f32);
    Rect::from_min_size(min, size) / pixels_per_point
}

/// Прямоугольник размера `size`, прижатый к своей стороне области.
fn anchored(area: Rect, size: Vec2, anchor: Anchor) -> Rect {
    let min = area.min + (area.size() - size) * Vec2::from(anchor.factors());
    Rect::from_min_size(min, size)
}

/// Куда сдвигает положительный отступ: вправо и вниз, а от правого и нижнего края обратно.
fn inward(anchor: Anchor) -> Vec2 {
    let [x, y] = anchor.factors();
    let sign = |factor| if factor == 1.0 { -1.0 } else { 1.0 };
    vec2(sign(x), sign(y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS: [Monitor; 3] = [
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
        Monitor {
            left: -2560,
            top: -200,
            width: 2560,
            height: 1400,
        },
    ];

    fn place(monitor: usize, anchor: Anchor, offset: [f32; 2]) -> Rect {
        let position = Position {
            monitor,
            anchor,
            offset,
        };
        place_with([100.0, 40.0], &position, 1.0)
    }

    /// Островок на экране в логических пикселях.
    fn place_with(island: [f32; 2], position: &Position, pixels_per_point: f32) -> Rect {
        let window = window_size(island, 1.0);
        let min = window_position(window, position, &MONITORS, pixels_per_point).unwrap();
        let window = Rect::from_min_size(min, window);
        island_rect(window, island.into(), position)
    }

    /// Тянет островок размера 380x196 за его середину в точку `cursor`.
    fn drag_to(cursor: Pos2, pixels_per_point: f32) -> Position {
        let window = window_size([380.0, 196.0], 1.0);
        let corner = cursor - window / 2.0;
        dragged(window, corner, cursor, &MONITORS, pixels_per_point).unwrap()
    }

    #[test]
    fn island_keeps_requested_distance_from_screen_edges() {
        let top = place(0, Anchor::TopCenter, [0.0, 8.0]);
        assert_eq!((top.center().x, top.top()), (960.0, 8.0));
        let corner = place(0, Anchor::BottomRight, [10.0, 20.0]);
        assert_eq!((corner.right(), corner.bottom()), (1910.0, 1060.0));
    }

    #[test]
    fn island_wider_than_the_screen_is_cut_to_it() {
        let position = Position {
            monitor: 1,
            ..Position::default()
        };
        let fit = |scale| fit([700.0, 196.0], scale, &position, &MONITORS, 1.0);
        assert_eq!(fit(1.0), [700.0, 196.0]);
        assert_eq!(fit(2.0), [632.0, 196.0]);
        assert_eq!(
            super::fit([700.0, 196.0], 2.0, &position, &[], 1.0),
            [700.0, 196.0]
        );
    }

    #[test]
    fn second_monitor_is_used_and_missing_one_falls_back() {
        assert_eq!(place(1, Anchor::TopLeft, [0.0, 0.0]).left(), 1920.0);
        assert_eq!(place(7, Anchor::TopLeft, [0.0, 0.0]).left(), 0.0);
    }

    #[test]
    fn huge_offset_does_not_push_island_off_the_screen() {
        for anchor in Anchor::ALL {
            let island = place(0, anchor, [5000.0, 5000.0]);
            assert!(
                screen(&MONITORS[0], 1.0).contains_rect(island),
                "{anchor:?}"
            );
        }
    }

    #[test]
    fn dragged_island_stays_where_it_was_dropped() {
        for (cursor, monitor, anchor) in [
            (pos2(500.0, 300.0), 0, Anchor::TopLeft),
            (pos2(1400.0, 800.0), 0, Anchor::BottomRight),
            (pos2(2500.0, 400.0), 1, Anchor::TopCenter),
            (pos2(-500.0, 900.0), 2, Anchor::BottomRight),
        ] {
            // Те же мониторы при другом масштабе занимают другие логические пиксели.
            for scale in [1.0, 1.25, 2.0] {
                let cursor = (cursor.to_vec2() / scale).to_pos2();
                let position = drag_to(cursor, scale);
                assert_eq!(position.monitor, monitor, "{cursor:?} {scale}");
                if scale == 1.0 {
                    assert_eq!(position.anchor, anchor, "{cursor:?}");
                }
                let island = place_with([380.0, 196.0], &position, scale);
                assert!(island.center().distance(cursor) < 1.0, "{cursor:?} {scale}");
            }
        }
    }

    #[test]
    fn dragged_island_never_crosses_the_monitor_edge() {
        // Курсор едва перешел на второй монитор, и островок уже весь там.
        let island = place_with([380.0, 196.0], &drag_to(pos2(1921.0, 500.0), 1.0), 1.0);
        assert_eq!(island.left(), 1928.0);
        // Угол: курсор над панелью задач и дальше края.
        let position = drag_to(pos2(3200.0, 1060.0), 1.0);
        assert_eq!(position.offset, [8.0, 8.0]);
        assert_eq!(position.anchor, Anchor::BottomRight);
    }

    #[test]
    fn dragged_island_snaps_to_the_middle() {
        assert_eq!(drag_to(pos2(2575.0, 90.0), 1.0).offset, [0.0, 8.0]);
        assert_eq!(drag_to(pos2(2620.0, 90.0), 1.0).offset, [60.0, 8.0]);
    }

    #[test]
    fn island_bigger_than_the_monitor_can_be_dragged() {
        let window = vec2(5000.0, 5000.0);
        let position = dragged(window, Pos2::ZERO, Pos2::ZERO, &MONITORS, 1.0).unwrap();
        assert!(window_position(window, &position, &MONITORS, 1.0).is_some());
    }
}
