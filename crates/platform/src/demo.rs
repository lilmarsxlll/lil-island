//! Выдуманный плеер: отвечает на команды и время от времени шлет уведомления.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use island_core::{
    Account, BARS, Command, Controls, Cover, Event, MediaSession, MediaSnapshot, Notification,
    PlaybackStatus, SourceId, Volume,
};

use crate::Emitter;
use crate::spectrum::{self, Spectrum};

const NOTIFICATION_EVERY: Duration = Duration::from_secs(15);
/// Через сколько выдуманный пользователь "вводит" код для входа.
const SIGN_IN_AFTER: Duration = Duration::from_secs(5);
const TRACKS: [(&str, &str, u64); 3] = [
    ("Ночной поезд", "Демо Артист", 214),
    (
        "Очень длинное название трека, которое не влезет",
        "Другой Артист",
        187,
    ),
    ("Маяк", "Демо Артист", 156),
];

pub(crate) fn spawn(emitter: Emitter, commands: Receiver<Command>) {
    thread::spawn(move || run(&emitter, &commands));
}

fn run(emitter: &Emitter, commands: &Receiver<Command>) {
    let mut sessions = vec![
        session("yandex", "Яндекс Музыка", 0, Some(false), 0.7),
        session("firefox", "Firefox", 1, None, 1.0),
    ];
    sessions[1].status = PlaybackStatus::Paused;
    let mut volume = Volume {
        level: 0.4,
        muted: false,
    };
    let mut notification_id = 0;
    let mut next_notification = Instant::now() + NOTIFICATION_EVERY;
    let mut sign_in_at: Option<Instant> = None;
    let (sound, sound_inbox) = channel();
    let sound_emitter = emitter.clone();
    thread::spawn(move || play(&sound_emitter, &sound_inbox));

    emitter.emit(Event::Account(Account::SignedIn));
    emitter.emit(Event::Volume(volume));
    emitter.emit(snapshot(&sessions));

    loop {
        let wake_at = sign_in_at.map_or(next_notification, |at| at.min(next_notification));
        let timeout = wake_at.saturating_duration_since(Instant::now());
        let event = match commands.recv_timeout(timeout) {
            Ok(Command::SetVolume(level)) => {
                volume.level = level.clamp(0.0, 1.0);
                Event::Volume(volume)
            }
            // Клавиши громкости остаются у системы: выдуманную громкость ими не меняют.
            Ok(Command::CatchVolumeKeys(_)) => continue,
            Ok(Command::Listen(id)) => {
                // Ошибка значит, что окно закрывается.
                let _ = sound.send(id.is_some());
                continue;
            }
            Ok(Command::SignIn) => {
                sign_in_at = Some(Instant::now() + SIGN_IN_AFTER);
                Event::Account(Account::Confirming {
                    code: "demo1234".into(),
                    url: "https://ya.ru/device".into(),
                })
            }
            Ok(Command::SignOut) => {
                sign_in_at = None;
                sessions[0].favorite = None;
                emitter.emit(Event::Account(Account::SignedOut));
                snapshot(&sessions)
            }
            Ok(command) => {
                control(&mut sessions, command);
                snapshot(&sessions)
            }
            Err(RecvTimeoutError::Timeout) if sign_in_at.is_some_and(|at| Instant::now() >= at) => {
                sign_in_at = None;
                sessions[0].favorite = Some(false);
                emitter.emit(Event::Account(Account::SignedIn));
                snapshot(&sessions)
            }
            Err(RecvTimeoutError::Timeout) => {
                next_notification = Instant::now() + NOTIFICATION_EVERY;
                notification_id += 1;
                Event::Notification(Notification {
                    id: notification_id,
                    app_name: "Telegram".into(),
                    title: "Марс".into(),
                    body: "Привет! Это тестовое уведомление".into(),
                })
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if !emitter.emit(event) {
            return;
        }
    }
}

/// Показывает в визуализаторе выдуманную музыку, пока ее просят слушать.
fn play(emitter: &Emitter, inbox: &Receiver<bool>) {
    const RATE: usize = 48_000;
    let mut spectrum = Spectrum::new(RATE as f32);
    let mut playing = false;
    let mut sent = [0.0; BARS];
    let mut time = 0;
    loop {
        if !playing && sent == [0.0; BARS] {
            let Ok(message) = inbox.recv() else { return };
            playing = message;
        }
        match inbox.try_recv() {
            Ok(message) => playing = message,
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return,
        }
        thread::sleep(spectrum::TICK);
        if playing {
            for _ in 0..RATE * spectrum::TICK.as_millis() as usize / 1000 {
                time += 1;
                spectrum.push(spectrum::demo_music(time as f32 / RATE as f32));
            }
        }
        let bars = spectrum.bars(spectrum::TICK);
        if bars != sent {
            sent = bars;
            if !emitter.emit(Event::Bars(bars)) {
                return;
            }
        }
    }
}

fn session(
    id: &str,
    source: &str,
    track: usize,
    favorite: Option<bool>,
    level: f32,
) -> MediaSession {
    let mut session = MediaSession {
        id: SourceId(id.into()),
        source_name: source.into(),
        title: String::new(),
        artist: String::new(),
        cover: None,
        status: PlaybackStatus::Playing,
        rate: 1.0,
        position: Duration::ZERO,
        duration: None,
        updated_at: Instant::now(),
        controls: Controls {
            toggle: true,
            next: true,
            previous: true,
            seek: true,
        },
        favorite,
        volume: Some(Volume {
            level,
            muted: false,
        }),
    };
    load_track(&mut session, track);
    session
}

fn load_track(session: &mut MediaSession, track: usize) {
    let (title, artist, seconds) = TRACKS[track % TRACKS.len()];
    session.title = title.into();
    session.artist = artist.into();
    session.duration = Some(Duration::from_secs(seconds));
    session.cover = Some(Arc::new(cover(track % TRACKS.len())));
    session.set_position(Duration::ZERO, Instant::now());
    session.favorite = session.favorite.map(|_| false);
}

/// Градиент, у каждого трека свой.
fn cover(track: usize) -> Cover {
    const SIDE: u32 = 96;
    let [from, to] = [
        [[94, 58, 204], [255, 122, 89]],
        [[12, 122, 140], [180, 230, 120]],
        [[20, 40, 90], [250, 190, 80]],
    ][track];
    let rgba = (0..SIDE * SIDE)
        .flat_map(|i| {
            let mix = (i % SIDE + i / SIDE) as f32 / (2 * SIDE) as f32;
            let [r, g, b] =
                [0, 1, 2].map(|c| (from[c] as f32 * (1.0 - mix) + to[c] as f32 * mix) as u8);
            [r, g, b, 0xff]
        })
        .collect();
    Cover { side: SIDE, rgba }
}

fn snapshot(sessions: &[MediaSession]) -> Event {
    Event::Media(MediaSnapshot {
        sessions: sessions.to_vec(),
        current: sessions.first().map(|s| s.id.clone()),
    })
}

fn control(sessions: &mut [MediaSession], command: Command) {
    let id = match &command {
        Command::TogglePlayPause(id)
        | Command::Next(id)
        | Command::Previous(id)
        | Command::Seek(id, _)
        | Command::SetFavorite(id, _)
        | Command::SetSourceVolume(id, _) => id,
        Command::SetVolume(_)
        | Command::CatchVolumeKeys(_)
        | Command::Listen(_)
        | Command::SignIn
        | Command::SignOut => return,
    };
    let Some(session) = sessions.iter_mut().find(|s| &s.id == id) else {
        return;
    };
    let track = TRACKS
        .iter()
        .position(|(title, ..)| *title == session.title)
        .unwrap_or(0);

    match command {
        Command::TogglePlayPause(_) => {
            let status = match session.status {
                PlaybackStatus::Playing => PlaybackStatus::Paused,
                _ => PlaybackStatus::Playing,
            };
            session.set_playback(status, session.rate, Instant::now());
        }
        Command::Next(_) => load_track(session, track + 1),
        Command::Previous(_) => load_track(session, track + TRACKS.len() - 1),
        Command::Seek(_, position) => session.set_position(position, Instant::now()),
        Command::SetFavorite(_, favorite) => session.favorite = Some(favorite),
        Command::SetSourceVolume(_, level) => {
            session.volume = Some(Volume {
                level: level.clamp(0.0, 1.0),
                muted: false,
            });
        }
        Command::SetVolume(_)
        | Command::CatchVolumeKeys(_)
        | Command::Listen(_)
        | Command::SignIn
        | Command::SignOut => {}
    }
}
