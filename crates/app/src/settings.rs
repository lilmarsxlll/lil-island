//! Файл настроек: чтение при запуске и запись места, куда островок перетащили.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use directories::ProjectDirs;
use island_core::Config;
use island_core::config::Position;
use toml_edit::{DocumentMut, Item};

pub fn load() -> Result<Config> {
    let path = path()?;
    let Some(text) = read(&path)? else {
        tracing::info!(path = %path.display(), "файла настроек нет, беру значения по умолчанию");
        return Ok(Config::default());
    };
    Config::from_toml(&text).with_context(|| format!("ошибка в настройках {}", path.display()))
}

/// Файл перечитывается: его могли поправить, пока виджет работает.
pub fn save_position(position: &Position) -> Result<()> {
    let path = path()?;
    let text = read(&path)?.unwrap_or_default();
    let text = with_position(&text, position)
        .with_context(|| format!("ошибка в настройках {}", path.display()))?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)
            .with_context(|| format!("не создается папка {}", folder.display()))?;
    }
    fs::write(&path, text).with_context(|| format!("не записывается {}", path.display()))
}

/// Windows: `%APPDATA%\lil-island\config\config.toml`, Linux: `~/.config/lil-island/config.toml`.
fn path() -> Result<PathBuf> {
    let dirs = ProjectDirs::from("", "", "lil-island").context("не найдена домашняя папка")?;
    Ok(dirs.config_dir().join("config.toml"))
}

/// `None`, если файла нет.
fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("не читается {}", path.display())),
    }
}

/// Меняет в тексте настроек раздел `[position]`, комментарии и остальное не трогает.
fn with_position(text: &str, position: &Position) -> Result<String> {
    let mut document: DocumentMut = text.parse()?;
    let section = document
        .entry("position")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .context("position должен быть разделом")?;
    for (key, item) in toml_edit::ser::to_document(position)?.iter() {
        let mut item = item.clone();
        // Комментарий в конце строки хранится вместе со значением.
        if let Some(value) = item.as_value_mut()
            && let Some(old) = section.get(key).and_then(Item::as_value)
        {
            *value.decor_mut() = old.decor().clone();
        }
        section.insert(key, item);
    }
    let new = document.to_string();
    // toml_edit переводит строки только через `\n`, а в Windows файл обычно с `\r\n`.
    if text.contains("\r\n") {
        Ok(new.replace("\r\n", "\n").replace('\n', "\r\n"))
    } else {
        Ok(new)
    }
}

#[cfg(test)]
mod tests {
    use island_core::config::Anchor;

    use super::*;

    const DEFAULT: &str = include_str!("../../../config/default.toml");

    fn position() -> Position {
        Position {
            monitor: 1,
            anchor: Anchor::BottomRight,
            offset: [24.0, 8.0],
        }
    }

    #[test]
    fn only_position_changes_and_comments_stay() {
        for newline in ["\n", "\r\n"] {
            let old = DEFAULT.replace("\r\n", "\n").replace('\n', newline);
            let expected = old
                .replace("monitor = 0 #", "monitor = 1 #")
                .replace("anchor = \"top-center\"", "anchor = \"bottom-right\"")
                .replace("offset = [0.0, 8.0]", "offset = [24.0, 8.0]");
            assert_eq!(with_position(&old, &position()).unwrap(), expected);
        }
    }

    #[test]
    fn position_is_added_when_there_was_none() {
        for old in ["", "[size]\nscale = 1.5\n", "position = { monitor = 3 }\n"] {
            let config = Config::from_toml(&with_position(old, &position()).unwrap()).unwrap();
            assert_eq!(config.position, position(), "{old}");
            assert_eq!(config.size, Config::from_toml(old).unwrap().size, "{old}");
        }
    }
}
