//! Медиа со всех источников через Global System Media Transport Controls (GSMTC).
//!
//! Windows зовет обработчики событий из своих потоков. Они ничего не читают, а только кладут
//! [`Message`] в очередь. Состояние меняет один поток, поэтому блокировки не нужны.
//!
//! Описание трека и обложку плеер отдает не сразу, а зависший не отдаст никогда. Их читает
//! отдельный короткий поток и возвращает той же очередью. Если обложки нет, а источник это Яндекс
//! Музыка, тот же поток ищет ее в каталоге сервиса.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use island_core::{
    Command, Controls, Cover, Event, MediaSession, MediaSnapshot, PlaybackStatus, SourceId, Volume,
};
use windows::Foundation::{
    AsyncOperationCompletedHandler, AsyncStatus, DateTime, IAsyncOperation, TypedEventHandler,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as MediaProperties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::core::{Error, HRESULT, Interface as _, Ref, Result, RuntimeType};

use super::{http, source_name, volume};
use crate::{Emitter, cover, favorites, yandex};

/// Сколько ждать ответа источника.
const TIMEOUT: Duration = Duration::from_secs(2);
/// `HRESULT_FROM_WIN32(ERROR_TIMEOUT)`.
pub(super) const TIMED_OUT: HRESULT = HRESULT::from_components(1, 7, 1460);
/// Обложка часто приходит чуть позже названия. Столько ждем ее от Яндекс Музыки, прежде чем искать.
const COVER_DELAY: Duration = Duration::from_secs(1);
/// Обложки больше этого не читаем.
const MAX_COVER_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub(super) enum Message {
    /// Источник появился, пропал или стал текущим.
    Sessions,
    /// Сменился трек или его описание.
    Properties(SourceId),
    /// Описание прочитано. Число это номер запроса из [`Source::request_details`].
    Details(SourceId, u64, Details),
    /// Пауза, скорость, доступные кнопки.
    Playback(SourceId),
    Timeline(SourceId),
    /// Источник отказался перематывать, показываем его настоящую позицию.
    SeekRejected(SourceId),
    /// Громкость источников от модуля volume.
    Volumes(Vec<(SourceId, Option<Volume>)>),
    /// Состояние сердечка для этого трека от модуля favorites.
    Favorite(SourceId, favorites::Track, Option<bool>),
    Command(Command),
}

#[derive(Debug, PartialEq)]
pub(super) struct Details {
    title: String,
    artist: String,
    cover: Option<Cover>,
}

impl Details {
    fn same_track(&self, title: &str, artist: &str) -> bool {
        self.title == title && self.artist == artist
    }
}

pub(super) fn run(
    emitter: &Emitter,
    outbox: Sender<Message>,
    inbox: &Receiver<Message>,
    mixer: Sender<volume::Message>,
    likes: Sender<favorites::Message>,
) -> Result<()> {
    let manager = wait(SessionManager::RequestAsync()?)?;
    manager.SessionsChanged(&notify(&outbox, || Message::Sessions))?;
    manager.CurrentSessionChanged(&notify(&outbox, || Message::Sessions))?;

    let mut sources = Sources {
        manager,
        outbox,
        mixer,
        likes,
        list: Vec::new(),
    };
    sources.reload()?;
    sources.report_tracks();
    while emitter.emit(sources.snapshot()) {
        // Канал не закроется: один отправитель хранится в `sources`.
        let Ok(first) = inbox.recv() else { break };
        // При смене трека события идут пачкой, повторы читать незачем.
        let mut batch = vec![first];
        for message in inbox.try_iter() {
            // Здесь важен порядок: последнее значение могло уже встречаться раньше.
            let ordered = matches!(
                message,
                Message::Command(_) | Message::Volumes(_) | Message::Favorite(..)
            );
            if ordered || !batch.contains(&message) {
                batch.push(message);
            }
        }
        for message in batch {
            tracing::debug!(?message, "медиа");
            sources.handle(message);
        }
        sources.report_tracks();
    }
    Ok(())
}

struct Sources {
    manager: SessionManager,
    outbox: Sender<Message>,
    /// Кому сообщать, чью громкость отслеживать.
    mixer: Sender<volume::Message>,
    /// Кто знает про лайки в Яндекс Музыке.
    likes: Sender<favorites::Message>,
    list: Vec<Source>,
}

impl Sources {
    fn handle(&mut self, message: Message) {
        match message {
            Message::Sessions => {
                if let Err(error) = self.reload() {
                    tracing::warn!(%error, "список источников не прочитан");
                }
            }
            Message::Properties(id) => {
                let outbox = self.outbox.clone();
                self.update(&id, |source| {
                    source.request_details(outbox);
                    Ok(())
                });
            }
            Message::Details(id, request, details) => self.update(&id, |source| {
                source.apply_details(request, details);
                Ok(())
            }),
            Message::Playback(id) => self.update(&id, Source::read_playback),
            Message::Timeline(id) => self.update(&id, Source::read_timeline),
            Message::SeekRejected(id) => self.update(&id, |source| {
                source.timeline = None;
                source.read_timeline()
            }),
            Message::Volumes(volumes) => {
                for (id, volume) in volumes {
                    self.update(&id, |source| {
                        source.media.volume = volume;
                        Ok(())
                    });
                }
            }
            Message::Favorite(id, track, liked) => self.update(&id, |source| {
                // Пока искали, мог заиграть другой трек.
                if source.track.as_ref() == Some(&track) {
                    source.media.favorite = liked;
                }
                Ok(())
            }),
            Message::Command(command) => self.execute(command),
        }
    }

    /// Спрашивает про лайк, когда в Яндекс Музыке заиграл другой трек.
    fn report_tracks(&mut self) {
        for source in self.list.iter_mut().filter(|source| source.yandex) {
            let track = source.current_track();
            if track == source.track {
                continue;
            }
            source.track = track.clone();
            source.media.favorite = None;
            if let Some(track) = track {
                // Ошибка значит, что лайки не работают. Медиа обойдется без них.
                let id = source.media.id.clone();
                let _ = self.likes.send(favorites::Message::Track(id, track));
            }
        }
    }

    fn set_favorite(&mut self, id: &SourceId, liked: bool) {
        let likes = self.likes.clone();
        self.update(id, |source| {
            if let Some(track) = source.track.clone() {
                // Ответ придет не сразу, а сердечко должно отозваться на нажатие.
                source.media.favorite = Some(liked);
                let id = source.media.id.clone();
                let _ = likes.send(favorites::Message::Set(id, track, liked));
            }
            Ok(())
        });
    }

    fn reload(&mut self) -> Result<()> {
        let mut old = std::mem::take(&mut self.list);
        let mut apps = Vec::new();
        for session in self.manager.GetSessions()? {
            let Ok(app_id) = session.SourceAppUserModelId() else {
                continue;
            };
            let app_id = app_id.to_string_lossy();
            let id = self.unique_id(&app_id);
            // Что уже знаем об источнике, сохраняем: иначе позиция прыгнет.
            let known = old.iter().position(|source| source.media.id == id);
            let known = known.map(|index| old.swap_remove(index));
            match Source::new(session, id, &app_id, known, &self.outbox) {
                Ok(source) => {
                    apps.push((source.media.id.clone(), app_id));
                    self.list.push(source);
                }
                Err(error) => tracing::warn!(app_id, %error, "источник пропущен"),
            }
        }
        // Ошибка значит, что громкость не работает. Медиа обойдется без нее.
        let _ = self.mixer.send(volume::Message::Sources(apps));
        Ok(())
    }

    /// Одно приложение может открыть несколько сессий с одинаковым AppUserModelId.
    fn unique_id(&self, app_id: &str) -> SourceId {
        let taken = |id: &str| self.list.iter().any(|source| source.media.id.0 == id);
        let mut id = app_id.to_owned();
        let mut number = 2;
        while taken(&id) {
            id = format!("{app_id}#{number}");
            number += 1;
        }
        SourceId(id)
    }

    fn update(&mut self, id: &SourceId, read: impl FnOnce(&mut Source) -> Result<()>) {
        // События от источника могут прийти уже после того, как он закрылся.
        let Some(source) = self.list.iter_mut().find(|s| &s.media.id == id) else {
            return;
        };
        if let Err(error) = read(source) {
            tracing::debug!(id = id.0, %error, "источник не ответил");
        }
    }

    fn execute(&mut self, command: Command) {
        let id = match &command {
            Command::TogglePlayPause(id)
            | Command::Next(id)
            | Command::Previous(id)
            | Command::Seek(id, _) => id.clone(),
            Command::SetFavorite(id, liked) => return self.set_favorite(id, *liked),
            Command::SetVolume(_)
            | Command::SetSourceVolume(..)
            | Command::CatchVolumeKeys(_)
            | Command::Listen(_)
            | Command::SignIn
            | Command::SignOut => {
                tracing::warn!(?command, "медиа не умеет эту команду");
                return;
            }
        };
        let outbox = self.outbox.clone();
        self.update(&id, |source| source.execute(&command, outbox));
    }

    fn snapshot(&self) -> Event {
        // Ошибка здесь значит только то, что текущего источника нет.
        let current = self
            .manager
            .GetCurrentSession()
            .and_then(|session| session.SourceAppUserModelId())
            .map(|id| SourceId(id.to_string_lossy()))
            .ok();
        Event::Media(MediaSnapshot {
            sessions: self.list.iter().map(|s| s.media.clone()).collect(),
            current,
        })
    }
}

struct Source {
    session: Session,
    media: MediaSession,
    /// Последнее, что источник сам сообщил о позиции.
    timeline: Option<Timeline>,
    /// Это Яндекс Музыка: в ее каталоге есть обложка, если плеер ее не отдал, и ей можно ставить
    /// лайки.
    yandex: bool,
    /// Трек, про лайк которого уже спросили.
    track: Option<favorites::Track>,
    /// Последний запрос описания. Ответы на прежние запросы устарели.
    request: u64,
    properties_token: i64,
    playback_token: i64,
    timeline_token: i64,
}

impl Source {
    fn new(
        session: Session,
        id: SourceId,
        app_id: &str,
        known: Option<Source>,
        outbox: &Sender<Message>,
    ) -> Result<Self> {
        // Подписка идет раньше чтения, чтобы не пропустить изменение между ними.
        let handler_id = id.clone();
        let properties_token = session.MediaPropertiesChanged(&notify(outbox, move || {
            Message::Properties(handler_id.clone())
        }))?;
        let handler_id = id.clone();
        let playback_token = session.PlaybackInfoChanged(&notify(outbox, move || {
            Message::Playback(handler_id.clone())
        }))?;
        let handler_id = id.clone();
        let timeline_token = session.TimelinePropertiesChanged(&notify(outbox, move || {
            Message::Timeline(handler_id.clone())
        }))?;

        let (media, timeline, track) = match &known {
            Some(known) => (known.media.clone(), known.timeline, known.track.clone()),
            None => (blank(id, source_name::resolve(app_id)), None, None),
        };
        let mut source = Self {
            session,
            yandex: yandex::is_source(app_id, &media.source_name),
            media,
            timeline,
            track,
            request: 0,
            properties_token,
            playback_token,
            timeline_token,
        };
        // Только что открытый источник может еще не знать ответа. Он пришлет событие.
        for result in [source.read_playback(), source.read_timeline()] {
            if let Err(error) = result {
                tracing::debug!(app_id, %error, "источник пока не ответил");
            }
        }
        source.request_details(outbox.clone());
        tracing::info!(app_id, name = source.media.source_name, "источник");
        Ok(source)
    }

    /// `None`, пока плеер не сообщил название.
    fn current_track(&self) -> Option<favorites::Track> {
        (!self.media.title.is_empty()).then(|| favorites::Track {
            title: self.media.title.clone(),
            artist: self.media.artist.clone(),
            seconds: self.media.duration.map(|duration| duration.as_secs()),
        })
    }

    fn request_details(&mut self, outbox: Sender<Message>) {
        static LAST_REQUEST: AtomicU64 = AtomicU64::new(0);
        let request = LAST_REQUEST.fetch_add(1, Ordering::Relaxed) + 1;
        self.request = request;

        let session = self.session.clone();
        let id = self.media.id.clone();
        let search = self.yandex;
        // Трек, обложка которого уже есть.
        let ready = self.media.cover.is_some();
        let ready = ready.then(|| (self.media.title.clone(), self.media.artist.clone()));
        thread::spawn(move || {
            let details = match read_details(&session) {
                Ok(details) => details,
                Err(error) => {
                    tracing::debug!(id = id.0, %error, "описание не прочитано");
                    return;
                }
            };
            let ready = ready.is_some_and(|(title, artist)| details.same_track(&title, &artist));
            let search = search && !ready && details.cover.is_none() && !details.title.is_empty();
            let (title, artist) = (details.title.clone(), details.artist.clone());
            // Ошибка значит, что поток медиа завершился, сообщать некому.
            let sent = outbox.send(Message::Details(id.clone(), request, details));
            if search
                && sent.is_ok()
                && let Some(details) = find_cover(&session, title, artist)
            {
                let _ = outbox.send(Message::Details(id, request, details));
            }
        });
    }

    fn apply_details(&mut self, request: u64, details: Details) {
        if request != self.request {
            return;
        }
        // Обложку того же трека не теряем: она могла найтись в каталоге, а не у плеера.
        if details.cover.is_none() && details.same_track(&self.media.title, &self.media.artist) {
            return;
        }
        self.media.title = details.title;
        self.media.artist = details.artist;
        // Та же картинка остается тем же Arc, и UI не грузит ее заново.
        if self.media.cover.as_deref() != details.cover.as_ref() {
            self.media.cover = details.cover.map(Arc::new);
        }
    }

    fn read_playback(&mut self) -> Result<()> {
        let playback = self.session.GetPlaybackInfo()?;
        let status = match playback.PlaybackStatus()? {
            Status::Playing => PlaybackStatus::Playing,
            Status::Paused => PlaybackStatus::Paused,
            // Трек меняется, остаемся в прежнем состоянии, чтобы островок не мигал.
            Status::Changing | Status::Opened => self.media.status,
            _ => PlaybackStatus::Stopped,
        };
        // Скорость сообщают не все.
        let rate = playback.PlaybackRate().and_then(|r| r.Value());
        self.media
            .set_playback(status, rate.unwrap_or(1.0), Instant::now());

        let controls = playback.Controls()?;
        self.media.controls = Controls {
            toggle: controls.IsPlayPauseToggleEnabled()?
                || controls.IsPlayEnabled()?
                || controls.IsPauseEnabled()?,
            next: controls.IsNextEnabled()?,
            previous: controls.IsPreviousEnabled()?,
            seek: controls.IsPlaybackPositionEnabled()?,
        };
        Ok(())
    }

    fn read_timeline(&mut self) -> Result<()> {
        let properties = self.session.GetTimelineProperties()?;
        let timeline = Timeline {
            start: properties.StartTime()?.ticks(),
            end: properties.EndTime()?.ticks(),
            position: properties.Position()?.ticks(),
            updated: properties.LastUpdatedTime()?.ticks(),
        };
        // Старые данные второй раз не применяем: с тех пор могла быть пауза, о которой в них
        // ничего нет.
        if self.timeline != Some(timeline) {
            self.timeline = Some(timeline);
            let now = Instant::now();
            let age = timeline.age(DateTime::now().ticks());
            self.media.duration = timeline.duration();
            self.media
                .set_position(timeline.position(), now.checked_sub(age).unwrap_or(now));
        }
        Ok(())
    }

    fn execute(&mut self, command: &Command, outbox: Sender<Message>) -> Result<()> {
        let session = &self.session;
        let operation = match command {
            Command::TogglePlayPause(_) => session.TryTogglePlayPauseAsync()?,
            Command::Next(_) => session.TrySkipNextAsync()?,
            Command::Previous(_) => session.TrySkipPreviousAsync()?,
            Command::Seek(_, position) => {
                let start = self.timeline.map_or(0, |t| t.start);
                let operation =
                    session.TryChangePlaybackPositionAsync(start + to_ticks(*position))?;
                // Источник отвечает не сразу, а ползунок не должен отскакивать назад.
                self.media.set_position(*position, Instant::now());
                operation
            }
            Command::SetFavorite(..)
            | Command::SetVolume(_)
            | Command::SetSourceVolume(..)
            | Command::CatchVolumeKeys(_)
            | Command::Listen(_)
            | Command::SignIn
            | Command::SignOut => {
                return Ok(());
            }
        };
        // Ответа не ждем, чтобы не держать очередь.
        let command = command.clone();
        operation.when(move |result| {
            if !matches!(result, Ok(true)) {
                tracing::warn!(?command, ?result, "источник не выполнил команду");
                if let Command::Seek(id, _) = command {
                    let _ = outbox.send(Message::SeekRejected(id));
                }
            }
        })
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // Если источник уже закрылся, отписка вернет ошибку, и это нормально.
        let _ = self
            .session
            .RemoveMediaPropertiesChanged(self.properties_token);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback_token);
        let _ = self
            .session
            .RemoveTimelinePropertiesChanged(self.timeline_token);
    }
}

