//! Обложка из файла картинки: квадрат небольшого размера, готовый для UI.

use image::{DynamicImage, ImageResult, imageops::FilterType};
use island_core::Cover;

/// С запасом на крупную обложку в развернутом островке и масштаб 200%.
const MAX_SIDE: u32 = 400;

pub(crate) fn decode(bytes: &[u8]) -> ImageResult<Cover> {
    Ok(square(&image::load_from_memory(bytes)?))
}

/// Вырезает середину: у видео обложки широкие.
fn square(image: &DynamicImage) -> Cover {
    let (width, height) = (image.width(), image.height());
    let crop = width.min(height);
    let side = crop.min(MAX_SIDE);
    let image = image
        .crop_imm((width - crop) / 2, (height - crop) / 2, crop, crop)
        .resize_exact(side, side, FilterType::Triangle);
    Cover {
        side,
        rgba: image.into_rgba8().into_raw(),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{ImageFormat, Rgb, RgbImage};

    use super::*;

    #[test]
    fn wide_picture_becomes_a_small_square_from_its_center() {
        // Красные края, зеленая середина.
        let image = RgbImage::from_fn(1280, 720, |x, _| {
            if (280..1000).contains(&x) {
                Rgb([0, 255, 0])
            } else {
                Rgb([255, 0, 0])
            }
        });
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png).unwrap();

        let cover = decode(png.get_ref()).unwrap();
        assert_eq!(cover.side, MAX_SIDE);
        assert_eq!(cover.rgba.len(), (MAX_SIDE * MAX_SIDE * 4) as usize);
        assert!(cover.rgba.chunks(4).all(|p| p == [0, 255, 0, 255]));
    }

    #[test]
    fn small_picture_is_not_enlarged_and_garbage_is_an_error() {
        assert_eq!(square(&DynamicImage::new_rgb8(40, 30)).side, 30);
        assert!(decode(b"not an image").is_err());
    }
}
