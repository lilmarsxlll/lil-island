//! Иконка программы: для трея и для окон. В сам `.exe` ее вшивает `build.rs`.

use eframe::egui::IconData;
use eframe::icon_data::from_png_bytes;

macro_rules! icons {
    ($($side:literal),+) => {
        [$(($side, include_bytes!(concat!("../icons/", $side, ".png")))),+]
    };
}

/// Стороны в пикселях и сами картинки, от меньшей к большей. Каждая уменьшена заранее, а на мелких
/// пальма крупнее, иначе ее не разглядеть.
const ICONS: [(u32, &[u8]); 9] = icons!(16, 20, 24, 28, 32, 40, 48, 64, 256);

/// Самая маленькая картинка не меньше `side`: уменьшенная выглядит лучше растянутой.
pub fn with_side(side: u32) -> IconData {
    let (_, png) = ICONS
        .into_iter()
        .find(|(size, _)| *size >= side)
        .unwrap_or(ICONS[ICONS.len() - 1]);
    from_png_bytes(png).expect("иконка проверена тестом")
}

/// Для заголовка окна, панели задач и Alt+Tab.
pub fn window() -> IconData {
    with_side(64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_its_size_and_transparent_corners() {
        for (side, _) in ICONS {
            let icon = with_side(side);
            assert_eq!((icon.width, icon.height), (side, side));
            assert_eq!(icon.rgba.len(), (side * side * 4) as usize);
            assert!(icon.rgba[3] < 128, "{side}");
            let middle = ((side / 2 * side + side / 2) * 4 + 3) as usize;
            assert_eq!(icon.rgba[middle], 0xff, "{side}");
        }
    }

    #[test]
    fn missing_size_takes_the_next_bigger_one() {
        assert_eq!(with_side(17).width, 20);
        assert_eq!(with_side(1).width, 16);
        assert_eq!(with_side(1000).width, 256);
    }
}
