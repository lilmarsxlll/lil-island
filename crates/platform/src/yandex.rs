//! Яндекс Музыка: поиск обложки, когда плеер не отдал ее Windows, вход в аккаунт и лайки.
//!
//! API неофициальный. Поиск работает без токена, но только там, где доступна сама Яндекс Музыка.
//! Здесь только запросы и разбор ответов, в сеть ходит `windows/http.rs`.

use std::collections::HashSet;
use std::hash::{BuildHasher as _, Hasher as _, RandomState};
use std::time::Duration;

use serde::Deserialize;

/// Ближайший готовый размер, который не меньше обложки в UI.
const COVER_SIZE: &str = "400x400";
/// Насколько длительность в каталоге может отличаться от той, что сообщил плеер.
const DURATION_GAP_MS: u64 = 3000;

const API: &str = "https://api.music.yandex.net";
const OAUTH: &str = "https://oauth.yandex.ru";
/// Доступ к Музыке Яндекс дает только своим приложениям, поэтому входим как официальное для
/// Android. Эти значения одинаковы у всех его копий и открыто лежат в сторонних библиотеках,
/// например в `yandex-music` для Python.
const CLIENT_ID: &str = "23cabbbdc6cd418abb4b39c32c41195d";
const CLIENT_SECRET: &str = "53bc75238f0c4d08a118e51fe9203300";

/// С формой это POST, без нее GET.
pub(crate) struct Request {
    pub url: String,
    pub form: Option<String>,
    pub token: Option<String>,
}

impl Request {
    pub(crate) fn get(url: String) -> Self {
        Self {
            url,
            form: None,
            token: None,
        }
    }

    fn post(url: String, form: &[(&str, &str)]) -> Self {
        let form: Vec<String> = form
            .iter()
            .map(|(name, value)| format!("{name}={}", encode(value)))
            .collect();
        Self {
            form: Some(form.join("&")),
            ..Self::get(url)
        }
    }
}

/// Яндекс Музыка из Microsoft Store, с сайта или установленная из браузера.
pub(crate) fn is_source(app_id: &str, source_name: &str) -> bool {
    [app_id, source_name].iter().any(|text| {
        let text = key(text);
        ["yandexmusic", "yandexdesktopmusic", "яндексмузыка"]
            .iter()
            .any(|name| text.contains(name))
    })
}

pub(crate) fn search_url(title: &str, artist: &str) -> String {
    let text = encode(format!("{artist} {title}").trim());
    format!("{API}/search?text={text}&type=track&page=0&nocorrect=false")
}

/// Код, который пользователь вводит на странице Яндекса.
pub(crate) struct DeviceCode {
    device_code: String,
    pub user_code: String,
    pub url: String,
    /// Как часто спрашивать, введен ли код.
    pub interval: Duration,
    pub lifetime: Duration,
}

pub(crate) fn device_code_request() -> Request {
    // Случайные ключи хешера заменяют генератор случайных чисел, от номера ничего не зависит.
    let device = format!("{:016x}", RandomState::new().build_hasher().finish());
    let form = [
        ("client_id", CLIENT_ID),
        ("device_id", &device),
        ("device_name", "lil-island"),
    ];
    Request::post(format!("{OAUTH}/device/code"), &form)
}

pub(crate) fn device_code(response: &[u8]) -> Result<DeviceCode, Box<dyn std::error::Error>> {
    #[derive(Deserialize)]
    struct Code {
        device_code: String,
        user_code: String,
        verification_url: String,
        interval: u64,
        expires_in: u64,
    }
    let code: Code = serde_json::from_slice(response)?;
    // Эту строку откроет система, а она умеет запускать не только страницы.
    if !code.verification_url.starts_with("https://") {
        return Err("вместо страницы входа пришло что-то другое".into());
    }
    Ok(DeviceCode {
        device_code: code.device_code,
        user_code: code.user_code,
        url: code.verification_url,
        interval: Duration::from_secs(code.interval),
        lifetime: Duration::from_secs(code.expires_in),
    })
}

pub(crate) fn token_request(code: &DeviceCode) -> Request {
    let form = [
        ("grant_type", "device_code"),
        ("code", code.device_code.as_str()),
        ("client_id", CLIENT_ID),
        ("client_secret", CLIENT_SECRET),
    ];
    Request::post(format!("{OAUTH}/token"), &form)
}

