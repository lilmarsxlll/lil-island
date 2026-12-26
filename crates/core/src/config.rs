//! Настройки виджета. Формат файла: TOML, пример лежит в `config/default.toml`.

use std::fmt;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub colors: Colors,
    pub size: Size,
    pub position: Position,
    pub behavior: Behavior,
}

impl Config {
    pub fn from_toml(text: &str) -> Result<Self, toml_edit::de::Error> {
        toml_edit::de::from_str(text)
    }
}

/// Интенсивность, при которой цвет такой, как записан в настройках.
pub const FULL_INTENSITY: u8 = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub background: Color,
    pub text: Color,
    pub text_muted: Color,
    /// Ползунки, время трека, выбранный источник.
    pub accent: Color,
    /// Фон дорожек и неактивных кнопок.
    pub surface: Color,
    #[serde(deserialize_with = "up_to::<FULL_INTENSITY, _>")]
    pub background_intensity: u8,
    #[serde(deserialize_with = "up_to::<FULL_INTENSITY, _>")]
    pub text_intensity: u8,
    #[serde(deserialize_with = "up_to::<FULL_INTENSITY, _>")]
    pub accent_intensity: u8,
    /// Прозрачность фона островка в процентах: 0 сплошной, 100 фона не видно.
    #[serde(deserialize_with = "up_to::<100, _>")]
    pub transparency: u8,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            background: Color([0x00, 0x00, 0x00, 0xff]),
            text: Color([0xff, 0xff, 0xff, 0xff]),
            text_muted: Color([0x9a, 0x9a, 0xa2, 0xff]),
            accent: Color([0xff, 0xcc, 0x33, 0xff]),
            surface: Color([0x2a, 0x2a, 0x2e, 0xff]),
            background_intensity: FULL_INTENSITY,
            text_intensity: FULL_INTENSITY,
            accent_intensity: FULL_INTENSITY,
            transparency: 0,
        }
    }
}

impl Colors {
    /// Подбирает второстепенный текст и дорожки под цвета фона и текста, иначе на светлом фоне они
    /// остались бы от темного.
    pub fn update_shades(&mut self) {
        let background = self.background.with_intensity(self.background_intensity);
        let text = self.text.with_intensity(self.text_intensity);
        // Доли такие же, как у цветов по умолчанию.
        self.text_muted = background.mix(text, 0.6);
        self.surface = background.mix(text, 0.17);
    }
}

/// Размеры в логических пикселях, до умножения на `scale`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Size {
    pub scale: f32,
    /// Ширина и высота в покое (часы).
    pub clock: [f32; 2],
    /// Медиа и громкость.
    pub compact: [f32; 2],
    pub notification: [f32; 2],
    /// При наведении.
    pub expanded: [f32; 2],
    /// Максимальный радиус скругления.
    pub corner_radius: f32,
}

