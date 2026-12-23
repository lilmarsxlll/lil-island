//! Все, что зависит от ОС. Наружу торчат события, команды, список мониторов и значок в трее.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use island_core::{Command, Event};

#[cfg(any(windows, test))]
mod app_match;
#[cfg(any(windows, test))]
mod cover;
mod demo;
#[cfg(any(windows, test))]
mod favorites;
mod spectrum;
pub mod tray;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod yandex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Настоящие данные Windows.
    #[cfg(windows)]
    Windows,
    /// Выдуманные данные. Работает на любой ОС, нужен для разработки UI.
    Demo,
}

impl Default for Backend {
    #[cfg(windows)]
    fn default() -> Self {
        Self::Windows
    }

    #[cfg(not(windows))]
    fn default() -> Self {
        Self::Demo
    }
}

/// Прямоугольник монитора без панели задач, в физических пикселях.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitor {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// Связь UI с платформой.
pub struct Platform {
    pub events: Receiver<Event>,
    pub commands: Sender<Command>,
}

/// Отправитель событий, который заодно будит UI.
#[derive(Clone)]
pub(crate) struct Emitter {
    events: Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Emitter {
    /// Возвращает `false`, когда UI закрыт и поток пора завершать.
    pub(crate) fn emit(&self, event: Event) -> bool {
        let alive = self.events.send(event).is_ok();
        (self.wake)();
        alive
    }
}

/// Запускает фоновые потоки. `wake` вызывается после каждого события.
pub fn spawn(backend: Backend, wake: impl Fn() + Send + Sync + 'static) -> Platform {
    let (event_tx, events) = channel();
    let (commands, command_rx) = channel();
    let emitter = Emitter {
        events: event_tx,
        wake: Arc::new(wake),
    };
    match backend {
        #[cfg(windows)]
        Backend::Windows => windows::spawn(emitter, command_rx),
        Backend::Demo => demo::spawn(emitter, command_rx),
    }
    Platform { events, commands }
}

/// Возвращает системе то, что островок менял на время работы. Вызывать перед выходом.
pub fn shutdown() {
    #[cfg(windows)]
    windows::indicator::restore();
}

/// Показывает ошибку, из-за которой программа не запустилась, и ждет, пока окно закроют. Там, где
/// программу запускают из терминала, ничего не делает.
pub fn show_error(text: &str) {
    #[cfg(windows)]
    windows::show_error(text);
    #[cfg(not(windows))]
    let _ = text;
}

/// Запускается ли программа вместе с системой. `None`, если настроить это здесь нельзя.
pub fn autostart() -> Option<bool> {
    #[cfg(windows)]
    return Some(windows::autostart::enabled());
    #[cfg(not(windows))]
    return None;
}

/// Включает или выключает запуск вместе с системой.
pub fn set_autostart(on: bool) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    windows::autostart::set(on)?;
    #[cfg(not(windows))]
    let _ = on;
    Ok(())
}

/// Мониторы, основной идет первым. Пустой список значит, что ОС их не сообщает.
pub fn monitors() -> Vec<Monitor> {
    #[cfg(windows)]
    return windows::monitors::list();
    #[cfg(not(windows))]
    return Vec::new();
}

/// Положение курсора в тех же координатах, что и мониторы. `None`, если ОС его не сообщает.
pub fn cursor() -> Option<(i32, i32)> {
    #[cfg(windows)]
    return windows::monitors::cursor();
    #[cfg(not(windows))]
    return None;
}
