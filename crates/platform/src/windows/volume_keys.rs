//! Клавиши громкости. Windows их не видит, поэтому не показывает свой индикатор, а громкость
//! меняет [`super::volume`].

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};
use windows::core::Result;

use super::volume::Message;

/// Пока островок скрыт, клавиши остаются у Windows: иначе громкость не показал бы никто.
static CATCH: AtomicBool = AtomicBool::new(true);

/// Обработчику хука нельзя передать свои данные, поэтому очередь лежит здесь.
static OUTBOX: OnceLock<Sender<Message>> = OnceLock::new();

pub(super) fn catch(catch: bool) {
    CATCH.store(catch, Ordering::Relaxed);
}

pub(super) fn run(outbox: Sender<Message>) -> Result<()> {
    // Поток запускается один раз, поэтому место точно свободно.
    let _ = OUTBOX.set(outbox);
    // SAFETY: `on_key` живет до конца программы, `message` живет дольше вызова.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0)?;
        // Без цикла сообщений Windows не сможет вызвать хук. Сами сообщения не нужны.
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
        UnhookWindowsHookEx(hook)
    }
}

/// Отвечать надо быстро: пока функция работает, ждет весь ввод с клавиатуры, а медленный хук
/// Windows отключает.
unsafe extern "system" fn on_key(code: i32, event: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && CATCH.load(Ordering::Relaxed) {
        // SAFETY: при `HC_ACTION` здесь указатель на описание клавиши.
        let key = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
        let pressed = matches!(event.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if handle(VIRTUAL_KEY(key.vkCode as u16), pressed) {
            return LRESULT(1);
        }
    }
    // SAFETY: передаем дальше то, что получили.
    unsafe { CallNextHookEx(None, code, event, data) }
}

/// `true`, если клавиша наша и Windows ее видеть не должна.
fn handle(key: VIRTUAL_KEY, pressed: bool) -> bool {
    let message = match key {
        VK_VOLUME_UP => Message::Step(1),
        VK_VOLUME_DOWN => Message::Step(-1),
        VK_VOLUME_MUTE => Message::ToggleMute,
        _ => return false,
    };
    // Если поток громкости завершился, клавиши должны работать без нас.
    !pressed
        || OUTBOX
            .get()
            .is_some_and(|outbox| outbox.send(message).is_ok())
}
