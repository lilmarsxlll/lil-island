//! Развернутый вид: трек, таймлайн, управление, громкость, выбор источника.

use std::ops::RangeInclusive;

use eframe::egui::{Align, Align2, Color32, CornerRadius, FontId, Id, Rect, Sense, Ui, pos2, vec2};
use island_core::{Command, MediaSession, PlaybackStatus, Volume};

use crate::animation::Focus;

use super::icons::Icon;
use super::{Action, Frame, cover, format_time, icons, shadow, text, text_with_shadow, track_bar};

/// Какие размеры можно выбрать в окне настроек, до умножения на масштаб.
pub const EXPANDED_WIDTH: RangeInclusive<f32> = 340.0..=700.0;
pub const EXPANDED_HEIGHT: RangeInclusive<f32> = 150.0..=300.0;

/// Где стоят строки. Все в единицах до умножения на масштаб, `y` отсчитываются от верха `area`.
#[derive(Clone, Copy)]
struct Layout {
    area: Rect,
    timeline: f32,
    /// Середина строки с кнопками и громкостью.
    controls: f32,
    /// Источники стоят справа от артиста, а не отдельной строкой внизу.
    sources_in_header: bool,
    /// Насколько строка шире обычной.
    spare_width: f32,
}

impl Layout {
    /// Место внутри островка размером 380x196.
    const WIDTH: f32 = 332.0;
    const HEIGHT: f32 = 160.0;
    /// Если высоты меньше, отдельная строка для источников не помещается.
    const FOUR_ROWS: f32 = 144.0;
    /// Меньше этого места три строки уже не занимают.
    const THREE_ROWS: f32 = 114.0;

    fn new(area: Rect, scale: f32) -> Self {
        let height = area.height() / scale;
        let sources_in_header = height < Self::FOUR_ROWS;
        let (timeline, controls) = if sources_in_header {
            let spare = (height - Self::THREE_ROWS).max(0.0);
            (57.0 + spare / 3.0, 90.0 + spare * 2.0 / 3.0)
        } else {
            let spare = height - Self::HEIGHT;
            // Лишнее место делится между строками поровну, а сжимать первый промежуток почти
            // некуда: над таймлайном обложка.
            let (first, both) = if spare > 0.0 {
                (1.0 / 3.0, 2.0 / 3.0)
            } else {
                (7.0 / 16.0, 0.5)
            };
            (62.0 + spare * first, 96.0 + spare * both)
        };
        Self {
            area,
            timeline,
            controls,
            sources_in_header,
            spare_width: (area.width() / scale - Self::WIDTH).max(0.0),
        }
    }
}