fn blank(id: SourceId, source_name: String) -> MediaSession {
    MediaSession {
        id,
        source_name,
        title: String::new(),
        artist: String::new(),
        cover: None,
        status: PlaybackStatus::Stopped,
        rate: 1.0,
        position: Duration::ZERO,
        duration: None,
        updated_at: Instant::now(),
        controls: Controls::default(),
        favorite: None,
        volume: None,
    }
}

fn read_details(session: &Session) -> Result<Details> {
    let properties = wait(session.TryGetMediaPropertiesAsync()?)?;
    Ok(Details {
        title: properties.Title()?.to_string_lossy(),
        artist: properties.Artist()?.to_string_lossy(),
        cover: read_cover(&properties).unwrap_or_else(|error| {
            tracing::debug!(%error, "обложка не прочитана");
            None
        }),
    })
}

/// Обложка трека, которую плеер не отдал вместе с названием. `None`, если ее нет нигде или трек
/// уже сменился.
fn find_cover(session: &Session, title: String, artist: String) -> Option<Details> {
    thread::sleep(COVER_DELAY);
    if let Ok(details) = read_details(session) {
        if !details.same_track(&title, &artist) {
            return None;
        }
        if details.cover.is_some() {
            return Some(details);
        }
    }
    match search_cover(&title, &artist) {
        Ok(Some(cover)) => {
            tracing::debug!(title, "обложка взята из каталога Яндекс Музыки");
            Some(Details {
                title,
                artist,
                cover: Some(cover),
            })
        }
        Ok(None) => {
            tracing::debug!(title, artist, "в каталоге Яндекс Музыки трека нет");
            None
        }
        Err(error) => {
            tracing::warn!(title, %error, "каталог Яндекс Музыки не ответил");
            None
        }
    }
}

