//! Лайки в Яндекс Музыке: вход в аккаунт, поиск играющего трека и отметка "Мне нравится".
//!
//! Все решает один поток. Запросы и разбор ответов лежат в [`crate::yandex`], а сеть, браузер и
//! хранение токена спрятаны за [`System`], поэтому логика проверяется тестами на любой ОС.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use island_core::{Account, Event, SourceId};

use crate::Emitter;
use crate::yandex::{self, DeviceCode, Request, SignIn};

/// Название и длительность приходят от плеера не вместе. Столько ждем, прежде чем искать трек.
const LOOKUP_DELAY: Duration = Duration::from_millis(700);
/// Через сколько искать снова, если Яндекс Музыка не ответила.
const RETRY_DELAY: Duration = Duration::from_secs(30);
/// Лайк могли поставить и в самом плеере, поэтому список иногда перечитываем.
const LIKES_LIFETIME: Duration = Duration::from_secs(60);

pub(crate) struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

pub(crate) trait System {
    /// Ответ с кодом ошибки это тоже ответ. Ошибка значит, что до сервера не достучались.
    fn send(&self, request: &Request) -> Result<Response, Box<dyn Error>>;
    fn open_page(&self, url: &str);
    fn load_token(&self) -> Option<String>;
    fn save_token(&self, token: &str);
    fn delete_token(&self);
}

/// Трек, как его описал плеер.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Track {
    pub title: String,
    pub artist: String,
    pub seconds: Option<u64>,
}

#[derive(Debug)]
pub(crate) enum Message {
    SignIn,
    /// Выйти из аккаунта или передумать входить.
    SignOut,
    /// В источнике заиграл другой трек.
    Track(SourceId, Track),
    /// Пользователь нажал на сердечко.
    Set(SourceId, Track, bool),
}

/// `report` получает состояние сердечка. `None` значит, что его не надо показывать.
pub(crate) fn run(
    system: impl System,
    emitter: &Emitter,
    inbox: &Receiver<Message>,
    report: impl Fn(SourceId, Track, Option<bool>),
) {
    let mut favorites = Favorites {
        session: system.load_token().map(Session::new),
        system,
        emitter,
        report,
        confirming: None,
        playing: HashMap::new(),
        lookup_at: None,
    };
    if favorites.session.is_some() {
        favorites.show(Account::SignedIn);
    }
    loop {
        let message = match favorites.next_deadline() {
            Some(at) => match inbox.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match inbox.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            },
        };
        if let Some(message) = message {
            favorites.handle(message);
        }
        favorites.tick(Instant::now());
    }
}

struct Favorites<'a, S, R> {
    system: S,
    emitter: &'a Emitter,
    report: R,
    session: Option<Session>,
    /// Ждем, пока пользователь введет код на странице Яндекса.
    confirming: Option<Confirming>,
    playing: HashMap<SourceId, Playing>,
    /// Когда искать треки, про которые еще ничего не известно.
    lookup_at: Option<Instant>,
}

struct Session {
    token: String,
    user: Option<String>,
    likes: Option<(Instant, HashSet<String>)>,
}

struct Confirming {
    code: DeviceCode,
    poll_at: Instant,
    expires_at: Instant,
}

struct Playing {
    track: Track,
    /// Номер трека в каталоге. `None`, пока не искали или не нашли.
    id: Option<String>,
    looked_up: bool,
}

enum Failure {
    /// Токен больше не действует.
    Expired,
    Other(Box<dyn Error>),
}

impl<E: Into<Box<dyn Error>>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self::Other(error.into())
    }
}

impl Session {
    fn new(token: String) -> Self {
        Self {
            token,
            user: None,
            likes: None,
        }
    }

    fn send(&self, system: &impl System, mut request: Request) -> Result<Vec<u8>, Failure> {
        request.token = Some(self.token.clone());
        let response = system.send(&request)?;
        match response.status {
            200..=299 => Ok(response.body),
            401 => Err(Failure::Expired),
            status => Err(format!("ответ с кодом {status}").into()),
        }
    }

    fn user(&mut self, system: &impl System) -> Result<String, Failure> {
        if let Some(user) = &self.user {
            return Ok(user.clone());
        }
        let response = self.send(system, yandex::account_request())?;
        // На негодный токен сервис может ответить и без ошибки, но тогда в ответе нет номера.
        let user = yandex::user_id(&response)?.ok_or(Failure::Expired)?;
        self.user = Some(user.clone());
        Ok(user)
    }

