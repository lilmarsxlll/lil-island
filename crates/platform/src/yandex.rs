//! Поиск обложки в каталоге Яндекс Музыки, когда плеер не отдал ее Windows.
//!
//! API неофициальный. Поиск работает без токена, но только там, где доступна сама Яндекс Музыка.
//! Здесь только запрос и разбор ответа, в сеть ходит `windows/http.rs`.

use serde::Deserialize;

/// Ближайший готовый размер, который не меньше обложки в UI.
const COVER_SIZE: &str = "200x200";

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
    format!("https://api.music.yandex.net/search?text={text}&type=track&page=0&nocorrect=false")
}

/// Ссылка на обложку трека из ответа на [`search_url`]. Чужая обложка хуже, чем никакой, поэтому
/// название и артист должны совпасть.
pub(crate) fn cover_url(
    response: &[u8],
    title: &str,
    artist: &str,
) -> serde_json::Result<Option<String>> {
    let response: Response = serde_json::from_slice(response)?;
    let tracks = response.result.tracks.unwrap_or_default().results;
    let uri = tracks
        .into_iter()
        .filter(|track| track.matches(title, artist))
        .find_map(|track| track.cover_uri);
    // В ответе ссылка без протокола, а на месте размера стоит `%%`.
    Ok(uri.map(|uri| format!("https://{}", uri.replace("%%", COVER_SIZE))))
}

#[derive(Deserialize)]
struct Response {
    result: Found,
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
    title: String,
    /// Например, `Remastered`. Плеер может дописать это к названию, а может и нет.
    version: Option<String>,
    #[serde(default)]
    artists: Vec<Artist>,
    cover_uri: Option<String>,
}

#[derive(Deserialize)]
struct Artist {
    name: String,
}

impl Track {
    fn matches(&self, title: &str, artist: &str) -> bool {
        let title = key(title);
        let full = format!("{} {}", self.title, self.version.as_deref().unwrap_or(""));
        if title != key(&self.title) && title != key(&full) {
            return false;
        }
        // Плеер пишет всех артистов одной строкой, иногда не всех.
        let artist = key(artist);
        artist.is_empty() || self.artists.iter().any(|a| artist.contains(&key(&a.name)))
    }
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
        let right = "https://avatars.yandex.net/get-music-content/1/right/200x200";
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
