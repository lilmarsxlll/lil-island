//! Свернутые виды: часы, медиа, громкость, уведомление.

use std::ops::RangeInclusive;

use eframe::egui::{Align2, Color32, Rect, Ui, pos2, vec2};
use island_core::PlaybackStatus;

use super::{Frame, cover, format_time, icons, text, track_bar, visualizer};

/// Какие размеры можно выбрать в окне настроек, до умножения на масштаб.
pub const COMPACT_WIDTH: RangeInclusive<f32> = 240.0..=600.0;
pub const COMPACT_HEIGHT: RangeInclusive<f32> = 28.0..=80.0;
/// Сколько места надо оставить названию. Если его меньше, визуализатор не показывается.
const TITLE: f32 = 40.0;

pub fn clock(ui: &Ui, frame: &Frame<'_>, rect: Rect) {
    text(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        &frame.clock,
        16.0 * frame.scale,
        frame.palette.text,
        rect.width(),
    );
}

pub fn media(ui: &Ui, frame: &Frame<'_>, rect: Rect) {
    let Some(session) = frame.state.active_session() else {
        return;
    };
    let s = frame.scale;
    let painter = ui.painter();
    let y = rect.center().y;

    // Обложка растет вместе с островком.
    let side = rect.height() - 12.0 * s;
    let place = Rect::from_center_size(
        pos2(rect.left() + 8.0 * s + side / 2.0, y),
        vec2(side, side),
    );
    let radius = side * 0.29;
    if session.status == PlaybackStatus::Playing {
        cover(ui, frame, place, radius, Color32::WHITE);
    } else {
        // На паузе обложка темнеет, поверх нее значок.
        cover(ui, frame, place, radius, Color32::from_gray(110));
        icons::with_shadow(
            painter,
            icons::pause,
            place.shrink(radius),
            frame.palette.text,
        );
    }

    let clock = text(
        painter,
        pos2(rect.right() - 16.0 * s, y),
        Align2::RIGHT_CENTER,
        &frame.clock,
        13.0 * s,
        frame.palette.text_muted,
        48.0 * s,
    );
    let gap = 10.0 * s;
    let mut right = clock.left() - gap;
    // Без длительности (радио, стримы) позиция ничего не говорит.
    if let Some(duration) = session.duration.filter(|d| !d.is_zero()) {
        let position = format_time(session.position_at(frame.now));
        // Цвет акцента, чтобы не путать время трека с часами.
        let time = text(
            painter,
            pos2(right, y),
            Align2::RIGHT_CENTER,
            &format!("{position}/{}", format_time(duration)),
            13.0 * s,
            frame.palette.accent,
            // С часами, как у подкастов, строка вдвое длиннее.
            112.0 * s,
        );
        right = time.left() - gap;
    }
    let left = place.right() + 8.0 * s;
    let bars =
        Align2::RIGHT_CENTER.anchor_size(pos2(right, y), vec2(34.0 * s, rect.height() / 2.0));
    if bars.left() - gap - left >= TITLE * s {
        visualizer::paint(painter, bars, frame.state.bars(), frame.palette);
        right = bars.left() - gap;
    }
    // Названию достается все, что осталось.
    text(
        painter,
        pos2(left, y),
        Align2::LEFT_CENTER,
        session.display_title(),
        14.0 * s,
        frame.palette.text,
        (right - left).max(0.0),
    );
}

pub fn volume(ui: &Ui, frame: &Frame<'_>, rect: Rect) {
    let Some(volume) = frame.state.volume() else {
        return;
    };
    let s = frame.scale;
    let level = if volume.muted { 0.0 } else { volume.level };
    let y = rect.center().y;

    let icon = Rect::from_center_size(pos2(rect.left() + 22.0 * s, y), vec2(14.0, 14.0) * s);
    icons::with_shadow(ui.painter(), icons::speaker, icon, frame.palette.text);
    let bar = Rect::from_min_max(
        pos2(rect.left() + 40.0 * s, y - 3.0 * s),
        pos2(rect.right() - 56.0 * s, y + 3.0 * s),
    );
    track_bar::paint(ui.painter(), bar, level, frame.palette);
    text(
        ui.painter(),
        pos2(rect.right() - 16.0 * s, y),
        Align2::RIGHT_CENTER,
        &format!("{:.0}%", level * 100.0),
        13.0 * s,
        frame.palette.text_muted,
        40.0 * s,
    );
}

pub fn notification(ui: &Ui, frame: &Frame<'_>, rect: Rect) {
    let Some(notification) = frame.state.notification() else {
        return;
    };
    let s = frame.scale;
    let left = rect.left() + 24.0 * s;
    let width = rect.width() - 48.0 * s;
    text(
        ui.painter(),
        pos2(left, rect.center().y - 10.0 * s),
        Align2::LEFT_CENTER,
        &format!("{}: {}", notification.app_name, notification.title),
        14.0 * s,
        frame.palette.text,
        width,
    );
    text(
        ui.painter(),
        pos2(left, rect.center().y + 10.0 * s),
        Align2::LEFT_CENTER,
        &notification.body,
        13.0 * s,
        frame.palette.text_muted,
        width,
    );
}
