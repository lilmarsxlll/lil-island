//! Значок в трее. В Windows создавать его нужно в потоке окна: сообщения разбирает его цикл.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const TOGGLE: &str = "toggle";
const QUIT: &str = "quit";
const SIZE: &str = "size";
const ANIMATION: &str = "animation";
const COLOR: &str = "color";
const ACCOUNT: &str = "account";
const AUTOSTART: &str = "autostart";
/// После двоеточия идут проценты.
const TRANSPARENCY: &str = "transparency:";
/// Шаг выбора прозрачности в меню, в процентах.
const TRANSPARENCY_STEP: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    /// Показать островок или скрыть его.
    Toggle,
    /// Прозрачность фона в процентах, от 0 до 100.
    Transparency(u8),
    /// Открыть окно с размером островка.
    Size,
    /// Открыть окно с плавностью анимаций.
    Animation,
    /// Открыть окно с цветами.
    Color,
    /// Открыть окно со входом в Яндекс Музыку.
    Account,
    /// Включить или выключить запуск вместе с системой.
    Autostart,
    Quit,
}

/// Значок виден, пока живет это значение.
pub struct Tray {
    pub events: Receiver<TrayEvent>,
    toggle: MenuItem,
    /// Пункты выбора прозрачности и их проценты.
    transparency: Vec<(u8, CheckMenuItem)>,
    /// `None`, если автозапуска в этой системе нет.
    autostart: Option<CheckMenuItem>,
    /// Нужен, только чтобы значок не пропал.
    _icon: TrayIcon,
}

impl Tray {
    /// `rgba` это квадратная картинка со стороной `side`. `transparency` и `autostart`
    /// отмечаются в меню, а если `autostart` нет, то нет и такого пункта. `wake` вызывается после
    /// события.
    pub fn new(
        rgba: Vec<u8>,
        side: u32,
        transparency: u8,
        autostart: Option<bool>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (sender, events) = channel();
        listen(sender, Arc::new(wake));

        let toggle = MenuItem::with_id(TOGGLE, toggle_text(true), true, None);
        let quit = MenuItem::with_id(QUIT, "Выход", true, None);
        let levels = transparency_items(transparency);
        let choices: Vec<&dyn IsMenuItem> = levels
            .iter()
            .map(|(_, item)| item as &dyn IsMenuItem)
            .collect();
        let settings = Submenu::with_items(
            "Настройки",
            true,
            &[
                &Submenu::with_items("Прозрачность", true, &choices)?,
                // Ползунков в меню трея не бывает, поэтому они в отдельных окнах.
                &MenuItem::with_id(SIZE, "Размер островка", true, None),
                &MenuItem::with_id(ANIMATION, "Анимации", true, None),
                &MenuItem::with_id(COLOR, "Цвет", true, None),
                &MenuItem::with_id(ACCOUNT, "Яндекс Музыка", true, None),
            ],
        )?;
        let autostart = autostart.map(|on| {
            CheckMenuItem::with_id(AUTOSTART, "Запускать вместе с Windows", true, on, None)
        });
        if let Some(item) = &autostart {
            settings.append(item)?;
        }
        let menu =
            Menu::with_items(&[&toggle, &settings, &PredefinedMenuItem::separator(), &quit])?;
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
            transparency: levels,
            autostart,
            _icon: icon,
        })
    }

    /// Меняет надпись в меню под текущее состояние.
    pub fn set_island_visible(&self, visible: bool) {
        self.toggle.set_text(toggle_text(visible));
    }

    /// Оставляет в меню одну галочку. Вызывать после каждого выбора: нажатый пункт меню
    /// переключает только свою.
    pub fn set_transparency(&self, percent: u8) {
        for (level, item) in &self.transparency {
            item.set_checked(*level == percent);
        }
    }

    /// Вызывать после каждого нажатия: галочка переключается сама, даже если включить не вышло.
    pub fn set_autostart(&self, on: bool) {
        if let Some(item) = &self.autostart {
            item.set_checked(on);
        }
    }
}

/// Сторона значка в трее в пикселях. Картинку этого размера системе не придется сжимать самой.
pub fn icon_side() -> u32 {
    #[cfg(windows)]
    return crate::windows::monitors::tray_icon_side();
    #[cfg(not(windows))]
    return 48;
}

/// Если в файле настроек стоит промежуточное значение, галочки не будет ни у кого.
fn transparency_items(current: u8) -> Vec<(u8, CheckMenuItem)> {
    (0..=100)
        .step_by(TRANSPARENCY_STEP)
        .map(|level| {
            let id = format!("{TRANSPARENCY}{level}");
            let checked = level == current;
            let item = CheckMenuItem::with_id(id, format!("{level}%"), true, checked, None);
            (level, item)
        })
        .collect()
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
        if let Some(event) = menu_event(event.id().as_ref()) {
            send(event);
        }
    })));
}

fn menu_event(id: &str) -> Option<TrayEvent> {
    match id {
        TOGGLE => Some(TrayEvent::Toggle),
        QUIT => Some(TrayEvent::Quit),
        SIZE => Some(TrayEvent::Size),
        ANIMATION => Some(TrayEvent::Animation),
        COLOR => Some(TrayEvent::Color),
        ACCOUNT => Some(TrayEvent::Account),
        AUTOSTART => Some(TrayEvent::Autostart),
        _ => {
            let percent = id.strip_prefix(TRANSPARENCY)?.parse().ok()?;
            Some(TrayEvent::Transparency(percent))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_transparency_item_reports_its_own_level() {
        let items = transparency_items(30);
        let levels: Vec<u8> = items.iter().map(|(level, _)| *level).collect();
        assert_eq!(levels, [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100]);
        for (level, item) in items {
            let event = menu_event(item.id().as_ref());
            assert_eq!(event, Some(TrayEvent::Transparency(level)));
            assert_eq!(item.is_checked(), level == 30, "{level}");
        }
    }
}