pub(crate) enum SignIn {
    /// Код еще не введен.
    Waiting,
    /// Внутри токен.
    Done(String),
    Rejected(String),
}

pub(crate) fn sign_in(response: &[u8]) -> serde_json::Result<SignIn> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Answer {
        Token { access_token: String },
        Error { error: String },
    }
    Ok(match serde_json::from_slice(response)? {
        Answer::Token { access_token } => SignIn::Done(access_token),
        Answer::Error { error } if matches!(&*error, "authorization_pending" | "slow_down") => {
            SignIn::Waiting
        }
        Answer::Error { error } => SignIn::Rejected(error),
    })
}

pub(crate) fn account_request() -> Request {
    Request::get(format!("{API}/account/status"))
}

/// Номер пользователя. `None`, если сервис не узнал токен.
pub(crate) fn user_id(response: &[u8]) -> serde_json::Result<Option<String>> {
    #[derive(Deserialize)]
    struct Status {
        account: Account,
    }
    #[derive(Deserialize)]
    struct Account {
        uid: Option<Id>,
    }
    let response: Answer<Status> = serde_json::from_slice(response)?;
    Ok(response.result.account.uid.map(Id::into_string))
}

pub(crate) fn likes_request(user: &str) -> Request {
    // Ноль значит "весь список, а не только новое".
    let query = "if-modified-since-revision=0";
    Request::get(format!("{API}/users/{user}/likes/tracks?{query}"))
}

/// Номера всех треков с отметкой "Мне нравится".
pub(crate) fn liked_tracks(response: &[u8]) -> serde_json::Result<HashSet<String>> {
    #[derive(Deserialize)]
    struct Likes {
        library: Library,
    }
    #[derive(Deserialize)]
    struct Library {
        tracks: Vec<Liked>,
    }
    #[derive(Deserialize)]
    struct Liked {
        id: Id,
    }
    let response: Answer<Likes> = serde_json::from_slice(response)?;
    let tracks = response.result.library.tracks;
    Ok(tracks.into_iter().map(|t| t.id.into_string()).collect())
}

pub(crate) fn set_like_request(user: &str, track: &str, liked: bool) -> Request {
    let action = if liked { "add-multiple" } else { "remove" };
    let url = format!("{API}/users/{user}/likes/tracks/{action}");
    Request::post(url, &[("track-ids", track)])
}

/// На принятое изменение сервис отвечает новым номером версии списка.
pub(crate) fn like_accepted(response: &[u8]) -> serde_json::Result<bool> {
    let response: Answer<serde_json::Value> = serde_json::from_slice(response)?;
    Ok(response.result.get("revision").is_some())
}

/// Номера трека из ответа на [`search_url`], самый подходящий первым. Их может быть несколько:
/// одна запись часто лежит на разных альбомах.
///
/// Лайк чужому треку хуже, чем никакого, поэтому проверка строже, чем у обложки: ремикс и концерт
/// отличаем по длительности, а если плеер ее не сообщил, то по полному названию.
pub(crate) fn track_ids(
    response: &[u8],
    title: &str,
    artist: &str,
    seconds: Option<u64>,
) -> serde_json::Result<Vec<String>> {
    let response: Answer<Found> = serde_json::from_slice(response)?;
    if key(artist).is_empty() {
        return Ok(Vec::new());
    }
    let tracks = response.result.tracks.unwrap_or_default().results;
    let mut found: Vec<_> = tracks
        .into_iter()
        .filter(|track| track.matches(title, artist))
        .filter_map(|track| {
            let exact = key(title) == key(&track.full_title());
            let gap = match (seconds, track.duration_ms) {
                (Some(seconds), Some(duration)) => duration.abs_diff(seconds * 1000),
                _ if exact => 0,
                _ => return None,
            };
            (gap <= DURATION_GAP_MS).then_some((!exact, gap, track.id?.into_string()))
        })
        .collect();
    // Сортировка стабильная: при равенстве остается порядок поиска.
    found.sort_by_key(|(not_exact, gap, _)| (*not_exact, *gap));
    Ok(found.into_iter().map(|(_, _, id)| id).collect())
}

#[derive(Deserialize)]
struct Answer<T> {
    result: T,
}

