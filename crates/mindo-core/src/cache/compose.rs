use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

use fast_image_resize::{PixelType, ResizeOptions, Resizer, images::Image};
use image::{DynamicImage, ImageReader, RgbImage, imageops};

use super::{CacheError, Target, render};

/// One image and the rectangle it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub file: PathBuf,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Joins one image per monitor into a single JPEG, for desktops that only
/// accept one. What no part covers stays black.
pub fn compose(parts: &[Part], width: u32, height: u32) -> Result<Vec<u8>, CacheError> {
    let mut canvas = RgbImage::new(width, height);
    for part in parts {
        let pixels = read(&part.file, part.width, part.height)?;
        imageops::replace(&mut canvas, &pixels, part.x.into(), part.y.into());
    }
    let path = parts.first().map(|part| part.file.clone()).unwrap_or_default();
    let target = Target::Wallpaper { width, height };
    render::encode(&DynamicImage::ImageRgb8(canvas), target, None)
        .map_err(|message| CacheError::Damaged { path, message })
}

/// The image covering a rectangle, cropped around its centre.
fn read(path: &Path, width: u32, height: u32) -> Result<RgbImage, CacheError> {
    let source = |source| CacheError::Source { path: path.into(), source };
    let damaged = |message: String| CacheError::Damaged { path: path.into(), message };
    let file = File::open(path).map_err(source)?;
    let pixels = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(source)?
        .decode()
        .map_err(|e| damaged(e.to_string()))?
        .into_rgb8();
    if pixels.dimensions() == (width, height) {
        return Ok(pixels);
    }
    let from =
        Image::from_vec_u8(pixels.width(), pixels.height(), pixels.into_raw(), PixelType::U8x3)
            .map_err(|e| damaged(e.to_string()))?;
    let mut to = Image::new(width, height, PixelType::U8x3);
    let options = ResizeOptions::new().fit_into_destination(Some((0.5, 0.5)));
    Resizer::new().resize(&from, &mut to, &options).map_err(|e| damaged(e.to_string()))?;
    RgbImage::from_raw(width, height, to.into_vec()).ok_or_else(|| damaged("wrong size".into()))
}
