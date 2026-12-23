//! Системный индикатор громкости. Клавиши до Windows не доходят, см. [`super::volume_keys`], но
//! кнопки гарнитуры, часть ноутбуков и окна администратора идут мимо хука, и индикатор всплывает.
//!
//! Это окно Проводника, и в нем же Windows показывает яркость. Поэтому прячем его, только пока
//! меняется громкость, а потом возвращаем. Окну задается пустая область рисования: оно остается на
//! месте, но его не видно, и мышь его не замечает.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, GetWindowRgn, HRGN, NULLREGION, SetWindowRgn,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_SHOW, FindWindowExW, GWL_EXSTYLE, GetClassNameW, GetMessageW, GetWindowLongPtrW,
    GetWindowTextLengthW, IsWindowVisible, KillTimer, MSG, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetTimer, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_TIMER,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{Error, PCWSTR, Result, w};

use super::volume::Message;

/// Windows 11. Такого же класса Alt+Tab и представление задач, но у них есть заголовок.
const NEW_CLASS: PCWSTR = w!("XamlExplorerHostIslandWindow");
/// Windows 10.
const OLD_CLASS: PCWSTR = w!("NativeHWNDHost");
const OLD_CHILD: PCWSTR = w!("DirectUIHWND");

/// Сообщение своему потоку: громкость поменялась.
const VOLUME_CHANGED: u32 = WM_APP;
/// Сколько индикатор спрятан после смены громкости. Сам он висит около двух секунд.
const HIDE_FOR: Duration = Duration::from_secs(3);
/// Если индикатор все еще на экране, ждем дальше, но не вечно.
const HIDE_AT_MOST: Duration = Duration::from_secs(10);
const CHECK_EVERY_MS: u32 = 500;

/// Пока островок скрыт, громкость показывает Windows.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// Ноль, пока поток не готов принимать сообщения.
static THREAD: AtomicU32 = AtomicU32::new(0);
static OUTBOX: OnceLock<Sender<Message>> = OnceLock::new();
/// Адреса окон, которые сейчас спрятаны.
static HIDDEN: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// Когда громкость менялась последний раз.
static CHANGED_AT: Mutex<Option<Instant>> = Mutex::new(None);

pub(super) fn enable(enable: bool) {
    ENABLED.store(enable, Ordering::Relaxed);
    if !enable {
        restore();
    }
}

/// Можно звать из любого потока, в том числе из обработчиков Windows.
pub(super) fn volume_changed() {
    let thread = THREAD.load(Ordering::Relaxed);
    if thread != 0 && ENABLED.load(Ordering::Relaxed) {
        // SAFETY: указателей в сообщении нет. Ошибка значит, что поток завершился.
        let _ = unsafe { PostThreadMessageW(thread, VOLUME_CHANGED, WPARAM(0), LPARAM(0)) };
    }
}

pub(super) fn run(outbox: Sender<Message>) -> Result<()> {
    // Поток запускается один раз, поэтому место точно свободно.
    let _ = OUTBOX.set(outbox);
    restore_forgotten();
    let mut message = MSG::default();
    // SAFETY: `message` живет дольше вызовов, `on_show` до конца программы.
    unsafe {
        // Очередь сообщений появляется у потока после первого обращения к ней.
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
        let hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(on_show),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        if hook.is_invalid() {
            // Без событий индикатор прячется, только если он уже появлялся.
            tracing::warn!(error = %Error::from_thread(), "появление окон не отслеживается");
        }
        let mut timer = 0;
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            match message.message {
                VOLUME_CHANGED => {
                    *lock(&CHANGED_AT) = Some(Instant::now());
                    windows().into_iter().for_each(hide);
                    if timer == 0 {
                        timer = SetTimer(None, 0, CHECK_EVERY_MS, None);
                    }
                }
                WM_TIMER if can_restore() => {
                    *lock(&CHANGED_AT) = None;
                    restore();
                    let _ = KillTimer(None, timer);
                    timer = 0;
                }
                _ => {}
            }
        }
        let _ = UnhookWinEvent(hook);
    }
    Ok(())
}

/// Возвращает все спрятанное. Зовется и перед выходом: окно чужое и останется спрятанным без нас.
pub(crate) fn restore() {
    for window in lock(&HIDDEN).drain(..) {
        set_region(HWND(window as _), None);
    }
}

/// Если прошлый запуск оборвался, индикатор мог остаться спрятанным.
fn restore_forgotten() {
    for window in windows() {
        if is_hidden(window) {
            tracing::info!("возвращаю индикатор, спрятанный прошлым запуском");
            set_region(window, None);
        }
    }
}

fn can_restore() -> bool {
    let passed = lock(&CHANGED_AT).map_or(HIDE_AT_MOST, |at| at.elapsed());
    let on_screen = || lock(&HIDDEN).iter().any(|&w| is_on_screen(HWND(w as _)));
    passed >= HIDE_AT_MOST || passed >= HIDE_FOR && !on_screen()
}

unsafe extern "system" fn on_show(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    let recent = lock(&CHANGED_AT).is_some_and(|at| at.elapsed() < HIDE_FOR);
    if object == OBJID_WINDOW.0 && child == 0 && recent && is_indicator(window) {
        hide(window);
    }
}

