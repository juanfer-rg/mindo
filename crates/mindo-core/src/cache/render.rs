use std::{fs::File, io::BufReader, path::Path};

use fast_image_resize::{PixelType, ResizeOptions, Resizer, images::Image};
use image::{DynamicImage, ImageDecoder, ImageError, ImageReader, RgbImage, metadata::Orientation};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

use super::{CacheError, Target};

const WALLPAPER_QUALITY: u8 = 92;
const THUMBNAIL_QUALITY: u8 = 85;
/// What GNOME Shell paints behind a transparent wallpaper.
const BACKGROUND: [u8; 3] = [40, 40, 40];

/// Decodes an image once and returns a JPEG for each target.
pub(super) fn render(path: &Path, targets: &[Target]) -> Result<Vec<Vec<u8>>, CacheError> {
    let damaged = |message: String| CacheError::Damaged { path: path.into(), message };
    let source = |source| CacheError::Source { path: path.into(), source };

    let file = File::open(path).map_err(source)?;
    // By content: the extension is often wrong.
    let reader = ImageReader::new(BufReader::new(file)).with_guessed_format().map_err(source)?;
    let decode = |error: ImageError| match error {
        // Truncated files also end here, as an unexpected end of file.
        ImageError::IoError(e) if e.raw_os_error().is_some() => source(e),
        error => damaged(error.to_string()),
    };
    let mut decoder = reader.into_decoder().map_err(decode)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let profile = decoder.icc_profile().unwrap_or_default();
    let keep_profile = profile.is_some() && decoder.color_type().has_color();
    let pixels = flatten(DynamicImage::from_decoder(decoder).map_err(decode)?);

    let (width, height) = pixels.dimensions();
    if width == 0 || height == 0 {
        return Err(damaged("the image is empty".into()));
    }
    let original = Image::from_vec_u8(width, height, pixels.into_raw(), PixelType::U8x3)
        .map_err(|e| damaged(e.to_string()))?;
    let profile = profile.filter(|_| keep_profile);

    let mut results = Vec::with_capacity(targets.len());
    for &target in targets {
        let fitted = fit(&original, orientation, target).map_err(damaged)?;
        results.push(encode(&fitted, target, profile.as_deref()).map_err(damaged)?);
    }
    Ok(results)
}

/// Removes transparency and converts to 8 bits per channel.
fn flatten(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let rgba = image.into_rgba8();
    let mut rgb = RgbImage::new(rgba.width(), rgba.height());
    for (from, to) in rgba.pixels().zip(rgb.pixels_mut()) {
        let alpha = u32::from(from[3]);
        for channel in 0..3 {
            let over = u32::from(from[channel]) * alpha;
            let under = u32::from(BACKGROUND[channel]) * (255 - alpha);
            to[channel] = ((over + under + 127) / 255) as u8;
        }
    }
    rgb
}

fn fit(original: &Image, orientation: Orientation, target: Target) -> Result<DynamicImage, String> {
    // Rotating the small result is much cheaper than rotating the original.
    // Crops are centred, so it makes no difference to the content.
    let swapped = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let target = match target {
        Target::Wallpaper { width, height } if swapped => {
            Target::Wallpaper { width: height, height: width }
        }
        target => target,
    };
    let (width, height) = output_size((original.width(), original.height()), target);

    let mut resized = Image::new(width, height, PixelType::U8x3);
    let options = ResizeOptions::new().fit_into_destination(Some((0.5, 0.5)));
    Resizer::new().resize(original, &mut resized, &options).map_err(|e| e.to_string())?;
    let buffer = RgbImage::from_raw(width, height, resized.into_vec()).ok_or("wrong size")?;
    let mut image = DynamicImage::ImageRgb8(buffer);
    image.apply_orientation(orientation);
    Ok(image)
}

/// The size of the result. Its shape decides what is cropped.
fn output_size((width, height): (u32, u32), target: Target) -> (u32, u32) {
    let (w, h) = (f64::from(width), f64::from(height));
    let round = |value: f64| (value.round() as u32).max(1);
    match target {
        Target::Wallpaper { width: tw, height: th } => {
            let scale = (f64::from(tw) / w).max(f64::from(th) / h);
            if scale < 1.0 {
                (tw.max(1), th.max(1))
            } else {
                (round(f64::from(tw) / scale), round(f64::from(th) / scale))
            }
        }
        Target::Thumbnail { size } => {
            let scale = (f64::from(size) / w.max(h)).min(1.0);
            (round(w * scale), round(h * scale))
        }
    }
}

pub(super) fn encode(
    image: &DynamicImage,
    target: Target,
    profile: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let quality = match target {
        Target::Wallpaper { .. } => WALLPAPER_QUALITY,
        Target::Thumbnail { .. } => THUMBNAIL_QUALITY,
    };
    let too_large = || "the result is too large for a JPEG".to_owned();
    let width = u16::try_from(image.width()).map_err(|_| too_large())?;
    let height = u16::try_from(image.height()).map_err(|_| too_large())?;

    let mut output = Vec::new();
    let mut encoder = Encoder::new(&mut output, quality);
    encoder.set_sampling_factor(SamplingFactor::F_2_2);
    if let Some(profile) = profile {
        // A profile that cannot be stored is not worth losing the image.
        let _ = encoder.add_icc_profile(profile);
    }
    encoder.encode(image.as_bytes(), width, height, ColorType::Rgb).map_err(|e| e.to_string())?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpapers_cover_the_monitor_without_enlarging() {
        let full_hd = Target::Wallpaper { width: 1920, height: 1080 };
        for (original, expected) in [
            ((3840, 2160), (1920, 1080)),
            ((6000, 4000), (1920, 1080)),
            ((1080, 1920), (1080, 608)),
            ((1280, 720), (1280, 720)),
            ((4000, 500), (889, 500)),
            ((1, 1), (1, 1)),
        ] {
            assert_eq!(output_size(original, full_hd), expected, "{original:?}");
        }
    }

    #[test]
    fn thumbnails_keep_the_shape() {
        let thumbnail = Target::Thumbnail { size: 512 };
        assert_eq!(output_size((3840, 2160), thumbnail), (512, 288));
        assert_eq!(output_size((2160, 3840), thumbnail), (288, 512));
        assert_eq!(output_size((100, 50), thumbnail), (100, 50));
        assert_eq!(output_size((20000, 10), thumbnail), (512, 1));
    }
}