pub fn show(ui: &mut Ui, frame: &Frame<'_>, rect: Rect) -> Option<Action> {
    let s = frame.scale;
    let area = rect.shrink2(vec2(24.0, 18.0) * s);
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

/// Обложка, название, артист и источники. Источники здесь, потому что в низком окне они делят строку
/// с артистом.
fn header(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, layout: &Layout) -> Option<Action> {
    let s = frame.scale;
    let area = layout.area;
    let place = Rect::from_min_size(area.min, vec2(44.0, 44.0) * s);
    cover(ui, frame, place, 10.0 * s, Color32::WHITE);

    let left = place.right() + 12.0 * s;
    let width = area.right() - 52.0 * s - left;
    let (row, align) = if layout.sources_in_header {
        // Артисту всегда остается хотя бы немного места.
        let min = pos2(left + 56.0 * s, area.top() + 22.0 * s);
        let max = pos2(area.right(), area.top() + 44.0 * s);
        (Rect::from_min_max(min, max), Align::Max)
    } else {
        let min = pos2(area.left(), area.bottom() - 26.0 * s);
        (Rect::from_min_max(min, area.max), Align::Min)
    };
    let (taken, action) = sources(ui, frame, session, row, align);
    let artist_width = if layout.sources_in_header {
        taken - 10.0 * s - left
    } else {
        width
    };

    text(
        ui.painter(),
        pos2(left, area.top() + 2.0 * s),
        Align2::LEFT_TOP,
        session.display_title(),
        16.0 * s,
        frame.palette.text,
        width,
    );
    text(
        ui.painter(),
        pos2(left, area.top() + 24.0 * s),
        Align2::LEFT_TOP,
        &session.artist,
        13.0 * s,
        frame.palette.text_muted,
        artist_width,
    );
    action
}

fn timeline(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, layout: &Layout) -> Option<Action> {
    let s = frame.scale;
    let area = layout.area;
    let y = area.top() + layout.timeline * s;
    let focus = Growth::load(ui, "timeline_focus");
    let bar = |half: f32| {
        Rect::from_min_max(
            pos2(area.left() + 44.0 * s, y - half),
            pos2(area.right() - 44.0 * s, y + half),
        )
    };
    let duration = session.duration.unwrap_or_default();
    let progress = session.progress_at(frame.now).unwrap_or(0.0);
    let enabled = session.controls.seek && !duration.is_zero();
    let output = track_bar::show_with_hit(
        ui,
        "timeline",
        bar(3.0 * s * focus.scales()[0]),
        // Не зависит от толщины, как и у громкости.
        bar(3.0 * s + 8.0),
        progress,
        enabled,
        frame.palette,
    );
    // Полоса, которую нельзя тянуть, под мышью не растет.
    focus.save(ui, frame, (enabled && output.active).then_some(0));

    // Пока ползунок тянут, показываем время под курсором.
    let position = match output.dragged {
        Some(fraction) => duration.mul_f32(fraction),
        None => session.position_at(frame.now),
    };
    let label = |x, anchor, value: String| {
        let color = frame.palette.text_muted;
        text(
            ui.painter(),
            pos2(x, y),
            anchor,
            &value,
            12.0 * s,
            color,
            44.0 * s,
        );
    };
    // Без длительности (радио, стримы) позиция ничего не говорит.
    if !duration.is_zero() {
        label(area.left(), Align2::LEFT_CENTER, format_time(position));
        label(area.right(), Align2::RIGHT_CENTER, format_time(duration));
    }

    let fraction = output.released?;
    let target = duration.mul_f32(fraction);
    Some(Action::Command(Command::Seek(session.id.clone(), target)))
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
    // Сердечко остается под обложкой, а кнопки стоят посередине между ним и громкостью.
    let shift = layout.spare_width / 4.0;

    if let Some(favorite) = session.favorite {
        let color = if favorite {
            frame.palette.accent
        } else {
            frame.palette.text_muted
        };
        if button(ui, "favorite", at(12.0, 18.0), color, true, icons::heart) {
            command = Some(Command::SetFavorite(id.clone(), !favorite));
        }
    }
    if button(
        ui,
        "previous",
        at(60.0 + shift, 16.0),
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
    if button(
        ui,
        "toggle",
        at(104.0 + shift, 22.0),
        color,
        can.toggle,
        icon,
    ) {
        command = Some(Command::TogglePlayPause(id.clone()));
    }
    if button(
        ui,
        "next",
        at(148.0 + shift, 16.0),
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
const VOLUME_SHIFT: f32 = 15.0;
/// Насколько дальше середины ползунок громкости отвечает на мышь. К соседу это место доходит до
/// середины строки, чтобы между ползунками не было мертвой полосы.
const VOLUME_HIT: f32 = 11.0;

/// Нота это громкость выбранного источника, динамик это общая громкость системы.
fn volumes(ui: &Ui, frame: &Frame<'_>, layout: &Layout) -> Option<Action> {
    let session = frame.state.active_session();
    let source = session.and_then(|s| Some((&s.id, s.volume?)));
    let system = frame.state.volume();
    // Два ползунка стоят друг над другом, а один по центру строки с кнопками.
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
    /// Сдвиг вниз от середины строки с кнопками.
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
        let middle = area.top() + layout.controls * s;
        // Широкому окну ползунки отдают половину лишнего места.
        let left = area.left() + (190.0 + layout.spare_width / 2.0) * s;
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
        let size = vec2(width - 48.0, height - 36.0) * scale;
        Layout::new(Rect::from_min_size(Pos2::ZERO, size), scale)
    }

    #[test]
    fn usual_size_looks_as_before() {
        for scale in [1.0, 2.0] {
            let layout = layout(380.0, 196.0, scale);
            assert_eq!((layout.timeline, layout.controls), (62.0, 96.0));
            assert!(!layout.sources_in_header);
            assert_eq!(layout.spare_width, 0.0);
        }
    }

    #[test]
    fn rows_do_not_overlap_at_any_height() {
        for height in *EXPANDED_HEIGHT.start() as i32..=*EXPANDED_HEIGHT.end() as i32 {
            let height = height as f32;
            let layout = layout(380.0, height, 1.0);
            // Обложка до 44, у таймлайна надписи по 7 в обе стороны, у громкости значки до 22.
            assert!(layout.timeline - 7.0 >= 44.0, "{height}");
            assert!(layout.controls - 22.0 >= layout.timeline + 3.0, "{height}");
            let bottom = if layout.sources_in_header { 0.0 } else { 26.0 };
            assert!(
                layout.controls + 22.0 <= height - 36.0 - bottom + 1.0,
                "{height}"
            );
        }
    }
}
