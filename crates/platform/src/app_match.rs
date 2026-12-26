//! Какому приложению принадлежит процесс.
//!
//! Медиа Windows подписывает идентификатором приложения (AppUserModelId), а звук номером
//! процесса. Прямой связи между ними нет, поэтому сравниваем пакет и имя `.exe`.

/// Приложение из списка медиа.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct App {
    /// Пакет Microsoft Store.
    family: Option<String>,
    /// Возможные имена `.exe`.
    names: Vec<String>,
}

/// Процесс, который выводит звук.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Process {
    family: Option<String>,
    name: String,
}

impl App {
    /// `target` это программа, на которую указывает ярлык приложения в меню Пуск.
    pub(crate) fn new(app_id: &str, target: Option<&str>) -> Self {
        // `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`: до знака `!` стоит имя пакета.
        if let Some((family, _)) = app_id.split_once('!') {
            return Self {
                family: Some(family.to_lowercase()),
                names: Vec::new(),
            };
        }
        let id = stem(app_id);
        // Установленные сайты запускает `chrome_proxy.exe`, а играет сам `chrome.exe`.
        let target = target.map(|path| stem(path).trim_end_matches("_proxy"));
        // `Chrome.UserData.Profile1` дает `Chrome`, `com.squirrel.Discord.Discord` дает `Discord`.
        let names = target
            .into_iter()
            .chain([id])
            .chain(id.split('.').next())
            .chain(id.rsplit('.').next())
            .filter(|name| !name.is_empty())
            .map(str::to_lowercase)
            .collect();
        Self {
            family: None,
            names,
        }
    }

    pub(crate) fn owns(&self, process: &Process) -> bool {
        match &self.family {
            Some(family) => process.family.as_ref() == Some(family),
            None => self.names.contains(&process.name),
        }
    }
}

impl Process {
    pub(crate) fn new(path: &str, family: Option<&str>) -> Self {
        Self {
            family: family.map(str::to_lowercase),
            name: stem(path).to_lowercase(),
        }
    }

    /// Имя `.exe` маленькими буквами.
    #[cfg(windows)]
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

/// Имя файла без пути и без `.exe`.
pub(crate) fn stem(path: &str) -> &str {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    match name.len().checked_sub(4) {
        Some(end) if name.is_char_boundary(end) && name[end..].eq_ignore_ascii_case(".exe") => {
            &name[..end]
        }
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_is_found_by_its_process() {
        for (app_id, target, path) in [
            ("Spotify.exe", None, r"C:\Apps\Spotify.exe"),
            (r"{6D809377}\VideoLAN\VLC\vlc.exe", None, r"C:\VLC\VLC.EXE"),
            ("Chrome", None, r"C:\Chrome\chrome.exe"),
            ("Chrome.UserData.Profile1", None, r"C:\Chrome\chrome.exe"),
            (
                "308046B0AF4A39CB",
                Some(r"C:\Mozilla\firefox.exe"),
                r"C:\Mozilla\firefox.exe",
            ),
            (
                "ru.yandex.desktop.music",
                Some(r"C:\Яндекс Музыка\Яндекс Музыка.exe"),
                r"C:\Яндекс Музыка\ЯНДЕКС МУЗЫКА.exe",
            ),
            (
                "com.squirrel.Discord.Discord",
                Some(r"C:\Discord\Update.exe"),
                r"C:\Discord\app-1.0\Discord.exe",
            ),
            (
                "Chrome._crx_abc",
                Some(r"C:\Chrome\chrome_proxy.exe"),
                r"C:\Chrome\chrome.exe",
            ),
        ] {
            let app = App::new(app_id, target);
            assert!(app.owns(&Process::new(path, None)), "{app_id}");
            assert!(!app.owns(&Process::new(r"C:\Games\game.exe", None)));
        }
    }

    #[test]
    fn store_app_is_found_by_its_package() {
        let app = App::new("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", None);
        let path = r"C:\WindowsApps\Spotify.exe";
        let family = Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0");
        assert!(app.owns(&Process::new(path, family)));
        // Та же программа, но поставленная отдельно от магазина.
        assert!(!app.owns(&Process::new(path, None)));
        assert!(!app.owns(&Process::new(path, Some("Other_123"))));
    }
}