impl Default for Size {
    fn default() -> Self {
        Self {
            scale: 1.0,
            clock: [120.0, 36.0],
            compact: [320.0, 36.0],
            notification: [340.0, 64.0],
            expanded: [380.0, 196.0],
            corner_radius: 32.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Position {
    /// Номер монитора, 0 это основной.
    pub monitor: usize,
    pub anchor: Anchor,
    /// Отступ от края экрана внутрь, а для `*-center` по горизонтали сдвиг вправо.
    pub offset: [f32; 2],
}

impl Default for Position {
    fn default() -> Self {
        Self {
            monitor: 0,
            anchor: Anchor::TopCenter,
            offset: [0.0, 8.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    pub const ALL: [Self; 6] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    /// Доля свободного места слева и сверху: 0.0, 0.5 или 1.0.
    pub fn factors(self) -> [f32; 2] {
        match self {
            Self::TopLeft => [0.0, 0.0],
            Self::TopCenter => [0.5, 0.0],
            Self::TopRight => [1.0, 0.0],
            Self::BottomLeft => [0.0, 1.0],
            Self::BottomCenter => [0.5, 1.0],
            Self::BottomRight => [1.0, 1.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Behavior {
    /// Формат часов в синтаксисе strftime.
    pub clock_format: String,
    /// Сколько показывать громкость, мс.
    pub volume_ms: u64,
    /// Сколько показывать одно уведомление, мс.
    pub notification_ms: u64,
    /// Пауза перед сворачиванием, когда курсор ушел, мс.
    pub collapse_delay_ms: u64,
    /// Плавность анимаций: 0 без анимаций, 50 самые медленные.
    #[serde(deserialize_with = "up_to::<50, _>")]
    pub animation: u8,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            clock_format: "%H:%M".into(),
            volume_ms: 1500,
            notification_ms: 4000,
            collapse_delay_ms: 50,
            animation: 20,
        }
    }
}

/// Целое число от 0 до `MAX`.
fn up_to<'de, const MAX: u8, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(deserializer)?;
    u8::try_from(value)
        .ok()
        .filter(|value| *value <= MAX)
        .ok_or_else(|| D::Error::custom(format!("ожидалось число от 0 до {MAX}, получено {value}")))
}

/// Цвет RGBA. В файле записывается как `#RRGGBB` или `#RRGGBBAA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(pub [u8; 4]);

impl Color {
    /// 0 дает серый той же яркости, [`FULL_INTENSITY`] сам цвет.
    pub fn with_intensity(self, intensity: u8) -> Self {
        let [r, g, b, a] = self.0;
        let gray = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
        let gray = gray.round() as u8;
        let share = f32::from(intensity) / f32::from(FULL_INTENSITY);
        Self([gray, gray, gray, a]).mix(self, share)
    }

    /// У черного, белого и серого интенсивность ничего не меняет.
    pub fn is_gray(self) -> bool {
        let [r, g, b, _] = self.0;
        r == g && g == b
    }

    /// `share` это доля `other`, от 0.0 до 1.0.
    fn mix(self, other: Self, share: f32) -> Self {
        Self(std::array::from_fn(|i| {
            let (from, to) = (f32::from(self.0[i]), f32::from(other.0[i]));
            (from + (to - from) * share).round() as u8
        }))
    }
}

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let error = || format!("ожидался цвет #RRGGBB или #RRGGBBAA, получено {text:?}");
        let hex = text.strip_prefix('#').ok_or_else(error)?;
        if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error());
        }
        let mut rgba = [0xff; 4];
        for (i, channel) in rgba.iter_mut().take(hex.len() / 2).enumerate() {
            *channel = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| error())?;
        }
        Ok(Self(rgba))
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b, a] = self.0;
        write!(f, "#{r:02x}{g:02x}{b:02x}")?;
        if a != 0xff {
            write!(f, "{a:02x}")?;
        }
        Ok(())
    }
}

impl From<Color> for String {
    fn from(color: Color) -> Self {
        color.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_config_matches_defaults() {
        let text = include_str!("../../../config/default.toml");
        assert_eq!(Config::from_toml(text).unwrap(), Config::default());
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let config = Config::from_toml("[position]\nanchor = \"bottom-right\"").unwrap();
        assert_eq!(config.position.anchor, Anchor::BottomRight);
        assert_eq!(config.size, Size::default());
    }

    #[test]
    fn colors_are_parsed_and_validated() {
        let parse = |s: &str| Color::try_from(s.to_owned());
        assert_eq!(parse("#ff000080").unwrap(), Color([255, 0, 0, 128]));
        assert_eq!(parse("#ff0000").unwrap().to_string(), "#ff0000");
        for bad in ["ff0000", "#ff00", "#gg0000", "#яяя"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn intensity_goes_from_gray_to_the_color_itself() {
        let color = Color([255, 204, 51, 128]);
        assert_eq!(color.with_intensity(50), color);
        assert_eq!(color.with_intensity(0), Color([202, 202, 202, 128]));
        assert_eq!(color.with_intensity(25), Color([229, 203, 127, 128]));
        for gray in [0, 128, 255] {
            let gray = Color([gray, gray, gray, 255]);
            assert!(gray.is_gray());
            assert_eq!(gray.with_intensity(0), gray);
        }

        let parse = |value: u8| Config::from_toml(&format!("[colors]\ntext_intensity = {value}"));
        assert_eq!(parse(7).unwrap().colors.text_intensity, 7);
        let error = parse(51).unwrap_err().to_string();
        assert!(error.contains("от 0 до 50"), "{error}");
    }

    #[test]
    fn shades_follow_the_background_and_the_text() {
        let mut colors = Colors {
            background: Color([255, 255, 255, 255]),
            text: Color([200, 0, 0, 255]),
            ..Colors::default()
        };
        colors.update_shades();
        assert_eq!(colors.text_muted, Color([222, 102, 102, 255]));
        assert_eq!(colors.surface, Color([246, 212, 212, 255]));

        // У темы по умолчанию оттенки почти не сдвигаются.
        let old = Colors::default();
        let mut new = old.clone();
        new.update_shades();
        for (old, new) in [(old.text_muted, new.text_muted), (old.surface, new.surface)] {
            for (old, new) in old.0.into_iter().zip(new.0) {
                assert!(old.abs_diff(new) <= 9, "{old} {new}");
            }
        }
    }

    #[test]
    fn transparency_is_a_percentage() {
        let parse = |value: &str| Config::from_toml(&format!("[colors]\ntransparency = {value}"));
        for good in [0, 35, 100] {
            assert_eq!(
                parse(&good.to_string()).unwrap().colors.transparency,
                good,
                "{good}"
            );
        }
        for bad in ["-1", "101", "300"] {
            let error = parse(bad).unwrap_err().to_string();
            assert!(error.contains("от 0 до 100"), "{error}");
        }
    }

    #[test]
    fn animation_goes_up_to_fifty() {
        let parse = |value: u8| Config::from_toml(&format!("[behavior]\nanimation = {value}"));
        assert_eq!(parse(50).unwrap().behavior.animation, 50);
        let error = parse(51).unwrap_err().to_string();
        assert!(error.contains("от 0 до 50"), "{error}");
    }
}