fn search_cover(
    title: &str,
    artist: &str,
) -> std::result::Result<Option<Cover>, Box<dyn std::error::Error>> {
    let response = http::get(&yandex::search_url(title, artist))?;
    let Some(url) = yandex::cover_url(&response, title, artist)? else {
        return Ok(None);
    };
    Ok(Some(cover::decode(&http::get(&url)?)?))
}

fn read_cover(properties: &MediaProperties) -> Result<Option<Cover>> {
    // Ошибка здесь значит, что обложки нет.
    let Ok(thumbnail) = properties.Thumbnail() else {
        return Ok(None);
    };
    let stream = wait(thumbnail.OpenReadAsync()?)?;
    let size = stream.Size()?;
    if size == 0 || size > MAX_COVER_BYTES {
        return Ok(None);
    }
    let size = size as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    // Источник может отдать меньше, чем обещал.
    let loaded: u32 = wait(reader.LoadAsync(size)?.cast()?)?;
    let mut bytes = vec![0; loaded as usize];
    reader.ReadBytes(&mut bytes)?;

    cover::decode(&bytes).map(Some).or_else(|error| {
        tracing::debug!(%error, "формат обложки не поддерживается");
        Ok(None)
    })
}

/// Времена в тиках Windows по 100 нс. `updated` отсчитывается от 1601 года.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Timeline {
    start: i64,
    end: i64,
    position: i64,
    updated: i64,
}

