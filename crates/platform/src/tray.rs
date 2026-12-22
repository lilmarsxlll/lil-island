//! Значок в трее. В Windows создавать его нужно в потоке окна: сообщения разбирает его цикл.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const TOGGLE: &str = "toggle";
const QUIT: &str = "quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    /// Показать островок или скрыть его.
    Toggle,
    Quit,
}

/// Значок виден, пока живет это значение.
pub struct Tray {
    pub events: Receiver<TrayEvent>,
    toggle: MenuItem,
    _icon: TrayIcon,
}

impl Tray {
    /// `rgba` это квадратная картинка со стороной `side`. `wake` вызывается после события.
    pub fn new(
        rgba: Vec<u8>,
        side: u32,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (sender, events) = channel();
        listen(sender, Arc::new(wake));

        let toggle = MenuItem::with_id(TOGGLE, toggle_text(true), true, None);
        let quit = MenuItem::with_id(QUIT, "Выход", true, None);
        let menu = Menu::with_items(&[&toggle, &PredefinedMenuItem::separator(), &quit])?;
        let icon = TrayIconBuilder::new()
            .with_id("lil-island")
            .with_tooltip("lil-island")
            .with_icon(Icon::from_rgba(rgba, side, side)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        Ok(Self {
            events,
            toggle,
            _icon: icon,
        })
    }

    /// Меняет надпись в меню под текущее состояние.
    pub fn set_island_visible(&self, visible: bool) {
        self.toggle.set_text(toggle_text(visible));
    }
}

fn toggle_text(visible: bool) -> &'static str {
    if visible {
        "Скрыть"
    } else {
        "Показать"
    }
}

/// Левая кнопка по значку делает то же, что первый пункт меню.
fn listen(events: Sender<TrayEvent>, wake: Arc<dyn Fn() + Send + Sync>) {
    let send = move |event| {
        // Ошибка значит, что окно уже закрывается.
        let _ = events.send(event);
        wake();
    };
    let on_click = send.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            on_click(TrayEvent::Toggle);
        }
    }));
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        match event.id().as_ref() {
            TOGGLE => send(TrayEvent::Toggle),
            QUIT => send(TrayEvent::Quit),
            _ => {}
        }
    })));
}
