//! Кнопка "Нравится" в приложении Яндекс Музыки. Вход в аккаунт и токен не нужны: лайк ставит само
//! приложение, а мы только нажимаем его кнопку.
//!
//! Приложение это страница в Chromium, и ее кнопки подписаны для программ чтения с экрана. Тот же
//! интерфейс (MSAA, `IAccessible`) говорит, стоит ли лайк. Нажать можно и в свернутом окне, фокус
//! ввода при этом никуда не уходит.

use std::collections::VecDeque;
use std::time::{Duration, Instant};
use std::{ptr, thread};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Variant::{VARIANT, VT_DISPATCH, VT_I4};
use windows::Win32::UI::Accessibility::{
    AccessibleChildren, AccessibleObjectFromWindow, IAccessible, ROLE_SYSTEM_DOCUMENT,
    ROLE_SYSTEM_PUSHBUTTON,
};
use windows::Win32::UI::Controls::{STATE_SYSTEM_PRESSED, STATE_SYSTEM_UNAVAILABLE};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsHungAppWindow, OBJID_CLIENT,
};
use windows::core::{BOOL, BSTR, Interface as _, Result};

use super::mixer;
use crate::yandex;

/// Так приложение подписывает плеер и кнопку в нем на русском, казахском, английском и узбекском.
const PLAYER: [&str; 3] = ["Плеер", "Player", "Pleyer"];
const LIKE: [&str; 4] = ["Нравится", "Ұнайды", "Like", "Yoqadi"];

/// Запрос объекта с этим номером говорит Chromium, что страницу будут читать.
const READER: u32 = 1;
/// Сколько ждать, пока страница расскажет о переменах.
const SETTLE: Duration = Duration::from_millis(100);
/// Сколько искать кнопку: после первого обращения страница готовится не сразу.
const FIND_TIMEOUT: Duration = Duration::from_secs(1);
/// Сколько ждать лайка после нажатия.
const PRESS_TIMEOUT: Duration = Duration::from_secs(3);
/// Плеер лежит близко к корню страницы. Если его там нет, всю страницу не обходим.
const NODES: usize = 2000;

struct Button {
    node: IAccessible,
    liked: bool,
}

impl Button {
    /// `None`, если кнопка не работает, например во время рекламы, или про нее известно не все.
    fn new(node: IAccessible) -> Option<Self> {
        // Пока у кнопки нет описания действия, страница прислала не все, и нажатую кнопку было бы
        // не отличить от обычной.
        if action(&node).is_empty() {
            return None;
        }
        // SAFETY: COM инициализирован в этом потоке.
        let state = number(unsafe { node.get_accState(&itself()) });
        let liked = state & STATE_SYSTEM_PRESSED.0 != 0;
        (state & STATE_SYSTEM_UNAVAILABLE.0 == 0).then_some(Self { node, liked })
    }
}

/// Стоит ли лайк на треке с таким названием. `None`, если его кнопки не видно.
pub(super) fn read(title: &str) -> Option<bool> {
    find(title).map(|button| button.liked)
}

/// Нажимает на кнопку, если лайк не такой, как надо. Возвращает, что вышло на самом деле.
pub(super) fn set(title: &str, liked: bool) -> Option<bool> {
    let mut button = find(title)?;
    if button.liked != liked {
        // SAFETY: COM инициализирован в этом потоке.
        unsafe { button.node.accDoDefaultAction(&itself()) }
            .inspect_err(|error| tracing::warn!(%error, "кнопка лайка не нажалась"))
            .ok()?;
        // Второй раз не нажимаем: приложение может ответить не сразу, и лайк бы снялся обратно.
        let pressed_at = Instant::now();
        while button.liked != liked && pressed_at.elapsed() < PRESS_TIMEOUT {
            button = find(title)?;
        }
    }
    Some(button.liked)
}

fn find(title: &str) -> Option<Button> {
    let window = window()?;
    let started_at = Instant::now();
    loop {
        if let Some(page) = page(window) {
            wake(&page);
            thread::sleep(SETTLE);
            // Пока окно отстает от музыки, в нем еще прежний трек.
            if let Some((like, labels)) = player(page)
                && labels.iter().any(|label| yandex::same_text(label, title))
                && let Some(button) = Button::new(like)
            {
                return Some(button);
            }
        }
        if started_at.elapsed() > FIND_TIMEOUT {
            return None;
        }
    }
}

/// Кнопка лайка в плеере и все подписи рядом с ней, среди них название трека.
fn player(page: IAccessible) -> Option<(IAccessible, Vec<String>)> {
    let mut found = None;
    search(page, |node| {
        if PLAYER.contains(&&*name(node)) {
            let mut like = None;
            let mut labels = Vec::new();
            search(node.clone(), |node| {
                let name = name(node);
                if LIKE.contains(&&*name) && role(node) == ROLE_SYSTEM_PUSHBUTTON {
                    like = Some(node.clone());
                }
                labels.push(name);
                false
            });
            found = like.map(|like| (like, labels));
        }
        found.is_some()
    });
    found
}

