//! Развернутый вид: трек, таймлайн, управление, громкость, выбор источника.

use std::ops::RangeInclusive;

use eframe::egui::{Align, Align2, Color32, CornerRadius, FontId, Id, Rect, Sense, Ui, pos2, vec2};
use island_core::{Command, MediaSession, PlaybackStatus, Volume};

use crate::animation::{Focus, Progress};

use super::icons::Icon;
use super::{
    Action, Frame, cover, format_time, icons, shadow, text, text_with_shadow, track_bar, visualizer,
};

/// Какие размеры можно выбрать в окне настроек, до умножения на масштаб.
pub const EXPANDED_WIDTH: RangeInclusive<f32> = 340.0..=700.0;
pub const EXPANDED_HEIGHT: RangeInclusive<f32> = 150.0..=300.0;

/// Отступ содержимого от краев островка, около половины сантиметра.
const MARGIN: f32 = 19.0;

/// Где что стоит. Все в единицах до умножения на масштаб и отсчитывается от левого верхнего угла
/// `area`.
///
/// Сверху слева обложка, справа от нее столбец с текстом, таймлайном и кнопками, а под ними во всю
/// ширину нижняя строка: источники и громкость. В низком окне столбцу не хватает места на кнопки, они
/// уходят в нижнюю строку, а источники из нее в столбец.
#[derive(Clone, Copy)]
struct Layout {
    area: Rect,
    /// Сторона обложки.
    cover: f32,
    /// Левый край столбца.
    column: f32,
    timeline: f32,
    /// Кнопки стоят в столбце, время под таймлайном, источники в нижней строке.
    tall: bool,
    /// Середина строки с кнопками.
    controls: f32,
    /// Середина нижней строки.
    bottom: f32,
    /// Левый край ползунков громкости.
    volumes: f32,
}

impl Layout {
    /// Ширина места внутри островка размера 380x196.
    const WIDTH: f32 = 380.0 - 2.0 * MARGIN;
    /// Если высоты меньше, кнопки в столбец не помещаются.
    const TALL: f32 = 140.0;
    /// Высота нижней строки и промежуток над ней.
    const BOTTOM: f32 = 38.0;
    const GAP: f32 = 10.0;
    /// Между обложкой и столбцом.
    const COLUMN_GAP: f32 = 14.0;
    /// Уже столбец не бывает: в высоком окне в нем стоят кнопки, а в низком источники.
    const TALL_COLUMN: f32 = 178.0;
    const LOW_COLUMN: f32 = 224.0;

    fn new(area: Rect, scale: f32) -> Self {
        let [width, height] = (area.size() / scale).into();
        let tall = height >= Self::TALL;
        let column = if tall {
            Self::TALL_COLUMN
        } else {
            Self::LOW_COLUMN
        };
        // В широком окне обложку ограничивает высота, в узком и высоком ширина.
        let cover = (height - Self::BOTTOM - Self::GAP)
            .min(width - column - Self::COLUMN_GAP)
            .max(0.0);
        let (timeline, controls, bottom) = if tall {
            // При обычном размере обложка 110. Лишнее делится между строками столбца.
            let spare = cover - 110.0;
            let bottom = (cover + Self::GAP + height) / 2.0;
            (57.0 + spare * 4.0 / 9.0, 97.0 + spare * 8.0 / 9.0, bottom)
        } else {
            let bottom = height - Self::BOTTOM / 2.0;
            // Посередине между источниками и низом обложки.
            ((44.0 + cover) / 2.0, bottom, bottom)
        };
        Self {
            area,
            cover,
            column: cover + Self::COLUMN_GAP,
            timeline,
            tall,
            controls,
            bottom,
            // Широкому окну ползунки отдают половину лишнего места.
            volumes: 190.0 + (width - Self::WIDTH).max(0.0) / 2.0,
        }
    }
}

pub fn show(ui: &mut Ui, frame: &Frame<'_>, rect: Rect) -> Option<Action> {
    let s = frame.scale;
    let area = rect.shrink(MARGIN * s);
    let layout = Layout::new(area, s);

    text(
        ui.painter(),
        area.right_top(),
        Align2::RIGHT_TOP,
        &frame.clock,
        14.0 * s,
        frame.palette.text_muted,
        56.0 * s,
    );

    let mut action = None;
    if let Some(session) = frame.state.active_session() {
        action = action
            .or(header(ui, frame, session, &layout))
            .or(timeline(ui, frame, session, &layout))
            .or(controls(ui, frame, session, &layout));
    } else {
        text(
            ui.painter(),
            area.left_top(),
            Align2::LEFT_TOP,
            "Ничего не играет",
            16.0 * s,
            frame.palette.text,
            area.width() - 64.0 * s,
        );
    }
    action.or(volumes(ui, frame, &layout))
}

