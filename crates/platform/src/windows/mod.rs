//! Бэкенд Windows. Каждая подсистема живет в своем потоке и падает независимо от других.
//!
//! Медиа и громкость работают полностью. Уведомления пока делают один запрос при старте,
//! чтобы проверить доступ к API, остальное в них отмечено как TODO.

use std::sync::mpsc::{Receiver, channel};
use std::thread;

use ::windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use ::windows::core::{HSTRING, Result, init_mta, w};
use island_core::Command;

use crate::{Emitter, favorites};

mod account;
pub(crate) mod autostart;
mod http;
pub(crate) mod indicator;
mod loopback;
mod media;
mod mixer;
pub(crate) mod monitors;
mod notifications;
mod source_name;
mod volume;
mod volume_keys;

pub(crate) fn spawn(emitter: Emitter, commands: Receiver<Command>) {
    // Отладочная сборка не должна подменять собой установленную.
    if !cfg!(debug_assertions)
        && let Err(error) = autostart::refresh()
    {
        tracing::warn!(%error, "автозапуск не обновлен");
    }
    let (media, media_inbox) = channel();
    let media_outbox = media.clone();
    let (volume, volume_inbox) = channel();
    let media_emitter = emitter.clone();
    let mixer = volume.clone();
    let (likes, likes_inbox) = channel();
    let media_likes = likes.clone();
    start("media", move || {
        media::run(
            &media_emitter,
            media_outbox,
            &media_inbox,
            mixer,
            media_likes,
        )
    });
    let likes_emitter = emitter.clone();
    let likes_media = media.clone();
    start("favorites", move || {
        let report = |source, track, liked| {
            // Ошибка значит, что медиа не работает, показывать сердечко негде.
            let _ = likes_media.send(media::Message::Favorite(source, track, liked));
        };
        favorites::run(account::Windows, &likes_emitter, &likes_inbox, report);
        Ok(())
    });
    let volume_outbox = volume.clone();
    let volume_emitter = emitter.clone();
    let volume_media = media.clone();
    let (loopback, loopback_inbox) = channel();
    start("volume", move || {
        volume::run(
            &volume_emitter,
            volume_outbox,
            &volume_inbox,
            &volume_media,
            &loopback,
        )
    });
    let loopback_emitter = emitter.clone();
    start("loopback", move || {
        loopback::run(&loopback_emitter, &loopback_inbox)
    });
    let keys = volume.clone();
    start("volume_keys", move || volume_keys::run(keys));
    let indicator = volume.clone();
    start("indicator", move || indicator::run(indicator));
    start("notifications", move || notifications::run(&emitter));

    thread::spawn(move || {
        for command in commands {
            let sent = match command {
                Command::SetVolume(level) => volume.send(volume::Message::Set(level)).is_ok(),
                Command::SetSourceVolume(id, level) => {
                    volume.send(volume::Message::SetSource(id, level)).is_ok()
                }
                // Какой процесс играет, знает поток громкости.
                Command::Listen(id) => volume.send(volume::Message::Listen(id)).is_ok(),
                Command::CatchVolumeKeys(catch) => {
                    volume_keys::catch(catch);
                    indicator::enable(catch);
                    true
                }
                Command::SignIn => likes.send(favorites::Message::SignIn).is_ok(),
                Command::SignOut => likes.send(favorites::Message::SignOut).is_ok(),
                _ => media.send(media::Message::Command(command)).is_ok(),
            };
            if !sent {
                tracing::warn!("подсистема не работает, команда потеряна");
            }
        }
    });
}

pub(crate) fn show_error(text: &str) {
    // SAFETY: обе строки живут дольше вызова.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("lil-island"),
            MB_OK | MB_ICONERROR,
        )
    };
}

fn start(name: &'static str, run: impl FnOnce() -> Result<()> + Send + 'static) {
    thread::spawn(move || {
        if let Err(error) = init_mta().and_then(|()| run()) {
            tracing::error!(name, %error, "подсистема остановлена");
        }
    });
}