    fn likes(&mut self, system: &impl System) -> Result<&mut HashSet<String>, Failure> {
        let fresh = self
            .likes
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < LIKES_LIFETIME);
        if !fresh {
            let user = self.user(system)?;
            let response = self.send(system, yandex::likes_request(&user))?;
            self.likes = Some((Instant::now(), yandex::liked_tracks(&response)?));
        }
        let (_, likes) = self.likes.as_mut().ok_or("список лайков не прочитан")?;
        Ok(likes)
    }

    /// Номер трека в каталоге и стоит ли на нем лайк.
    fn find(
        &mut self,
        system: &impl System,
        track: &Track,
    ) -> Result<Option<(String, bool)>, Failure> {
        let request = Request::get(yandex::search_url(&track.title, &track.artist));
        let response = self.send(system, request)?;
        let found = yandex::track_ids(&response, &track.title, &track.artist, track.seconds)?;
        if found.is_empty() {
            return Ok(None);
        }
        let likes = self.likes(system)?;
        // Одна и та же запись бывает на разных альбомах под разными номерами. Если лайк стоит на
        // любом из них, показываем и снимаем именно его.
        let liked = found.iter().find(|id| likes.contains(*id));
        Ok(match liked {
            Some(id) => Some((id.clone(), true)),
            None => found.into_iter().next().map(|id| (id, false)),
        })
    }

    fn set(&mut self, system: &impl System, id: &str, liked: bool) -> Result<(), Failure> {
        let user = self.user(system)?;
        let response = self.send(system, yandex::set_like_request(&user, id, liked))?;
        if !yandex::like_accepted(&response)? {
            return Err("сервис не подтвердил изменение".into());
        }
        if let Some((_, likes)) = &mut self.likes {
            if liked {
                likes.insert(id.to_owned());
            } else {
                likes.remove(id);
            }
        }
        Ok(())
    }
}

