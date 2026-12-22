//! Развернутый вид: трек, таймлайн, управление, громкость, выбор источника.

use std::time::Duration;

use eframe::egui::{Align2, Color32, CornerRadius, FontId, Painter, Rect, Sense, Ui, pos2, vec2};
use island_core::{Command, MediaSession, PlaybackStatus, Volume};

use super::{Action, Frame, cover, icons, text, track_bar};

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

/// Нота это громкость выбранного источника, динамик это общая громкость системы.
fn volumes(ui: &Ui, frame: &Frame<'_>, area: Rect) -> Option<Action> {
    let session = frame.state.active_session();
    let source = session.and_then(|s| Some((&s.id, s.volume?)));
    let system = frame.state.volume();
    // Два ползунка стоят друг над другом, а один по центру строки с кнопками.
    let shift = if source.is_some() && system.is_some() {
        11.0
    } else {
        0.0
    };
    let source = source.and_then(|(id, volume)| {
        let level = slider(
            ui,
            frame,
            area,
            "source_volume",
            -shift,
            volume,
            icons::note,
        )?;
        Some(Command::SetSourceVolume(id.clone(), level))
    });
    let system = system.and_then(|volume| {
        let level = slider(ui, frame, area, "volume", shift, volume, icons::speaker)?;
        Some(Command::SetVolume(level))
    });
    source.or(system).map(Action::Command)
}

/// Возвращает новый уровень, если ползунок двигают.
fn slider(
    ui: &Ui,
    frame: &Frame<'_>,
    area: Rect,
    name: &str,
    shift: f32,
    volume: Volume,
    icon: fn(&Painter, Rect, Color32),
) -> Option<f32> {
    let s = frame.scale;
    let y = area.top() + (96.0 + shift) * s;
    let place = Rect::from_center_size(pos2(area.left() + 200.0 * s, y), vec2(14.0, 14.0) * s);
    icon(ui.painter(), place, frame.palette.text_muted);
    let bar = Rect::from_min_max(
        pos2(area.left() + 218.0 * s, y - 3.0 * s),
        pos2(area.right(), y + 3.0 * s),
    );
    let level = if volume.muted { 0.0 } else { volume.level };
    let output = track_bar::show(ui, name, bar, level, true, frame.palette);
    output.dragged.or(output.released)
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
        let font = FontId::proportional(12.0 * s);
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
        ui.painter()
            .rect_filled(chip, CornerRadius::same((height / 2.0) as u8), background);
        ui.painter()
            .galley(chip.center() - galley.size() / 2.0, galley, color);
        let response = ui.interact(chip, ui.scope_id().with(&session.id), Sense::click());
        if response.clicked() && !is_active {
            action = Some(Action::Pin(session.id.clone()));
        }
        x = chip.right() + 8.0 * s;
    }
    action
}

fn button(
    ui: &Ui,
    name: &str,
    rect: Rect,
    color: Color32,
    enabled: bool,
    icon: fn(&Painter, Rect, Color32),
) -> bool {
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
    icon(ui.painter(), rect, color.gamma_multiply(opacity));
    response.clicked()
}

fn format_time(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_formatted_with_hours_only_when_needed() {
        assert_eq!(format_time(Duration::from_secs(65)), "1:05");
        assert_eq!(format_time(Duration::from_secs(3661)), "1:01:01");
    }
}