/// Обходит дерево в ширину, чтобы найти плеер раньше, чем длинные списки треков.
fn search(root: IAccessible, mut found: impl FnMut(&IAccessible) -> bool) -> Option<IAccessible> {
    let mut queue = VecDeque::from([root]);
    for _ in 0..NODES {
        let node = queue.pop_front()?;
        if found(&node) {
            return Some(node);
        }
        queue.extend(children(&node));
    }
    None
}

fn window() -> Option<HWND> {
    unsafe extern "system" fn check(window: HWND, found: LPARAM) -> BOOL {
        let matches = is_player(window);
        if matches {
            // SAFETY: сюда приходит указатель, переданный в `EnumWindows` ниже.
            unsafe { *(found.0 as *mut Option<HWND>) = Some(window) };
        }
        (!matches).into()
    }
    let mut found = None;
    // SAFETY: `EnumWindows` синхронная, указатель на `found` не переживает вызов. Когда окно нашлось,
    // перебор остановлен, и это тоже считается ошибкой.
    let _ = unsafe { EnumWindows(Some(check), LPARAM(&raw mut found as isize)) };
    found
}

/// Главное окно приложения. Свернутое и спрятанное тоже подходит.
fn is_player(window: HWND) -> bool {
    let mut class = [0; 32];
    let mut process = 0;
    // SAFETY: буферы живут дольше вызовов. Зависшее окно заставило бы ждать и нас.
    let length = unsafe {
        GetWindowThreadProcessId(window, Some(&mut process));
        if IsHungAppWindow(window).as_bool() {
            return false;
        }
        GetClassNameW(window, &mut class)
    };
    String::from_utf16_lossy(&class[..length as usize]) == "Chrome_WidgetWin_1"
        && mixer::process(process).is_ok_and(|process| yandex::is_source(process.name(), ""))
}

/// Страница внутри окна.
fn page(window: HWND) -> Option<IAccessible> {
    let object = |id| -> Result<IAccessible> {
        let mut object = ptr::null_mut();
        // SAFETY: при удаче Windows отдает указатель на интерфейс, который мы запросили.
        unsafe {
            AccessibleObjectFromWindow(window, id, &IAccessible::IID, &mut object)?;
            Ok(IAccessible::from_raw(object))
        }
    };
    // Самого объекта у Chromium нет, ему важен только вопрос.
    let _ = object(READER);
    let root = object(OBJID_CLIENT.0 as u32)
        .inspect_err(|error| tracing::debug!(%error, "окно плеера не ответило"))
        .ok()?;
    search(root, |node| role(node) == ROLE_SYSTEM_DOCUMENT)
}

/// Свернутая страница не рассказывает о переменах, пока над ней не выполнят какое-нибудь действие.
/// Записать в страницу значение нельзя, поэтому это действие ничего в ней не меняет.
fn wake(page: &IAccessible) {
    // Без вопроса про действие Chromium не сообщает, нажаты ли кнопки.
    action(page);
    // SAFETY: COM инициализирован в этом потоке.
    if let Err(error) = unsafe { page.put_accValue(&itself(), &BSTR::from(" ")) } {
        tracing::debug!(%error, "страница плеера не обновилась");
    }
}

/// Сам объект, а не его часть.
fn itself() -> VARIANT {
    VARIANT::from(0)
}

fn name(node: &IAccessible) -> String {
    // SAFETY: COM инициализирован в этом потоке. Ошибка значит, что имени нет.
    text(unsafe { node.get_accName(&itself()) })
}

fn action(node: &IAccessible) -> String {
    // SAFETY: COM инициализирован в этом потоке. Ошибка значит, что действия нет.
    text(unsafe { node.get_accDefaultAction(&itself()) })
}

fn role(node: &IAccessible) -> u32 {
    // SAFETY: COM инициализирован в этом потоке.
    number(unsafe { node.get_accRole(&itself()) })
}

fn text(value: Result<BSTR>) -> String {
    value.map_or_else(|_| String::new(), |text| String::from_utf16_lossy(&text))
}

/// Ноль, если узел уже исчез или ответил не числом.
fn number(value: Result<VARIANT>) -> u32 {
    value.map_or(0, |value| {
        // SAFETY: поле читаем, только если в нем лежит число.
        unsafe {
            let value = &value.Anonymous.Anonymous;
            if value.vt == VT_I4 {
                value.Anonymous.lVal as u32
            } else {
                0
            }
        }
    })
}

fn children(node: &IAccessible) -> Vec<IAccessible> {
    // SAFETY: COM инициализирован, `AccessibleChildren` заполняет не больше, чем есть места.
    unsafe {
        let count = node.accChildCount().unwrap_or(0).max(0) as usize;
        let mut children = vec![VARIANT::default(); count];
        let mut filled = 0;
        if count == 0 || AccessibleChildren(node, 0, &mut children, &mut filled).is_err() {
            return Vec::new();
        }
        children
            .iter()
            .take(filled as usize)
            .map(|child| &child.Anonymous.Anonymous)
            .filter(|child| child.vt == VT_DISPATCH)
            .filter_map(|child| child.Anonymous.pdispVal.as_ref()?.cast().ok())
            .collect()
    }
}
