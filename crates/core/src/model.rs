//! Данные, которыми обмениваются платформа и UI.
//!
//! Платформа шлет в UI [`Event`], UI отвечает платформе [`Command`].

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Источник медиа. В Windows это AppUserModelId, например `Spotify.exe`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
}

/// Что источник разрешает делать. Каждый плеер решает это сам.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Controls {
    pub toggle: bool,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
}

/// Квадратная обложка в RGBA, 4 байта на пиксель.
#[derive(Clone, PartialEq, Eq)]
pub struct Cover {
    pub side: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Cover {
    /// Без пикселей, иначе они зальют весь лог.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cover({0}x{0})", self.side)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaSession {
    pub id: SourceId,
    /// Имя источника для показа: "Яндекс Музыка", "Firefox".
    pub source_name: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Cover>>,
    pub status: PlaybackStatus,
    /// Скорость воспроизведения, обычно 1.0.
    pub rate: f64,
    /// Позиция на момент `updated_at`. Текущую считает [`MediaSession::position_at`].
    pub position: Duration,
    /// `None` у потоков без длительности (радио, стримы).
    pub duration: Option<Duration>,
    pub updated_at: Instant,
    pub controls: Controls,
    /// `None`, если для источника "Избранное" не поддерживается.
    pub favorite: Option<bool>,
    /// Громкость самого источника, без учета общей. `None`, если он еще не выводил звук.
    pub volume: Option<Volume>,
}

impl MediaSession {
    /// Источники сообщают позицию редко, поэтому между обновлениями ее досчитываем сами.
    pub fn position_at(&self, now: Instant) -> Duration {
        let position = match self.status {
            PlaybackStatus::Playing => {
                let elapsed = now.saturating_duration_since(self.updated_at);
                self.position + elapsed.mul_f64(self.rate)
            }
            PlaybackStatus::Paused | PlaybackStatus::Stopped => self.position,
        };
        self.duration.map_or(position, |d| position.min(d))
    }

    /// Меняет статус и скорость так, чтобы позиция не прыгнула: источник не обязан прислать
    /// новую позицию вместе с паузой.
    pub fn set_playback(&mut self, status: PlaybackStatus, rate: f64, now: Instant) {
        self.position = self.position_at(now);
        self.updated_at = now;
        self.status = status;
        // Некоторые плееры присылают 0 или мусор даже во время воспроизведения.
        self.rate = if (0.05..=16.0).contains(&rate) {
            rate
        } else {
            1.0
        };
    }

    pub fn set_position(&mut self, position: Duration, now: Instant) {
        self.position = position;
        self.updated_at = now;
    }

    /// Название трека, а если источник его не сообщил, то имя источника.
    pub fn display_title(&self) -> &str {
        if self.title.is_empty() {
            &self.source_name
        } else {
            &self.title
        }
    }

    /// Доля проигранного от 0.0 до 1.0.
    pub fn progress_at(&self, now: Instant) -> Option<f32> {
        let duration = self.duration.filter(|d| !d.is_zero())?;
        Some(self.position_at(now).as_secs_f32() / duration.as_secs_f32())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaSnapshot {
    pub sessions: Vec<MediaSession>,
    /// Источник, который текущим считает сама ОС.
    pub current: Option<SourceId>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volume {
    /// От 0.0 до 1.0.
    pub level: f32,
    pub muted: bool,
}

/// Сколько полос у визуализатора.
pub const BARS: usize = 8;
/// Высота полос от 0.0 до 1.0: слева басы, справа верхние частоты.
pub type Bars = [f32; BARS];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: u32,
    pub app_name: String,
    pub title: String,
    pub body: String,
}

/// Вход в Яндекс Музыку. Нужен для лайков, только если их не поставить в самом приложении.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Account {
    #[default]
    SignedOut,
    /// Просим у Яндекса код.
    Connecting,
    /// Ждем, пока пользователь введет код на странице Яндекса.
    Confirming {
        code: String,
        url: String,
    },
    SignedIn,
    /// Войти не вышло. Внутри объяснение для пользователя.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Media(MediaSnapshot),
    Volume(Volume),
    /// Нажали клавишу громкости, или свой индикатор хотела показать система. Уровень надо показать, даже если он уже на пределе.
    VolumeKey,
    /// Как сейчас звучит то, что просили слушать через [`Command::Listen`].
    Bars(Bars),
    Account(Account),
    Notification(Notification),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    TogglePlayPause(SourceId),
    Next(SourceId),
    Previous(SourceId),
    Seek(SourceId, Duration),
    SetFavorite(SourceId, bool),
    /// Общая громкость системы.
    SetVolume(f32),
    /// Громкость одного источника.
    SetSourceVolume(SourceId, f32),
    /// Забирать ли клавиши громкости у системы. Пока они у нас, ее индикатор не появляется.
    CatchVolumeKeys(bool),
    /// Чей звук показывать в визуализаторе. `None`, пока он не нужен.
    Listen(Option<SourceId>),
    /// Войти в Яндекс Музыку. Если вход уже начат, снова открыть страницу с кодом.
    SignIn,
    /// Выйти или отменить начатый вход.
    SignOut,
}
