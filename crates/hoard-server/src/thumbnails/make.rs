//! The picture pipeline: crop to at most 2:1 from the middle, resize with Lanczos3,
//! encode as AVIF (docs/design/server.md#derivatives). Pure functions on a picture
//! already decoded and oriented.

use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::DynamicImage;
use image::codecs::avif::AvifEncoder;

use super::Size;

/// AVIF's encoder speed (1 slowest, 10 fastest) and quality (1 to 100).
const SPEED: u8 = 8;
const QUALITY: u8 = 70;

/// A picture ready to be made into thumbnails: 8-bit RGB, or RGBA when it has alpha.
pub struct Prepared {
    image: DynamicImage,
    /// The middle part kept: left, top, width, height.
    crop: (u32, u32, u32, u32),
    /// The long edge of the whole picture, which no thumbnail exceeds.
    long_edge: u32,
}

impl Prepared {
    /// Refuses a picture with no pixels.
    pub fn new(picture: DynamicImage) -> Result<Prepared, String> {
        let (width, height) = (picture.width(), picture.height());
        if width == 0 || height == 0 {
            return Err("the picture has no pixels".to_owned());
        }
        let crop = crop_box(width, height);
        let image = if picture.color().has_alpha() {
            DynamicImage::ImageRgba8(picture.into_rgba8())
        } else {
            DynamicImage::ImageRgb8(picture.into_rgb8())
        };
        Ok(Prepared {
            image,
            crop,
            long_edge: width.max(height),
        })
    }

    /// The size the thumbnail at `size` has, never above the original's long edge.
    pub fn dimensions(&self, size: Size) -> (u32, u32) {
        let (_, _, width, height) = self.crop;
        let target = u64::from(size.pixels().min(self.long_edge));
        let long = u64::from(width.max(height));
        let short = u64::from(width.min(height));
        let scaled_short = u32::try_from(((short * target + long / 2) / long).max(1))
            .expect("fits: at most the target");
        let target = u32::try_from(target).expect("at most 512");
        if width >= height {
            (target, scaled_short)
        } else {
            (scaled_short, target)
        }
    }

    /// The AVIF file of the thumbnail at `size`.
    pub fn encode(&self, size: Size) -> Result<Vec<u8>, String> {
        let (width, height) = self.dimensions(size);
        let (left, top, crop_width, crop_height) = self.crop;
        let mut resized = match &self.image {
            DynamicImage::ImageRgba8(_) => DynamicImage::new_rgba8(width, height),
            _ => DynamicImage::new_rgb8(width, height),
        };
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
            .crop(
                f64::from(left),
                f64::from(top),
                f64::from(crop_width),
                f64::from(crop_height),
            );
        Resizer::new()
            .resize(&self.image, &mut resized, &options)
            .map_err(|error| format!("could not resize the picture: {error}"))?;
        let mut out = Vec::new();
        resized
            // One thread per encode, not the global rayon pool: the jobs run two at once.
            .write_with_encoder(
                AvifEncoder::new_with_speed_quality(&mut out, SPEED, QUALITY)
                    .with_num_threads(Some(1)),
            )
            .map_err(|error| format!("could not encode the thumbnail: {error}"))?;
        Ok(out)
    }
}

/// The middle of a `width` by `height` picture that is at most 2:1: the whole picture
/// unless its long edge is more than twice the short.
fn crop_box(width: u32, height: u32) -> (u32, u32, u32, u32) {
    if width > height.saturating_mul(2) {
        let kept = height * 2;
        ((width - kept) / 2, 0, kept, height)
    } else if height > width.saturating_mul(2) {
        let kept = width * 2;
        (0, (height - kept) / 2, width, kept)
    } else {
        (0, 0, width, height)
    }
}

#[cfg(test)]
mod tests {
    use image::RgbImage;

    use super::*;

    fn prepared(width: u32, height: u32) -> Prepared {
        Prepared::new(DynamicImage::ImageRgb8(RgbImage::new(width, height))).unwrap()
    }

    #[test]
    fn a_picture_is_scaled_to_fit_the_size_keeping_its_shape() {
        let p = prepared(640, 480);
        assert_eq!(p.dimensions(Size::Small), (256, 192));
        assert_eq!(p.dimensions(Size::Large), (512, 384));
        let p = prepared(480, 640);
        assert_eq!(p.dimensions(Size::Small), (192, 256));
    }

    #[test]
    fn a_picture_is_never_scaled_up() {
        let p = prepared(100, 50);
        assert_eq!(p.dimensions(Size::Small), (100, 50));
        assert_eq!(p.dimensions(Size::Large), (100, 50));
    }

    #[test]
    fn a_picture_longer_than_two_to_one_is_cut_to_it_from_the_middle() {
        assert_eq!(crop_box(1000, 200), (300, 0, 400, 200));
        assert_eq!(crop_box(200, 1000), (0, 300, 200, 400));
        assert_eq!(crop_box(400, 200), (0, 0, 400, 200));
        let p = prepared(1000, 200);
        assert_eq!(p.dimensions(Size::Small), (256, 128));
        assert_eq!(p.dimensions(Size::Large), (512, 256));
        let p = prepared(200, 1000);
        assert_eq!(p.dimensions(Size::Small), (128, 256));
        assert_eq!(p.dimensions(Size::Large), (256, 512));
    }

    #[test]
    fn a_picture_with_no_pixels_is_refused_not_a_panic() {
        for (width, height) in [(0, 0), (0, 5), (5, 0)] {
            let picture = DynamicImage::ImageRgb8(RgbImage::new(width, height));
            assert!(Prepared::new(picture).is_err());
        }
    }

    #[test]
    fn a_very_thin_picture_keeps_at_least_one_pixel() {
        assert_eq!(prepared(2000, 1).dimensions(Size::Small), (256, 128));
        assert_eq!(prepared(1, 1).dimensions(Size::Small), (1, 1));
    }
}
