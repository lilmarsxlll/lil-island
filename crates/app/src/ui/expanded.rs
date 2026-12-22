//! Развернутый вид: трек, таймлайн, управление, громкость, выбор источника.

use eframe::egui::{Align2, Color32, CornerRadius, FontId, Rect, Sense, Ui, pos2, vec2};
use island_core::{Command, MediaSession, PlaybackStatus, Volume};

use crate::animation::Focus;

use super::icons::Icon;
use super::{Action, Frame, cover, format_time, icons, shadow, text, text_with_shadow, track_bar};

pub fn show(ui: &mut Ui, frame: &Frame<'_>, rect: Rect) -> Option<Action> {
    let s = frame.scale;
    let area = rect.shrink2(vec2(24.0, 18.0) * s);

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
            .or(header(ui, frame, session, area))
            .or(timeline(ui, frame, session, area))
            .or(controls(ui, frame, session, area))
            .or(sources(ui, frame, session, area));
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
    action.or(volumes(ui, frame, area))
}

fn header(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, area: Rect) -> Option<Action> {
    let s = frame.scale;
    let place = Rect::from_min_size(area.min, vec2(44.0, 44.0) * s);
    cover(ui, frame, place, 10.0 * s, Color32::WHITE);

    let left = place.right() + 12.0 * s;
    let width = area.right() - 52.0 * s - left;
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
        width,
    );
    None
}

fn timeline(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, area: Rect) -> Option<Action> {
    let s = frame.scale;
    let y = area.top() + 62.0 * s;
    let bar = Rect::from_min_max(
        pos2(area.left() + 44.0 * s, y - 3.0 * s),
        pos2(area.right() - 44.0 * s, y + 3.0 * s),
    );
    let duration = session.duration.unwrap_or_default();
    let progress = session.progress_at(frame.now).unwrap_or(0.0);
    let enabled = session.controls.seek && !duration.is_zero();
    let output = track_bar::show(ui, "timeline", bar, progress, enabled, frame.palette);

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

fn controls(ui: &Ui, frame: &Frame<'_>, session: &MediaSession, area: Rect) -> Option<Action> {
    let s = frame.scale;
    let at = |x: f32, size: f32| {
        let center = pos2(area.left() + x * s, area.top() + 96.0 * s);
        Rect::from_center_size(center, vec2(size, size) * s)
    };
    let id = &session.id;
    let can = session.controls;
    let color = frame.palette.text;
    let mut command = None;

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
        at(60.0, 16.0),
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
    if button(ui, "toggle", at(104.0, 22.0), color, can.toggle, icon) {
        command = Some(Command::TogglePlayPause(id.clone()));
    }
    if button(ui, "next", at(148.0, 16.0), color, can.next, icons::next) {
        command = Some(Command::Next(id.clone()));
    }
    command.map(Action::Command)
}

/// На сколько каждый из двух ползунков громкости отодвинут от середины строки.
const VOLUME_SHIFT: f32 = 15.0;
/// Насколько дальше середины ползунок громкости отвечает на мышь. К соседу это место доходит до
/// середины строки, чтобы между ползунками не было мертвой полосы.
const VOLUME_HIT: f32 = 11.0;

/// Нота это громкость выбранного источника, динамик это общая громкость системы.
fn volumes(ui: &Ui, frame: &Frame<'_>, area: Rect) -> Option<Action> {
    let session = frame.state.active_session();
    let source = session.and_then(|s| Some((&s.id, s.volume?)));
    let system = frame.state.volume();
    // Два ползунка стоят друг над другом, а один по центру строки с кнопками.
    let both = source.is_some() && system.is_some();
    let shift = if both { VOLUME_SHIFT } else { 0.0 };

    let id = ui.scope_id().with("volume_focus");
    let mut focus = ui
        .data(|data| data.get_temp::<Focus>(id))
        .unwrap_or_else(Focus::new);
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
        let output = row.show(ui, frame, area, volume);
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
        let output = row.show(ui, frame, area, volume);
        if output.active {
            active = Some(1);
        }
        command = command.or(output.dragged.or(output.released).map(Command::SetVolume));
    }

    focus.step(active, ui.input(|input| input.stable_dt), frame.animation);
    if !focus.settled() {
        ui.request_repaint();
    }
    ui.data_mut(|data| data.insert_temp(id, focus));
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
    fn show(&self, ui: &Ui, frame: &Frame<'_>, area: Rect, volume: Volume) -> track_bar::Output {
        let s = frame.scale;
        let middle = area.top() + 96.0 * s;
        let y = middle + self.shift * s;
        // Значок меняется вчетверо слабее дорожки, иначе он выглядел бы огромным.
        let side = 14.0 * s * (1.0 + (self.scale - 1.0) * 0.25);
        let place = Rect::from_center_size(pos2(area.left() + 200.0 * s, y), vec2(side, side));
        icons::with_shadow(ui.painter(), self.icon, place, frame.palette.text_muted);

        let half = 3.0 * s * self.scale;
        let bar = Rect::from_min_max(
            pos2(area.left() + 218.0 * s, y - half),
            pos2(area.right(), y + half),
        );
        // Не зависит от толщины, иначе ползунок уменьшался бы и убегал из под мыши.
        let far = VOLUME_HIT * s;
        let top = if self.shift > 0.0 { middle } else { y - far };
        let bottom = if self.shift < 0.0 { middle } else { y + far };
        let hit = Rect::from_min_max(
            pos2(area.left() + 190.0 * s, top),
            pos2(area.right(), bottom),
        );
        let level = if volume.muted { 0.0 } else { volume.level };
        track_bar::show_with_hit(ui, self.name, bar, hit, level, true, frame.palette)
    }
}

fn sources(ui: &Ui, frame: &Frame<'_>, active: &MediaSession, area: Rect) -> Option<Action> {
    let s = frame.scale;
    let height = 26.0 * s;
    let mut x = area.left();
    let mut action = None;

    for session in frame.state.sessions() {
        let is_active = session.id == active.id;
        let (background, color) = if is_active {
            (frame.palette.accent, frame.palette.background)
        } else {
            (frame.palette.surface, frame.palette.text)
        };
        let size = 12.0 * s;
        let font = FontId::proportional(size);
        let galley = ui
            .painter()
            .layout_no_wrap(session.source_name.clone(), font, color);
        let chip = Rect::from_min_size(
            pos2(x, area.bottom() - height),
            vec2(galley.size().x + 20.0 * s, height),
        );
        // TODO: прокрутка, когда источников больше, чем влезает в строку.
        if chip.right() > area.right() {
            break;
        }
        let radius = CornerRadius::same((height / 2.0) as u8);
        shadow::rect(ui.painter(), chip, radius, 6.0 * s, s);
        ui.painter().rect_filled(chip, radius, background);
        let position = chip.center() - galley.size() / 2.0;
        text_with_shadow(ui.painter(), position, &galley, size, color);
        let response = ui.interact(chip, ui.scope_id().with(&session.id), Sense::click());
        if response.clicked() && !is_active {
            action = Some(Action::Pin(session.id.clone()));
        }
        x = chip.right() + 8.0 * s;
    }
    action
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