impl Timeline {
    fn position(&self) -> Duration {
        from_ticks(self.position.saturating_sub(self.start))
    }

    fn duration(&self) -> Option<Duration> {
        let duration = from_ticks(self.end.saturating_sub(self.start));
        (!duration.is_zero()).then_some(duration)
    }

    /// Сколько прошло с тех пор, как источник записал позицию.
    fn age(&self, now: i64) -> Duration {
        // Ноль значит, что источник позицию никогда не обновлял.
        if self.updated == 0 {
            Duration::ZERO
        } else {
            from_ticks(now.saturating_sub(self.updated))
        }
    }
}

/// Отрицательное время превращается в ноль.
fn from_ticks(ticks: i64) -> Duration {
    let ticks = u64::try_from(ticks).unwrap_or(0);
    Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100)
}

fn to_ticks(time: Duration) -> i64 {
    (time.as_nanos() / 100).try_into().unwrap_or(i64::MAX)
}

/// Обработчик события, который кладет сообщение в очередь.
fn notify<S, A>(
    outbox: &Sender<Message>,
    message: impl Fn() -> Message + Send + Sync + 'static,
) -> TypedEventHandler<S, A>
where
    S: RuntimeType + 'static,
    A: RuntimeType + 'static,
{
    let outbox = outbox.clone();
    TypedEventHandler::new(move |_: Ref<S>, _: Ref<A>| {
        // Ошибка значит, что поток медиа завершился, сообщать некому.
        let _ = outbox.send(message());
        Ok(())
    })
}

