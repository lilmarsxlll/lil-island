//! Логика виджета без привязки к ОС и UI: модели, события, команды, состояние, настройки.

pub mod config;
pub mod model;
pub mod state;

pub use config::Config;
pub use model::{
    Account, BARS, Bars, Command, Controls, Cover, Event, MediaSession, MediaSnapshot,
    Notification, PlaybackStatus, SourceId, Volume,
};
pub use state::{IslandState, View};