impl<S: System, R: Fn(SourceId, Track, Option<bool>)> Favorites<'_, S, R> {
    fn next_deadline(&self) -> Option<Instant> {
        let poll_at = self.confirming.as_ref().map(|c| c.poll_at);
        [poll_at, self.lookup_at].into_iter().flatten().min()
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::SignIn => self.sign_in(),
            Message::SignOut => self.sign_out(Account::SignedOut),
            Message::Track(source, track) => {
                self.playing.insert(source, Playing::new(track));
                self.look_up_after(LOOKUP_DELAY);
            }
            Message::Set(source, track, liked) => self.set(source, track, liked),
        }
    }

    fn tick(&mut self, now: Instant) {
        if self.confirming.as_ref().is_some_and(|c| now >= c.poll_at) {
            self.check_confirmation(now);
        }
        if self.lookup_at.is_some_and(|at| now >= at) {
            self.lookup_at = None;
            self.look_up();
        }
    }

    fn show(&self, account: Account) {
        self.emitter.emit(Event::Account(account));
    }

    fn sign_in(&mut self) {
        if let Some(confirming) = &self.confirming {
            // Страницу могли закрыть, не введя код.
            self.system.open_page(&confirming.code.url);
            return;
        }
        if self.session.is_some() {
            return;
        }
        self.show(Account::Connecting);
        let response = self.system.send(&yandex::device_code_request());
        let code = response.and_then(|response| yandex::device_code(&response.body));
        match code {
            Ok(code) => {
                self.show(Account::Confirming {
                    code: code.user_code.clone(),
                    url: code.url.clone(),
                });
                self.system.open_page(&code.url);
                let now = Instant::now();
                self.confirming = Some(Confirming {
                    poll_at: now + code.interval,
                    expires_at: now + code.lifetime,
                    code,
                });
            }
            Err(error) => {
                tracing::warn!(%error, "код для входа не получен");
                self.show(Account::Failed(
                    "Яндекс не ответил, попробуйте позже".into(),
                ));
            }
        }
    }

    fn check_confirmation(&mut self, now: Instant) {
        let Some(confirming) = &mut self.confirming else {
            return;
        };
        confirming.poll_at = now + confirming.code.interval;
        let expired = now >= confirming.expires_at;
        let request = yandex::token_request(&confirming.code);
        let answer = self
            .system
            .send(&request)
            .and_then(|response| Ok(yandex::sign_in(&response.body)?));
        let failure = match answer {
            Ok(SignIn::Done(token)) => {
                self.confirming = None;
                self.system.save_token(&token);
                self.session = Some(Session::new(token));
                self.show(Account::SignedIn);
                self.look_up_after(Duration::ZERO);
                return;
            }
            Ok(SignIn::Rejected(reason)) => {
                tracing::warn!(reason, "вход в Яндекс Музыку не удался");
                "Вход не подтвержден"
            }
            _ if expired => "Код устарел, попробуйте еще раз",
            Ok(SignIn::Waiting) => return,
            // Связь могла пропасть ненадолго, спросим еще раз.
            Err(error) => {
                tracing::debug!(%error, "Яндекс не ответил про вход");
                return;
            }
        };
        self.sign_out(Account::Failed(failure.into()));
    }

    fn sign_out(&mut self, account: Account) {
        self.confirming = None;
        if self.session.take().is_some() {
            self.system.delete_token();
        }
        for (source, playing) in &mut self.playing {
            playing.id = None;
            playing.looked_up = false;
            (self.report)(source.clone(), playing.track.clone(), None);
        }
        self.show(account);
    }

    fn look_up_after(&mut self, delay: Duration) {
        self.lookup_at = Some(Instant::now() + delay);
    }

    fn look_up(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let waiting = self.playing.iter_mut().filter(|(_, p)| !p.looked_up);
        for (source, playing) in waiting {
            match session.find(&self.system, &playing.track) {
                Ok(found) => {
                    playing.looked_up = true;
                    if found.is_none() {
                        tracing::debug!(track = ?playing.track, "трека нет в каталоге");
                    }
                    let liked = found.as_ref().map(|(_, liked)| *liked);
                    playing.id = found.map(|(id, _)| id);
                    (self.report)(source.clone(), playing.track.clone(), liked);
                }
                Err(Failure::Expired) => return self.expire(),
                Err(Failure::Other(error)) => {
                    tracing::warn!(%error, "лайк трека не прочитан");
                    return self.look_up_after(RETRY_DELAY);
                }
            }
        }
    }

    fn set(&mut self, source: SourceId, track: Track, liked: bool) {
        let id = self
            .playing
            .get(&source)
            .filter(|playing| playing.track == track)
            .and_then(|playing| playing.id.clone());
        let (Some(session), Some(id)) = (&mut self.session, id) else {
            // Вышли из аккаунта или трек сменился, пока нажатие шло сюда.
            return (self.report)(source, track, None);
        };
        match session.set(&self.system, &id, liked) {
            Ok(()) => (self.report)(source, track, Some(liked)),
            Err(Failure::Expired) => self.expire(),
            Err(Failure::Other(error)) => {
                tracing::warn!(liked, %error, "лайк не изменен");
                (self.report)(source, track, Some(!liked));
            }
        }
    }

    fn expire(&mut self) {
        tracing::warn!("токен Яндекс Музыки больше не действует");
        self.sign_out(Account::Failed("Вход устарел, войдите снова".into()));
    }
}

