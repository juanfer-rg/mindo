//! Prepares pixels outside the main thread, so that drawing a frame is only
//! placing textures.

use fast_image_resize::{PixelType, ResizeOptions, Resizer, images};
use gtk::{gdk, glib, prelude::*};
use image::RgbImage;

/// The shape of every card, whatever the shape of the image: wallpapers are
/// also cropped around the centre.
pub const CARD_ASPECT: f64 = 16.0 / 9.0;
/// Relative to the width of the card.
pub const CORNER_RADIUS: f64 = 0.028;
/// The blur is computed at this size and enlarged by the graphics card.
const BLUR_SIZE: (u32, u32) = (192, 108);
const BLUR_RADIUS: usize = 4;

/// Four bytes per pixel, with the colours multiplied by the alpha.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Pixels {
    pub fn into_texture(self) -> gdk::Texture {
        gdk::MemoryTexture::new(
            self.width as i32,
            self.height as i32,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &glib::Bytes::from_owned(self.data),
            self.width as usize * 4,
        )
        .upcast()
    }
}

/// A card as large as the image allows, up to `width`.
pub fn card(image: &RgbImage, width: u32) -> Option<Pixels> {
    let (w, h) = (f64::from(image.width()), f64::from(image.height()));
    let width = f64::from(width).min(w).min(h * CARD_ASPECT).round().max(1.0);
    let height = (width / CARD_ASPECT).round().max(1.0);
    let mut card = opaque(&cover(image, width as u32, height as u32)?);
    round_corners(&mut card);
    Some(card)
}

pub fn blurred(image: &RgbImage) -> Option<Pixels> {
    let mut small = cover(image, BLUR_SIZE.0, BLUR_SIZE.1)?;
    let (width, height) = (small.width() as usize, small.height() as usize);
    // Three boxes are almost a Gaussian.
    for _ in 0..3 {
        for y in 0..height {
            box_blur(&mut small, y * width, 1, width);
        }
        for x in 0..width {
            box_blur(&mut small, x, width, height);
        }
    }
    Some(opaque(&small))
}

pub fn opaque(image: &RgbImage) -> Pixels {
    let mut data = Vec::with_capacity(image.len() / 3 * 4);
    for &[r, g, b] in image.as_raw().as_chunks().0 {
        data.extend([r, g, b, 255]);
    }
    Pixels { width: image.width(), height: image.height(), data }
}

/// Shown while the image of a card is not ready.
pub fn placeholder() -> Pixels {
    let mut card = opaque(&RgbImage::from_pixel(320, 180, image::Rgb([38, 38, 42])));
    round_corners(&mut card);
    card
}

/// Fills the size and crops what is left over.
fn cover(image: &RgbImage, width: u32, height: u32) -> Option<RgbImage> {
    let source =
        images::ImageRef::new(image.width(), image.height(), image.as_raw(), PixelType::U8x3)
            .ok()?;
    let mut result = images::Image::new(width, height, PixelType::U8x3);
    let options = ResizeOptions::new().fit_into_destination(Some((0.5, 0.5)));
    Resizer::new().resize(&source, &mut result, &options).ok()?;
    RgbImage::from_raw(width, height, result.into_vec())
}

fn round_corners(card: &mut Pixels) {
    let (width, height) = (card.width as usize, card.height as usize);
    let radius = f64::from(card.width) * CORNER_RADIUS;
    let size = radius.ceil() as usize;
    for y in 0..size.min(height) {
        for x in 0..size.min(width) {
            let (dx, dy) = (radius - (x as f64 + 0.5), radius - (y as f64 + 0.5));
            let outside = if dx > 0.0 && dy > 0.0 { dx.hypot(dy) - radius } else { -1.0 };
            let coverage = (0.5 - outside).clamp(0.0, 1.0);
            for (x, y) in
                [(x, y), (width - 1 - x, y), (x, height - 1 - y), (width - 1 - x, height - 1 - y)]
            {
                let at = (y * width + x) * 4;
                for byte in &mut card.data[at..at + 4] {
                    *byte = (f64::from(*byte) * coverage).round() as u8;
                }
            }
        }
    }
}

/// Averages each pixel of a line with its neighbours. The ones beyond the ends
/// repeat the last one.
fn box_blur(image: &mut RgbImage, start: usize, step: usize, count: usize) {
    let data: &mut [u8] = image;
    for channel in 0..3 {
        let at = |i: usize| (start + i * step) * 3 + channel;
        let line: Vec<u32> = (0..count).map(|i| u32::from(data[at(i)])).collect();
        let pixel = |i: isize| line[i.clamp(0, count as isize - 1) as usize];
        let radius = BLUR_RADIUS as isize;
        let size = 2 * BLUR_RADIUS as u32 + 1;
        let mut sum: u32 = (-radius..=radius).map(pixel).sum();
        for i in 0..count {
            data[at(i)] = ((sum + size / 2) / size) as u8;
            sum = sum + pixel(i as isize + radius + 1) - pixel(i as isize - radius);
        }
    }
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::*;

    #[test]
    fn cards_have_the_same_shape_and_are_not_enlarged() {
        for (image, width, expected) in [
            ((512, 288), 1000, (512, 288)),
            ((288, 512), 1000, (288, 162)),
            ((512, 200), 1000, (356, 200)),
            ((1920, 1080), 640, (640, 360)),
            ((1, 1), 640, (1, 1)),
        ] {
            let card = card(&RgbImage::new(image.0, image.1), width).unwrap();
            assert_eq!((card.width, card.height), expected, "{image:?}");
            assert_eq!(card.data.len(), (card.width * card.height * 4) as usize);
        }
    }

    #[test]
    fn the_corners_are_transparent_and_the_rest_is_not() {
        let card = card(&RgbImage::from_pixel(640, 360, Rgb([200, 100, 50])), 640).unwrap();
        let pixel = |x: usize, y: usize| &card.data[(y * 640 + x) * 4..][..4];
        for (x, y) in [(0, 0), (639, 0), (0, 359), (639, 359)] {
            assert_eq!(pixel(x, y), [0; 4]);
        }
        for (x, y) in [(320, 0), (0, 180), (639, 180), (320, 359), (30, 30)] {
            assert_eq!(pixel(x, y), [200, 100, 50, 255]);
        }
    }

    #[test]
    fn the_blur_keeps_a_flat_colour_and_softens_an_edge() {
        let flat = blurred(&RgbImage::from_pixel(400, 300, Rgb([10, 120, 250]))).unwrap();
        assert!(flat.data.as_chunks().0.iter().all(|pixel| *pixel == [10, 120, 250, 255]));

        let edge = RgbImage::from_fn(192, 108, |x, _| Rgb([if x < 96 { 0 } else { 240 }; 3]));
        let edge = blurred(&edge).unwrap();
        let row: Vec<_> = (0..192).map(|x| edge.data[(50 * 192 + x) * 4]).collect();
        assert!(row.is_sorted());
        assert_eq!((row[0], row[191]), (0, 240));
        assert!((100..140).contains(&row[95]), "{}", row[95]);
    }
}