/// Обложка, название, артист, визуализатор и источники. Источники здесь, потому что в низком окне они
/// делят строку с артистом.
fn header(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, layout: &Layout) -> Option<Action> {
    let s = frame.scale;
    let area = layout.area;
    let place = Rect::from_min_size(area.min, vec2(layout.cover, layout.cover) * s);
    // Скругление повторяет угол самого островка.
    cover(ui, frame, place, 14.0 * s, Color32::WHITE);

    let left = area.left() + layout.column * s;
    // Справа сверху стоят часы. Визуализатор под ними, между названием и временем трека, а в низком
    // окне там источники, и он стоит слева от часов.
    let beside_clock = area.right() - 52.0 * s;
    let bars_right_center = if layout.tall {
        pos2(area.right(), area.top() + 33.0 * s)
    } else {
        pos2(beside_clock, area.top() + 9.0 * s)
    };
    let bars_size = vec2(44.0, if layout.tall { 22.0 } else { 18.0 }) * s;
    let bars = Align2::RIGHT_CENTER.anchor_size(bars_right_center, bars_size);
    visualizer::paint(ui.painter(), bars, frame.state.bars(), frame.palette);

    let (row, align) = if layout.tall {
        let min = pos2(area.left(), area.top() + (layout.bottom - 13.0) * s);
        let size = vec2(layout.volumes - 6.0, 26.0) * s;
        (Rect::from_min_size(min, size), Align::Min)
    } else {
        // Артисту всегда остается хотя бы немного места.
        let min = pos2(left + 44.0 * s, area.top() + 22.0 * s);
        let max = pos2(area.right(), area.top() + 44.0 * s);
        (Rect::from_min_max(min, max), Align::Max)
    };
    let (taken, action) = sources(ui, frame, session, row, align);
    let (title_right, artist_right) = if layout.tall {
        (beside_clock, bars.left() - 10.0 * s)
    } else {
        (bars.left() - 10.0 * s, taken - 10.0 * s)
    };

    text(
        ui.painter(),
        pos2(left, area.top()),
        Align2::LEFT_TOP,
        session.display_title(),
        16.0 * s,
        frame.palette.text,
        title_right - left,
    );
    text(
        ui.painter(),
        pos2(left, area.top() + 22.0 * s),
        Align2::LEFT_TOP,
        &session.artist,
        13.0 * s,
        frame.palette.text_muted,
        artist_right - left,
    );
    action
}

fn timeline(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, layout: &Layout) -> Option<Action> {
    let s = frame.scale;
    let area = layout.area;
    let y = area.top() + layout.timeline * s;
    let focus = Growth::load(ui, "timeline_focus");
    let left = area.left() + layout.column * s;
    // В высоком окне время стоит под полосой, а в низком по бокам от нее.
    let (side, times) = if layout.tall {
        (0.0, y + 14.0 * s)
    } else {
        (44.0 * s, y)
    };
    let bar = |half: f32| {
        Rect::from_min_max(
            pos2(left + side, y - half),
            pos2(area.right() - side, y + half),
        )
    };
    let duration = session.duration.unwrap_or_default();
    let motion = Motion::load(ui, session.progress_at(frame.now).unwrap_or(0.0), frame);
    let enabled = session.controls.seek && !duration.is_zero();
    let place = bar(3.0 * s * focus.scales()[0]);
    let output = track_bar::show_with_hit(
        ui,
        "timeline",
        place,
        // Не зависит от толщины, как и у громкости.
        bar(3.0 * s + 8.0),
        motion.shown,
        enabled,
        frame.palette,
    );
    // Полоса, которую нельзя тянуть, под мышью не растет.
    focus.save(ui, frame, (enabled && output.active).then_some(0));
    let playing = session.status == PlaybackStatus::Playing;
    let pointed = output.dragged.or(output.released);
    shine(ui, frame, place, pointed.unwrap_or(motion.shown), playing);
    motion.save(ui, pointed);

    // Пока ползунок тянут, показываем время под курсором.
    let position = match output.dragged {
        Some(fraction) => duration.mul_f32(fraction),
        None => session.position_at(frame.now),
    };
    let label = |x, anchor, value: String| {
        let color = frame.palette.text_muted;
        text(
            ui.painter(),
            pos2(x, times),
            anchor,
            &value,
            12.0 * s,
            color,
            44.0 * s,
        );
    };
    // Без длительности (радио, стримы) позиция ничего не говорит.
    if !duration.is_zero() {
        label(left, Align2::LEFT_CENTER, format_time(position));
        label(area.right(), Align2::RIGHT_CENTER, format_time(duration));
    }

    let fraction = output.released?;
    let target = duration.mul_f32(fraction);
    Some(Action::Command(Command::Seek(session.id.clone(), target)))
}