impl Playing {
    fn new(track: Track) -> Self {
        Self {
            track,
            id: None,
            looked_up: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::mpsc::channel;

    use super::*;

    const SEARCH: &str = r#"{"result": {"tracks": {"results": [
        {"id": 7, "title": "Маяк", "artists": [{"name": "Артист"}], "durationMs": 156000}
    ]}}}"#;

    /// Поддельный Яндекс: помнит лайки и записывает, что у него просили.
    #[derive(Default)]
    struct Fake {
        token: RefCell<Option<String>>,
        likes: RefCell<Vec<String>>,
        /// Ответы на вопрос, подтвержден ли вход.
        answers: RefCell<Vec<&'static str>>,
        opened: RefCell<Vec<String>>,
        requests: RefCell<Vec<String>>,
        broken: RefCell<bool>,
        valid: RefCell<bool>,
    }

    impl System for &Fake {
        fn send(&self, request: &Request) -> Result<Response, Box<dyn Error>> {
            if *self.broken.borrow() {
                return Err("нет сети".into());
            }
            let form = request.form.clone().unwrap_or_default();
            self.requests
                .borrow_mut()
                .push(format!("{} {form}", request.url));
            let path = request.url.split(['?']).next().unwrap();
            let api = path.starts_with("https://api.music.yandex.net/");
            assert_eq!(request.token.is_some(), api, "токен только для API: {path}");
            if api && !*self.valid.borrow() {
                return Ok(Response {
                    status: 401,
                    body: Vec::new(),
                });
            }
            let mut likes = self.likes.borrow_mut();
            let body = match path.rsplit('/').next().unwrap() {
                "code" => r#"{"device_code": "secret", "user_code": "abc123", "interval": 0,
                    "verification_url": "https://ya.ru/device", "expires_in": 300}"#
                    .to_owned(),
                "token" => self.answers.borrow_mut().remove(0).to_owned(),
                "status" => r#"{"result": {"account": {"uid": 42}}}"#.to_owned(),
                "search" => SEARCH.to_owned(),
                "tracks" => {
                    assert!(path.contains("/users/42/"));
                    let tracks: Vec<_> = likes
                        .iter()
                        .map(|id| format!(r#"{{"id": "{id}"}}"#))
                        .collect();
                    let tracks = tracks.join(",");
                    format!(r#"{{"result": {{"library": {{"tracks": [{tracks}]}}}}}}"#)
                }
                action @ ("add-multiple" | "remove") => {
                    let id = form.strip_prefix("track-ids=").unwrap().to_owned();
                    likes.retain(|like| *like != id);
                    if action == "add-multiple" {
                        likes.push(id);
                    }
                    r#"{"result": {"revision": 5}}"#.to_owned()
                }
                other => panic!("неизвестный запрос {other}"),
            };
            Ok(Response {
                status: 200,
                body: body.into_bytes(),
            })
        }

        fn open_page(&self, url: &str) {
            self.opened.borrow_mut().push(url.to_owned());
        }

        fn load_token(&self) -> Option<String> {
            self.token.borrow().clone()
        }

        fn save_token(&self, token: &str) {
            *self.token.borrow_mut() = Some(token.to_owned());
        }

        fn delete_token(&self) {
            *self.token.borrow_mut() = None;
        }
    }

    impl Fake {
        fn signed_in() -> Self {
            Self {
                token: RefCell::new(Some("token".into())),
                valid: RefCell::new(true),
                ..Self::default()
            }
        }

        fn saved_token(&self) -> Option<String> {
            self.token.borrow().clone()
        }

        /// Прогоняет сообщения и возвращает состояния сердечка и аккаунта.
        fn run(&self, messages: Vec<Message>, ticks: usize) -> (Vec<Option<bool>>, Vec<Account>) {
            let (sender, events) = channel();
            let emitter = Emitter {
                events: sender,
                wake: Arc::new(|| {}),
            };
            let hearts = RefCell::new(Vec::new());
            let mut favorites = Favorites {
                session: self.saved_token().map(Session::new),
                system: self,
                emitter: &emitter,
                report: |_, _, heart| hearts.borrow_mut().push(heart),
                confirming: None,
                playing: HashMap::new(),
                lookup_at: None,
            };
            for message in messages {
                favorites.handle(message);
                for _ in 0..ticks {
                    favorites.tick(Instant::now() + Duration::from_secs(1));
                }
            }
            drop(favorites);
            let accounts = events
                .try_iter()
                .map(|event| match event {
                    Event::Account(account) => account,
                    other => panic!("лишнее событие {other:?}"),
                })
                .collect();
            (hearts.into_inner(), accounts)
        }
    }

    fn source() -> SourceId {
        SourceId("yandex".into())
    }

    fn track() -> Track {
        Track {
            title: "Маяк".into(),
            artist: "Артист".into(),
            seconds: Some(156),
        }
    }

    fn play() -> Message {
        Message::Track(source(), track())
    }

    fn set(liked: bool) -> Message {
        Message::Set(source(), track(), liked)
    }

    #[test]
    fn heart_follows_the_likes_and_changes_them() {
        let fake = Fake::signed_in();
        let (hearts, accounts) = fake.run(vec![play(), set(true)], 1);
        assert_eq!(hearts, [Some(false), Some(true)]);
        assert_eq!(*fake.likes.borrow(), ["7"]);
        assert!(accounts.is_empty());

        // Лайк уже стоит, снимаем его.
        let (hearts, _) = fake.run(vec![play(), set(false)], 1);
        assert_eq!(hearts, [Some(true), Some(false)]);
        assert!(fake.likes.borrow().is_empty());
    }

    #[test]
    fn unknown_track_has_no_heart_and_nothing_is_liked() {
        let fake = Fake::signed_in();
        let other = Track {
            seconds: Some(240),
            ..track()
        };
        let messages = vec![
            Message::Track(source(), other.clone()),
            Message::Set(source(), other, true),
            // Нажатие по треку, который уже сменился.
            set(true),
        ];
        assert_eq!(fake.run(messages, 1).0, [None, None, None]);
        assert!(fake.likes.borrow().is_empty());
    }

    #[test]
    fn failed_like_returns_the_heart_back() {
        let fake = Fake::signed_in();
        let (sender, _events) = channel();
        let emitter = Emitter {
            events: sender,
            wake: Arc::new(|| {}),
        };
        let hearts = RefCell::new(Vec::new());
        let mut favorites = Favorites {
            session: Some(Session::new("token".into())),
            system: &fake,
            emitter: &emitter,
            report: |_, _, heart| hearts.borrow_mut().push(heart),
            confirming: None,
            playing: HashMap::new(),
            lookup_at: None,
        };
        favorites.handle(play());
        favorites.tick(Instant::now() + Duration::from_secs(1));
        *fake.broken.borrow_mut() = true;
        favorites.handle(set(true));
        // Поиск без сети не сдается, а откладывается.
        favorites.handle(play());
        favorites.tick(Instant::now() + Duration::from_secs(1));
        assert!(favorites.lookup_at.is_some() && favorites.session.is_some());
        drop(favorites);
        assert_eq!(*hearts.borrow(), [Some(false), Some(false)]);
    }

    #[test]
    fn sign_in_waits_for_the_code_and_keeps_the_token() {
        let fake = Fake {
            valid: RefCell::new(true),
            answers: RefCell::new(vec![
                r#"{"error": "authorization_pending"}"#,
                r#"{"access_token": "token", "token_type": "bearer", "expires_in": 1}"#,
            ]),
            ..Fake::default()
        };
        // Пока не вошли, сердечка нет, а после входа оно появляется само.
        let (hearts, accounts) = fake.run(vec![play(), Message::SignIn], 3);
        assert_eq!(hearts, [Some(false)]);
        assert_eq!(
            accounts,
            [
                Account::Connecting,
                Account::Confirming {
                    code: "abc123".into(),
                    url: "https://ya.ru/device".into()
                },
                Account::SignedIn
            ]
        );
        assert_eq!(*fake.opened.borrow(), ["https://ya.ru/device"]);
        assert_eq!(fake.saved_token().as_deref(), Some("token"));
    }

    #[test]
    fn rejected_and_cancelled_sign_in_leave_no_token() {
        let fake = Fake {
            answers: RefCell::new(vec![r#"{"error": "access_denied"}"#]),
            ..Fake::default()
        };
        let (_, accounts) = fake.run(vec![Message::SignIn], 2);
        assert!(matches!(accounts.last(), Some(Account::Failed(_))));

        let (_, accounts) = fake.run(vec![Message::SignIn, Message::SignOut], 0);
        assert_eq!(accounts.last(), Some(&Account::SignedOut));
        assert_eq!(fake.saved_token(), None);
    }

    #[test]
    fn expired_token_is_forgotten_and_the_heart_disappears() {
        let fake = Fake::signed_in();
        *fake.valid.borrow_mut() = false;
        let (hearts, accounts) = fake.run(vec![play()], 1);
        assert_eq!(hearts, [None]);
        assert!(matches!(accounts.as_slice(), [Account::Failed(_)]));
        assert_eq!(fake.saved_token(), None);
    }

    #[test]
    fn sign_out_hides_the_heart() {
        let fake = Fake::signed_in();
        let (hearts, accounts) = fake.run(vec![play(), Message::SignOut], 1);
        assert_eq!(hearts, [Some(false), None]);
        assert_eq!(accounts, [Account::SignedOut]);
        assert_eq!(fake.saved_token(), None);
    }

    #[test]
    fn whole_thread_remembers_the_account_and_likes_the_track() {
        let fake = Fake::signed_in();
        let (events, accounts) = channel();
        let emitter = Emitter {
            events,
            wake: Arc::new(|| {}),
        };
        let (sender, inbox) = channel();
        let hearts = RefCell::new(Vec::new());
        sender.send(play()).unwrap();
        let sender = RefCell::new(Some(sender));
        run(&fake, &emitter, &inbox, |_, _, heart| {
            hearts.borrow_mut().push(heart);
            // После поиска нажимаем на сердечко, а после лайка закрываем программу.
            match heart {
                Some(false) => sender.borrow().as_ref().unwrap().send(set(true)).unwrap(),
                _ => drop(sender.borrow_mut().take()),
            }
        });
        assert_eq!(hearts.into_inner(), [Some(false), Some(true)]);
        assert_eq!(accounts.recv(), Ok(Event::Account(Account::SignedIn)));
        assert_eq!(*fake.likes.borrow(), ["7"]);
    }
}