/// Одни и те же номера приходят то числом, то строкой.
#[derive(Deserialize)]
#[serde(untagged)]
enum Id {
    Number(u64),
    Text(String),
}

impl Id {
    fn into_string(self) -> String {
        match self {
            Self::Number(id) => id.to_string(),
            Self::Text(id) => id,
        }
    }
}

/// Ссылка на обложку трека из ответа на [`search_url`]. Чужая обложка хуже, чем никакой, поэтому
/// название и артист должны совпасть.
pub(crate) fn cover_url(
    response: &[u8],
    title: &str,
    artist: &str,
) -> serde_json::Result<Option<String>> {
    let response: Answer<Found> = serde_json::from_slice(response)?;
    let tracks = response.result.tracks.unwrap_or_default().results;
    let uri = tracks
        .into_iter()
        .filter(|track| track.matches(title, artist))
        .find_map(|track| track.cover_uri);
    // В ответе ссылка без протокола, а на месте размера стоит `%%`.
    Ok(uri.map(|uri| format!("https://{}", uri.replace("%%", COVER_SIZE))))
}

#[derive(Deserialize)]
struct Found {
    /// Нет, если ничего не нашлось.
    tracks: Option<Tracks>,
}

#[derive(Default, Deserialize)]
struct Tracks {
    results: Vec<Track>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    id: Option<Id>,
    title: String,
    /// Например, `Remastered`. Плеер может дописать это к названию, а может и нет.
    version: Option<String>,
    #[serde(default)]
    artists: Vec<Artist>,
    cover_uri: Option<String>,
    duration_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Artist {
    name: String,
}

impl Track {
    fn full_title(&self) -> String {
        format!("{} {}", self.title, self.version.as_deref().unwrap_or(""))
    }

