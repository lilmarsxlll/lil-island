//! Бэкенд Windows. Каждая подсистема живет в своем потоке и падает независимо от других.
//!
//! Медиа работает полностью. Громкость и уведомления пока делают один запрос при старте,
//! чтобы проверить доступ к API, остальное в них отмечено как TODO.

use std::sync::mpsc::{Receiver, channel};
use std::thread;

use ::windows::core::{Result, init_mta};
use island_core::Command;

use crate::Emitter;

mod media;
pub(crate) mod monitors;
mod notifications;
mod source_name;
mod volume;

pub(crate) fn spawn(emitter: Emitter, commands: Receiver<Command>) {
    let (media, media_inbox) = channel();
    let media_outbox = media.clone();
    let media_emitter = emitter.clone();
    start("media", move || {
        media::run(&media_emitter, media_outbox, &media_inbox)
    });
    let volume_emitter = emitter.clone();
    start("volume", move || volume::run(&volume_emitter));
    start("notifications", move || notifications::run(&emitter));

    thread::spawn(move || {
        for command in commands {
            match command {
                // TODO: отдавать модулю volume.
                Command::SetVolume(_) => tracing::warn!(?command, "команда пока не реализована"),
                _ => {
                    if media.send(media::Message::Command(command)).is_err() {
                        tracing::warn!("медиа не работает, команда потеряна");
                    }
                }
            }
        }
    });
}

fn start(name: &'static str, run: impl FnOnce() -> Result<()> + Send + 'static) {
    thread::spawn(move || {
        if let Err(error) = init_mta().and_then(|()| run()) {
            tracing::error!(name, %error, "подсистема остановлена");
        }
    });
}