/// Блик на таймлайне, пока трек играет. Без анимаций его нет.
fn shine(ui: &Ui, frame: &Frame<'_>, place: Rect, value: f32, playing: bool) {
    /// За сколько секунд блик проходит полосу.
    const PERIOD: f64 = 2.4;
    if frame.animation == 0.0 {
        return;
    }
    // На паузе блик не обрывается, а гаснет.
    let strength = ui.ctx().animate_bool_with_time(
        ui.scope_id().with("shine"),
        playing,
        frame.animation.min(0.5),
    );
    if strength > 0.0 {
        let phase = (ui.input(|input| input.time) / PERIOD).fract() as f32;
        let half = 26.0 * frame.scale;
        track_bar::shine(ui.painter(), place, value, phase, half, strength * 0.65);
        ui.request_repaint();
    }
}

/// Движение таймлайна, которое хранится между кадрами.
struct Motion {
    id: Id,
    progress: Progress,
    shown: f32,
}

impl Motion {
    fn load(ui: &Ui, target: f32, frame: &Frame<'_>) -> Self {
        let id = ui.scope_id().with("timeline_progress");
        let now = ui.ctx().cumulative_frame_nr();
        let mut progress = ui
            .data(|data| data.get_temp::<(u64, Progress)>(id))
            // Островок только что раскрыли: старое место уже ничего не значит.
            .filter(|(seen, _)| seen + 1 >= now)
            .map_or_else(|| Progress::new(target), |(_, progress)| progress);
        let dt = ui.input(|input| input.stable_dt);
        let shown = progress.step(target, dt, frame.animation);
        Self {
            id,
            progress,
            shown,
        }
    }

    /// `pointed` это место под мышью: пока полосу тянут, показано оно, и дальше едем уже с него.
    fn save(mut self, ui: &Ui, pointed: Option<f32>) {
        if let Some(value) = pointed {
            self.progress = Progress::new(value);
        }
        if !self.progress.settled() {
            ui.request_repaint();
        }
        let seen = ui.ctx().cumulative_frame_nr();
        ui.data_mut(|data| data.insert_temp(self.id, (seen, self.progress)));
    }
}

fn controls(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, layout: &Layout) -> Option<Action> {
    let s = frame.scale;
    let at = |x: f32, size: f32| {
        let center = layout.area.min + vec2(x, layout.controls) * s;
        Rect::from_center_size(center, vec2(size, size) * s)
    };
    let id = &session.id;
    let can = session.controls;
    let color = frame.palette.text;
    let mut command = None;
    // Сердечко у левого края, а кнопки посередине столбца. В низком окне они в нижней строке,
    // посередине между сердечком и громкостью.
    let (heart, toggle) = if layout.tall {
        let right = layout.area.width() / s;
        (layout.column + 9.0, (layout.column + right) / 2.0)
    } else {
        (12.0, layout.volumes / 2.0 + 9.0)
    };

    if let Some(favorite) = session.favorite {
        let color = if favorite {
            frame.palette.accent
        } else {
            frame.palette.text_muted
        };
        if button(ui, "favorite", at(heart, 18.0), color, true, icons::heart) {
            command = Some(Command::SetFavorite(id.clone(), !favorite));
        }
    }
    if button(
        ui,
        "previous",
        at(toggle - 44.0, 16.0),
        color,
        can.previous,
        icons::previous,
    ) {
        command = Some(Command::Previous(id.clone()));
    }
    let icon = if session.status == PlaybackStatus::Playing {
        icons::pause
    } else {
        icons::play
    };
    if button(ui, "toggle", at(toggle, 22.0), color, can.toggle, icon) {
        command = Some(Command::TogglePlayPause(id.clone()));
    }
    if button(
        ui,
        "next",
        at(toggle + 44.0, 16.0),
        color,
        can.next,
        icons::next,
    ) {
        command = Some(Command::Next(id.clone()));
    }
    command.map(Action::Command)
}

/// Толщина ползунков, которая хранится между кадрами.
struct Growth {
    id: Id,
    focus: Focus,
}

