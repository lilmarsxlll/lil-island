//! Файл настроек: чтение при запуске и запись того, что поменяли мышью или в меню трея.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use directories::ProjectDirs;
use island_core::Config;
use island_core::config::{Colors, Position, Size};
use toml_edit::{Array, DocumentMut, Item};

pub fn load() -> Result<Config> {
    let path = path()?;
    let Some(text) = read(&path)? else {
        tracing::info!(path = %path.display(), "файла настроек нет, беру значения по умолчанию");
        return Ok(Config::default());
    };
    Config::from_toml(&text).with_context(|| format!("ошибка в настройках {}", path.display()))
}

pub fn save_position(position: &Position) -> Result<()> {
    save("position", &toml_edit::ser::to_document(position)?)
}

pub fn save_transparency(percent: u8) -> Result<()> {
    save("colors", &transparency(percent))
}

/// Все цвета и их интенсивность.
pub fn save_colors(colors: &Colors) -> Result<()> {
    save("colors", &color_values(colors)?)
}

/// Масштаб и размеры, которые выбирают в окне настроек.
pub fn save_size(size: &Size) -> Result<()> {
    save("size", &size_values(size))
}

pub fn save_animation(smoothness: u8) -> Result<()> {
    let mut values = DocumentMut::new();
    values["animation"] = toml_edit::value(i64::from(smoothness));
    save("behavior", &values)
}

fn transparency(percent: u8) -> DocumentMut {
    let mut values = DocumentMut::new();
    values["transparency"] = toml_edit::value(i64::from(percent));
    values
}

fn color_values(colors: &Colors) -> Result<DocumentMut> {
    let mut values = toml_edit::ser::to_document(colors)?;
    // Прозрачность выбирают отдельно, ее сохраняет `save_transparency`.
    values.remove("transparency");
    Ok(values)
}

fn size_values(size: &Size) -> DocumentMut {
    // Без округления 1.15 записалось бы как 1.149999976158142.
    let round = |value: f32| (f64::from(value) * 100.0).round() / 100.0;
    let mut values = DocumentMut::new();
    values["scale"] = toml_edit::value(round(size.scale));
    // Высота у часов та же, что у остальных свернутых видов.
    values["clock"] = toml_edit::value(Array::from_iter(size.clock.map(round)));
    values["compact"] = toml_edit::value(Array::from_iter(size.compact.map(round)));
    values["expanded"] = toml_edit::value(Array::from_iter(size.expanded.map(round)));
    values
}

/// Файл перечитывается: его могли поправить, пока виджет работает.
fn save(section: &str, values: &DocumentMut) -> Result<()> {
    let path = path()?;
    let text = read(&path)?.unwrap_or_default();
    let text = with_values(&text, section, values)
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

/// Меняет в разделе `name` только поля из `values`, комментарии и остальное не трогает.
fn with_values(text: &str, name: &str, values: &DocumentMut) -> Result<String> {
    let mut document: DocumentMut = text.parse()?;
    let section = document
        .entry(name)
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .with_context(|| format!("{name} должен быть разделом"))?;
    for (key, item) in values.iter() {
        let mut item = item.clone();
        // Комментарий в конце строки хранится вместе со значением.
        if let Some(value) = item.as_value_mut()
            && let Some(old) = section.get(key).and_then(Item::as_value)
        {
            *value.decor_mut() = old.decor().clone();
        }
        // `insert` заменил бы и ключ, а с ним пропал бы комментарий над строкой.
        if let Some(old) = section.get_mut(key) {
            *old = item;
        } else {
            section.insert(key, item);
        }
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
    use island_core::config::{Anchor, Color};

    use super::*;

    const DEFAULT: &str = include_str!("../../../config/default.toml");

    fn position() -> Position {
        Position {
            monitor: 1,
            anchor: Anchor::BottomRight,
            offset: [24.0, 8.0],
        }
    }

    fn with_position(text: &str) -> String {
        let values = toml_edit::ser::to_document(&position()).unwrap();
        with_values(text, "position", &values).unwrap()
    }

    #[test]
    fn only_position_changes_and_comments_stay() {
        for newline in ["\n", "\r\n"] {
            let old = DEFAULT.replace("\r\n", "\n").replace('\n', newline);
            let expected = old
                .replace("monitor = 0 #", "monitor = 1 #")
                .replace("anchor = \"top-center\"", "anchor = \"bottom-right\"")
                .replace("offset = [0.0, 8.0]", "offset = [24.0, 8.0]");
            assert_eq!(with_position(&old), expected);
        }
    }

    #[test]
    fn only_chosen_sizes_change_and_they_stay_short() {
        for (scale, text) in [(1.15, "1.15"), (2.0, "2.0"), (2.5, "2.5")] {
            let size = Size {
                scale,
                clock: [120.0, 44.0],
                compact: [400.0, 44.0],
                expanded: [520.0, 160.0],
                ..Size::default()
            };
            let expected = DEFAULT
                .replace("scale = 1.0 #", &format!("scale = {text} #"))
                .replace("clock = [120.0, 36.0]", "clock = [120.0, 44.0]")
                .replace("compact = [320.0, 36.0]", "compact = [400.0, 44.0]")
                .replace("expanded = [380.0, 196.0]", "expanded = [520.0, 160.0]");
            let new = with_values(DEFAULT, "size", &size_values(&size)).unwrap();
            assert_eq!(new, expected);
            assert_eq!(Config::from_toml(&new).unwrap().size, size);
        }
    }

    #[test]
    fn position_is_added_when_there_was_none() {
        for old in ["", "[size]\nscale = 1.5\n", "position = { monitor = 3 }\n"] {
            let config = Config::from_toml(&with_position(old)).unwrap();
            assert_eq!(config.position, position(), "{old}");
            assert_eq!(config.size, Config::from_toml(old).unwrap().size, "{old}");
        }
    }

    #[test]
    fn colors_are_saved_without_transparency_and_comments_stay() {
        let colors = Colors {
            accent: Color([0x11, 0x22, 0x33, 0xff]),
            accent_intensity: 30,
            transparency: 70,
            ..Colors::default()
        };
        let expected = DEFAULT
            .replace("accent = \"#ffcc33\"", "accent = \"#112233\"")
            .replace("accent_intensity = 50", "accent_intensity = 30");
        let new = with_values(DEFAULT, "colors", &color_values(&colors).unwrap()).unwrap();
        assert_eq!(new, expected);
        let saved = Config::from_toml(&new).unwrap().colors;
        assert_eq!(
            saved,
            Colors {
                transparency: 0,
                ..colors
            }
        );
    }

    #[test]
    fn only_transparency_changes_and_the_rest_of_colors_stays() {
        let expected = DEFAULT.replace("transparency = 0 #", "transparency = 40 #");
        assert_ne!(expected, DEFAULT);
        let new = with_values(DEFAULT, "colors", &transparency(40)).unwrap();
        assert_eq!(new, expected);

        for old in ["", "[colors]\ntext = \"#112233\"\n\n[size]\nscale = 1.5\n"] {
            let new = with_values(old, "colors", &transparency(40)).unwrap();
            let mut config = Config::from_toml(&new).unwrap();
            assert_eq!(config.colors.transparency, 40, "{old}");
            config.colors.transparency = 0;
            assert_eq!(config, Config::from_toml(old).unwrap(), "{old}");
        }
    }
}
