//! Бэкенд Windows. Каждая подсистема живет в своем потоке и падает независимо от других.
//!
//! Медиа и громкость работают полностью. Уведомления пока делают один запрос при старте,
//! чтобы проверить доступ к API, остальное в них отмечено как TODO.

use std::sync::mpsc::{Receiver, channel};
use std::thread;

use ::windows::core::{Result, init_mta};
use island_core::Command;

use crate::Emitter;

mod http;
mod media;
mod mixer;
pub(crate) mod monitors;
mod notifications;
mod source_name;
mod volume;
mod volume_keys;

pub(crate) fn spawn(emitter: Emitter, commands: Receiver<Command>) {
    let (media, media_inbox) = channel();
    let media_outbox = media.clone();
    let (volume, volume_inbox) = channel();
    let media_emitter = emitter.clone();
    let mixer = volume.clone();
    start("media", move || {
        media::run(&media_emitter, media_outbox, &media_inbox, mixer)
    });
    let volume_outbox = volume.clone();
    let volume_emitter = emitter.clone();
    let volume_media = media.clone();
    start("volume", move || {
        volume::run(&volume_emitter, volume_outbox, &volume_inbox, &volume_media)
    });
    let keys = volume.clone();
    start("volume_keys", move || volume_keys::run(keys));
    start("notifications", move || notifications::run(&emitter));

    thread::spawn(move || {
        for command in commands {
            let sent = match command {
                Command::SetVolume(level) => volume.send(volume::Message::Set(level)).is_ok(),
                Command::SetSourceVolume(id, level) => {
                    volume.send(volume::Message::SetSource(id, level)).is_ok()
                }
                Command::CatchVolumeKeys(catch) => {
                    volume_keys::catch(catch);
                    true
                }
                _ => media.send(media::Message::Command(command)).is_ok(),
            };
            if !sent {
                tracing::warn!("подсистема не работает, команда потеряна");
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