impl Growth {
    fn load(ui: &Ui, name: &str) -> Self {
        let id = ui.scope_id().with(name);
        let focus = ui.data(|data| data.get_temp::<Focus>(id));
        Self {
            id,
            focus: focus.unwrap_or_else(Focus::new),
        }
    }

    fn scales(&self) -> [f32; 2] {
        self.focus.scales()
    }

    /// `active` это номер ползунка под мышью.
    fn save(mut self, ui: &Ui, frame: &Frame<'_>, active: Option<usize>) {
        self.focus
            .step(active, ui.input(|input| input.stable_dt), frame.animation);
        if !self.focus.settled() {
            ui.request_repaint();
        }
        ui.data_mut(|data| data.insert_temp(self.id, self.focus));
    }
}

/// На сколько каждый из двух ползунков громкости отодвинут от середины строки.
const VOLUME_SHIFT: f32 = 11.0;
/// Насколько дальше середины ползунок громкости отвечает на мышь. К соседу это место доходит до
/// середины строки, чтобы между ползунками не было мертвой полосы.
const VOLUME_HIT: f32 = 11.0;

/// Нота это громкость выбранного источника, динамик это общая громкость системы.
fn volumes(ui: &Ui, frame: &Frame<'_>, layout: &Layout) -> Option<Action> {
    let session = frame.state.active_session();
    let source = session.and_then(|s| Some((&s.id, s.volume?)));
    let system = frame.state.volume();
    // Два ползунка стоят друг над другом, а один по центру нижней строки.
    let both = source.is_some() && system.is_some();
    let shift = if both { VOLUME_SHIFT } else { 0.0 };

    let focus = Growth::load(ui, "volume_focus");
    let [source_scale, system_scale] = focus.scales();
    let mut active = None;
    let mut command = None;

    if let Some((id, volume)) = source {
        let row = VolumeRow {
            name: "source_volume",
            icon: icons::note,
            shift: -shift,
            scale: source_scale,
        };
        let output = row.show(ui, frame, layout, volume);
        if output.active {
            active = Some(0);
        }
        command = output
            .dragged
            .or(output.released)
            .map(|level| Command::SetSourceVolume(id.clone(), level));
    }
    if let Some(volume) = system {
        let row = VolumeRow {
            name: "volume",
            icon: icons::speaker,
            shift,
            scale: system_scale,
        };
        let output = row.show(ui, frame, layout, volume);
        if output.active {
            active = Some(1);
        }
        command = command.or(output.dragged.or(output.released).map(Command::SetVolume));
    }

    focus.save(ui, frame, active);
    command.map(Action::Command)
}

struct VolumeRow {
    name: &'static str,
    icon: Icon,
    /// Сдвиг вниз от середины нижней строки.
    shift: f32,
    /// Во сколько раз ползунок толще обычного.
    scale: f32,
}

impl VolumeRow {
    fn show(
        &self,
        ui: &Ui,
        frame: &Frame<'_>,
        layout: &Layout,
        volume: Volume,
    ) -> track_bar::Output {
        let s = frame.scale;
        let area = layout.area;
        let middle = area.top() + layout.bottom * s;
        let left = area.left() + layout.volumes * s;
        let y = middle + self.shift * s;
        // Значок меняется вчетверо слабее дорожки, иначе он выглядел бы огромным.
        let side = 14.0 * s * (1.0 + (self.scale - 1.0) * 0.25);
        let place = Rect::from_center_size(pos2(left + 10.0 * s, y), vec2(side, side));
        icons::with_shadow(ui.painter(), self.icon, place, frame.palette.text_muted);

        let half = 3.0 * s * self.scale;
        let bar = Rect::from_min_max(
            pos2(left + 28.0 * s, y - half),
            pos2(area.right(), y + half),
        );
        // Не зависит от толщины, иначе ползунок уменьшался бы и убегал из под мыши.
        let far = VOLUME_HIT * s;
        let top = if self.shift > 0.0 { middle } else { y - far };
        let bottom = if self.shift < 0.0 { middle } else { y + far };
        let hit = Rect::from_min_max(pos2(left, top), pos2(area.right(), bottom));
        let level = if volume.muted { 0.0 } else { volume.level };
        track_bar::show_with_hit(ui, self.name, bar, hit, level, true, frame.palette)
    }
}

