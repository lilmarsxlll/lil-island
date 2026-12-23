//! Мониторы и курсор: все в физических пикселях общего рабочего стола.

use std::mem::size_of;

use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, MONITORINFOF_PRIMARY, SM_CXSMICON,
};
use windows::core::BOOL;

use crate::Monitor;

pub(crate) fn list() -> Vec<Monitor> {
    let mut found: Vec<(bool, Monitor)> = Vec::new();
    // SAFETY: EnumDisplayMonitors синхронная, указатель на `found` не переживает вызов.
    let ok = unsafe {
        EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut found as isize)).as_bool()
    };
    if !ok {
        tracing::warn!("не удалось получить список мониторов");
    }
    // Сортировка стабильная: основной первым, остальные в порядке ОС.
    found.sort_by_key(|(primary, _)| !primary);
    found.into_iter().map(|(_, monitor)| monitor).collect()
}

pub(crate) fn cursor() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    // SAFETY: `point` живет дольше вызова.
    unsafe { GetCursorPos(&mut point) }
        // Например, поверх всего открылся запрос прав администратора.
        .inspect_err(|error| tracing::debug!(%error, "положение курсора не прочитано"))
        .ok()?;
    Some((point.x, point.y))
}

/// Сторона маленьких иконок при масштабе основного монитора.
pub(crate) fn tray_icon_side() -> u32 {
    // SAFETY: указателей нет. Ноль значит ошибку, тогда подойдет самая маленькая картинка.
    unsafe { GetSystemMetrics(SM_CXSMICON) }.unsigned_abs()
}

unsafe extern "system" fn collect(handle: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
    // SAFETY: сюда приходит указатель, переданный в `list`.
    let found = unsafe { &mut *(found.0 as *mut Vec<(bool, Monitor)>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` валиден, размер заполнен.
    if unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
        let area = info.rcWork;
        found.push((
            info.dwFlags & MONITORINFOF_PRIMARY != 0,
            Monitor {
                left: area.left,
                top: area.top,
                width: area.right - area.left,
                height: area.bottom - area.top,
            },
        ));
    }
    true.into()
}