/// Ждет асинхронную операцию WinRT не дольше [`TIMEOUT`].
fn wait<T: RuntimeType + 'static>(operation: IAsyncOperation<T>) -> Result<T> {
    if operation.Status()? == AsyncStatus::Started {
        let (sender, receiver) = channel();
        operation.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
            // Ошибка значит, что мы уже перестали ждать.
            let _ = sender.send(());
            Ok(())
        }))?;
        if receiver.recv_timeout(TIMEOUT).is_err() {
            return Err(Error::from_hresult(TIMED_OUT));
        }
    }
    operation.GetResults()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: i64 = 10_000_000;

    #[test]
    fn timeline_is_counted_from_its_start() {
        let timeline = Timeline {
            start: 10 * SECOND,
            end: 70 * SECOND,
            position: 25 * SECOND,
            updated: 1000 * SECOND,
        };
        assert_eq!(timeline.position(), Duration::from_secs(15));
        assert_eq!(timeline.duration(), Some(Duration::from_secs(60)));
        assert_eq!(timeline.age(1003 * SECOND), Duration::from_secs(3));
        // Часы источника могут спешить.
        assert_eq!(timeline.age(999 * SECOND), Duration::ZERO);
    }

    #[test]
    fn empty_timeline_has_no_duration_and_no_age() {
        let timeline = Timeline {
            start: 0,
            end: 0,
            position: 0,
            updated: 0,
        };
        assert_eq!(timeline.duration(), None);
        assert_eq!(timeline.age(i64::MAX), Duration::ZERO);
    }

    #[test]
    fn ticks_survive_a_round_trip() {
        let time = Duration::from_millis(123_456);
        assert_eq!(from_ticks(to_ticks(time)), time);
    }
}