/// Возвращает и левый край занятого места.
fn sources(
    ui: &Ui,
    frame: &Frame<'_>,
    active: &MediaSession,
    row: Rect,
    align: Align,
) -> (f32, Option<Action>) {
    let s = frame.scale;
    let size = 12.0 * s;
    let gap = 8.0 * s;
    let mut chips = Vec::new();
    let mut width = 0.0;
    for session in frame.state.sessions() {
        let is_active = session.id == active.id;
        let color = if is_active {
            frame.palette.background
        } else {
            frame.palette.text
        };
        let font = FontId::proportional(size);
        let galley = ui
            .painter()
            .layout_no_wrap(session.source_name.clone(), font, color);
        let right = width + galley.size().x + 20.0 * s;
        // TODO: прокрутка, когда источников больше, чем влезает в строку.
        if right > row.width() {
            break;
        }
        width = right + gap;
        chips.push((session, galley, is_active, color));
    }

    let start = match align {
        Align::Max => row.right() - (width - gap).max(0.0),
        _ => row.left(),
    };
    let mut x = start;
    let mut action = None;
    for (session, galley, is_active, color) in chips {
        let background = if is_active {
            frame.palette.accent
        } else {
            frame.palette.surface
        };
        let chip = Rect::from_min_size(
            pos2(x, row.top()),
            vec2(galley.size().x + 20.0 * s, row.height()),
        );
        let radius = CornerRadius::same((row.height() / 2.0) as u8);
        shadow::rect(ui.painter(), chip, radius, 6.0 * s, s);
        ui.painter().rect_filled(chip, radius, background);
        let position = chip.center() - galley.size() / 2.0;
        text_with_shadow(ui.painter(), position, &galley, size, color);
        let response = ui.interact(chip, ui.scope_id().with(&session.id), Sense::click());
        if response.clicked() && !is_active {
            action = Some(Action::Pin(session.id.clone()));
        }
        x = chip.right() + gap;
    }
    (start, action)
}

fn button(ui: &Ui, name: &str, rect: Rect, color: Color32, enabled: bool, icon: Icon) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect.expand(8.0), ui.scope_id().with(name), sense);
    let opacity = match (enabled, response.hovered()) {
        (false, _) => 0.3,
        (true, false) => 0.85,
        (true, true) => 1.0,
    };
    icons::with_shadow(ui.painter(), icon, rect, color.gamma_multiply(opacity));
    response.clicked()
}

#[cfg(test)]
mod tests {
    use eframe::egui::Pos2;

    use super::*;

    fn layout(width: f32, height: f32, scale: f32) -> Layout {
        let size = vec2(width, height) - vec2(MARGIN, MARGIN) * 2.0;
        Layout::new(Rect::from_min_size(Pos2::ZERO, size * scale), scale)
    }

    #[test]
    fn cover_takes_more_than_half_of_the_usual_height() {
        for scale in [1.0, 2.0] {
            let layout = layout(380.0, 196.0, scale);
            assert!(layout.tall);
            assert_eq!(layout.cover, 110.0);
            assert_eq!((layout.timeline, layout.controls), (57.0, 97.0));
        }
    }

    #[test]
    fn nothing_overlaps_at_any_size() {
        let range = |range: RangeInclusive<f32>| *range.start() as i32..=*range.end() as i32;
        for (width, height) in range(EXPANDED_WIDTH)
            .step_by(10)
            .flat_map(|width| range(EXPANDED_HEIGHT).map(move |height| (width, height)))
        {
            let size = format!("{width}x{height}");
            let layout = layout(width as f32, height as f32, 1.0);
            let area = layout.area;
            // Столбцу хватает места, а обложке высоты.
            assert!(
                area.width() - layout.column >= Layout::TALL_COLUMN - 0.01,
                "{size}"
            );
            assert!(layout.cover >= 64.0, "{size}");
            // Громкость занимает по 19 вверх и вниз от середины нижней строки.
            assert!(layout.bottom - 19.0 >= layout.cover + 9.9, "{size}");
            assert!(layout.bottom + 19.0 <= area.height() + 0.01, "{size}");
            if layout.tall {
                // Артист кончается на 38, время на 20 ниже таймлайна, кнопка высотой 22.
                assert!(layout.timeline - 3.0 >= 40.0, "{size}");
                assert!(
                    layout.controls - 11.0 >= layout.timeline + 20.0 - 1.0,
                    "{size}"
                );
                assert!(layout.controls + 11.0 <= layout.cover + 1.0, "{size}");
            } else {
                // Источники кончаются на 44, время высотой 14 стоит по бокам от таймлайна.
                assert!(layout.timeline - 7.0 >= 44.0, "{size}");
                assert!(layout.timeline + 7.0 <= layout.cover + 1.0, "{size}");
            }
        }
    }
}