    fn matches(&self, title: &str, artist: &str) -> bool {
        let title = key(title);
        if title != key(&self.title) && title != key(&self.full_title()) {
            return false;
        }
        // Плеер пишет всех артистов одной строкой, иногда не всех.
        let artist = key(artist);
        artist.is_empty() || self.artists.iter().any(|a| artist.contains(&key(&a.name)))
    }
}

/// Одно и то же ли это название, если не смотреть на регистр, пробелы и знаки.
#[cfg(windows)]
pub(crate) fn same_text(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

/// Текст для сравнения: без регистра, пробелов и знаков.
fn key(text: &str) -> String {
    let text = text.to_lowercase().replace('\u{451}', "е");
    let letters: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
    // Бывают названия из одних знаков.
    if letters.is_empty() {
        text.trim().to_owned()
    } else {
        letters
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESPONSE: &str = r#"{
        "invocationInfo": {"req-id": "1"},
        "result": {"text": "запрос", "tracks": {"total": 4, "results": [
            {"id": 1, "title": "Маяк", "artists": [{"id": 1, "name": "Чужой"}],
             "coverUri": "avatars.yandex.net/get-music-content/1/wrong/%%"},
            {"id": "2", "title": "Маяк", "artists": [{"name": "Артист"}]},
            {"id": 3, "title": "Маяк", "version": "Remix",
             "artists": [{"name": "Гость"}, {"name": "Артист"}],
             "coverUri": "avatars.yandex.net/get-music-content/1/right/%%"}
        ]}}
    }"#;

    fn find(title: &str, artist: &str) -> Option<String> {
        cover_url(RESPONSE.as_bytes(), title, artist).unwrap()
    }

    #[test]
    fn yandex_music_is_recognized_and_others_are_not() {
        for (app_id, name) in [
            ("ru.yandex.desktop.music", "Яндекс Музыка"),
            ("A025C540.Yandex.Music_vfvw9svesycw6!App", ""),
            ("Chrome._crx_abc", "Яндекс.Музыка"),
        ] {
            assert!(is_source(app_id, name), "{app_id}");
        }
        for (app_id, name) in [
            ("Spotify.exe", "Spotify"),
            ("Yandex.ABC123", "Yandex"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe!App", "Музыка"),
        ] {
            assert!(!is_source(app_id, name), "{app_id}");
        }
    }

    #[test]
    fn cover_belongs_to_the_same_title_and_artist() {
        let right = "https://avatars.yandex.net/get-music-content/1/right/400x400";
        for (title, artist) in [
            ("Маяк", "Артист"),
            ("МАЯК (Remix)", "Гость, Артист"),
            ("Маяк", "Артист, Кто-то Еще"),
        ] {
            assert_eq!(find(title, artist).as_deref(), Some(right), "{title}");
        }
        assert_eq!(find("Маяк", "Другой"), None);
        assert_eq!(find("Маяк 2", "Артист"), None);
    }

    #[test]
    fn liked_track_is_chosen_by_version_and_duration() {
        let response = r#"{"result": {"tracks": {"results": [
            {"id": 1, "title": "Маяк", "version": "Live", "durationMs": 201000,
             "artists": [{"name": "Артист"}]},
            {"id": "2", "title": "Маяк", "durationMs": 157500, "artists": [{"name": "Артист"}]},
            {"id": 3, "title": "Маяк", "durationMs": 156000, "artists": [{"name": "Артист"}]},
            {"id": 4, "title": "Маяк", "durationMs": 156000, "artists": [{"name": "Чужой"}]}
        ]}}}"#;
        let find = |title, artist, seconds| {
            track_ids(response.as_bytes(), title, artist, seconds).unwrap()
        };
        assert_eq!(find("Маяк", "Артист", Some(156)), ["3", "2"]);
        // Плеер не назвал версию, но длительность ее выдает.
        assert_eq!(find("Маяк", "Артист", Some(200)), ["1"]);
        assert_eq!(find("Маяк (Live)", "Артист", None), ["1"]);
        assert_eq!(find("Маяк", "Артист", None), ["2", "3"]);
        assert!(find("Маяк", "Артист", Some(90)).is_empty());
        assert!(find("Маяк", "", Some(156)).is_empty());
    }

    #[test]
    fn sign_in_answers_are_understood() {
        let answer = |text: &str| sign_in(text.as_bytes()).unwrap();
        assert!(matches!(
            answer(r#"{"error": "authorization_pending", "error_description": "..."}"#),
            SignIn::Waiting
        ));
        assert!(matches!(
            answer(r#"{"error": "expired_token"}"#),
            SignIn::Rejected(_)
        ));
        assert!(matches!(answer(r#"{"access_token": "t"}"#), SignIn::Done(t) if t == "t"));

        let code = |url: &str| {
            let text = format!(
                r#"{{"device_code": "d", "user_code": "u", "verification_url": "{url}",
                "interval": 5, "expires_in": 300}}"#
            );
            device_code(text.as_bytes())
        };
        assert!(code("https://ya.ru/device").is_ok());
        assert!(code("file:///c:/windows/system32/calc.exe").is_err());
    }

    #[test]
    fn likes_and_user_are_read_with_any_kind_of_number() {
        let likes = br#"{"result": {"library": {"uid": 1, "tracks": [{"id": "5"}, {"id": 6}]}}}"#;
        let likes = liked_tracks(likes).unwrap();
        assert!(likes.contains("5") && likes.contains("6"));
        let user = |text: &str| user_id(text.as_bytes()).unwrap();
        assert_eq!(
            user(r#"{"result": {"account": {"uid": 42}}}"#).as_deref(),
            Some("42")
        );
        assert_eq!(user(r#"{"result": {"account": {"now": "x"}}}"#), None);
        assert!(like_accepted(br#"{"result": {"revision": 9}}"#).unwrap());
        assert!(!like_accepted(br#"{"result": "error"}"#).unwrap());
    }

    #[test]
    fn empty_answer_is_not_an_error_but_garbage_is() {
        let empty = br#"{"result": {"text": "abc"}}"#;
        assert_eq!(cover_url(empty, "a", "b").unwrap(), None);
        let error = br#"{"error": {"name": "Unavailable For Legal Reasons"}}"#;
        assert!(cover_url(error, "a", "b").is_err());
    }

    #[test]
    fn letters_and_signs_are_compared_loosely() {
        assert_eq!(key("Зел\u{451}ный  Свет!"), key("зеленый свет"));
        assert_ne!(key("???"), key("!!!"));
    }

    #[test]
    fn query_is_safe_for_a_url() {
        assert_eq!(
            search_url("R&B #1", "Да"),
            "https://api.music.yandex.net/search?text=%D0%94%D0%B0%20R%26B%20%231\
             &type=track&page=0&nocorrect=false"
        );
    }
}