fn hide(window: HWND) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let mut hidden = lock(&HIDDEN);
    if !hidden.contains(&(window.0 as isize)) {
        // SAFETY: чисел достаточно, указателей нет.
        let empty = unsafe { CreateRectRgn(0, 0, 0, 0) };
        if !set_region(window, Some(empty)) {
            return;
        }
        hidden.push(window.0 as isize);
    }
    drop(hidden);
    // Windows хотела показать громкость, значит, вместо нее должен показать островок.
    if is_on_screen(window)
        && let Some(outbox) = OUTBOX.get()
    {
        let _ = outbox.send(Message::IndicatorHidden);
    }
}

/// Паника в другом потоке данные здесь не портит.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `None` возвращает окну обычный вид.
fn set_region(window: HWND, region: Option<HRGN>) -> bool {
    // SAFETY: если окна уже нет, вернется ноль. При успехе областью владеет система.
    unsafe {
        if SetWindowRgn(window, region, true) != 0 {
            return true;
        }
        tracing::warn!(error = %Error::from_thread(), "вид индикатора не изменен");
        if let Some(region) = region {
            let _ = DeleteObject(region.into());
        }
    }
    false
}

fn is_hidden(window: HWND) -> bool {
    // SAFETY: область своя и удаляется здесь же.
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        let kind = GetWindowRgn(window, region);
        let _ = DeleteObject(region.into());
        kind == NULLREGION
    }
}

/// Все окна, в которых Windows может показать громкость.
fn windows() -> Vec<HWND> {
    let mut found = Vec::new();
    for class in [NEW_CLASS, OLD_CLASS] {
        let mut previous = None;
        // `EnumWindows` окна Проводника поверх остальных не перечисляет.
        // SAFETY: строка с классом живет всю программу.
        while let Ok(window) = unsafe { FindWindowExW(None, previous, class, None) } {
            if is_indicator(window) {
                found.push(window);
            }
            previous = Some(window);
        }
    }
    if found.is_empty() {
        tracing::debug!("окна индикатора громкости нет");
    }
    found
}

fn is_indicator(window: HWND) -> bool {
    let mut name = [0; 64];
    // SAFETY: буфер живет дольше вызова, а если окна уже нет, функции вернут нули.
    unsafe {
        let length = GetClassNameW(window, &mut name) as usize;
        let class = &name[..length];
        if class == NEW_CLASS.as_wide() {
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            let title = GetWindowTextLengthW(window);
            let needed = (WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW).0;
            let fits = title == 0 && style & needed == needed;
            tracing::debug!(
                fits,
                title,
                style = format!("{style:#x}"),
                "окно Проводника"
            );
            fits
        } else {
            class == OLD_CLASS.as_wide()
                && FindWindowExW(Some(window), None, OLD_CHILD, None).is_ok()
        }
    }
}

fn is_on_screen(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    // SAFETY: `cloaked` живет дольше вызова, размер указан его же.
    unsafe {
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of_val(&cloaked) as u32,
        );
        IsWindowVisible(window).as_bool() && cloaked == 0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use windows::Win32::Foundation::{LRESULT, RECT};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_SHOWNOACTIVATE,
        ShowWindow, WINDOW_EX_STYLE, WNDCLASSW, WS_POPUP,
    };

    use super::*;

    unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(w, m, a, b) }
    }

    fn window(title: PCWSTR, style: WINDOW_EX_STYLE) -> HWND {
        let place = RECT::default();
        unsafe {
            let module = GetModuleHandleW(None).unwrap();
            let window = CreateWindowExW(
                style,
                NEW_CLASS,
                title,
                WS_POPUP,
                place.left,
                place.top,
                200,
                50,
                None,
                None,
                Some(module.into()),
                None,
            )
            .unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            window
        }
    }

    #[test]
    fn only_the_indicator_is_hidden_and_it_comes_back() {
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: GetModuleHandleW(None).unwrap().into(),
                lpszClassName: NEW_CLASS,
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
        }
        let style = WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let indicator = window(w!(""), style);
        let others = [
            window(w!("Task Switching"), style),
            window(w!(""), WS_EX_TOPMOST),
        ];
        let (outbox, inbox) = channel();
        OUTBOX.set(outbox).unwrap();

        let found = windows();
        assert!(found.contains(&indicator));
        assert!(others.iter().all(|other| !found.contains(other)));

        hide(indicator);
        assert!(is_hidden(indicator));
        assert!(matches!(inbox.try_recv(), Ok(Message::IndicatorHidden)));
        restore();
        assert!(!is_hidden(indicator));

        // Островок скрыт: громкость показывает Windows.
        enable(false);
        hide(indicator);
        assert!(!is_hidden(indicator));
        enable(true);

        // Прошлый запуск оборвался.
        hide(indicator);
        lock(&HIDDEN).clear();
        restore_forgotten();
        assert!(!is_hidden(indicator));

        for window in others.into_iter().chain([indicator]) {
            unsafe { DestroyWindow(window).unwrap() };
        }
    }
}
