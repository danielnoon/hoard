//! For each source: decode as the conversion does (oriented, its ICC profile converted
//! to 8-bit sRGB), encode with image's AvifEncoder at speed 8 and each quality, decode
//! the AVIF and score it against the decoded source with SSIMULACRA2.
//! Usage: convert-avif-quality <dir> <file>...

use std::io::Write;
use std::time::Instant;

use image::{DynamicImage, ImageDecoder, ImageReader, codecs::avif::AvifEncoder};
use moxcms::{ColorProfile, Layout, TransformOptions};

const SPEED: u8 = 8;
const QUALITIES: [u8; 6] = [80, 85, 88, 90, 92, 95];

fn decode(path: &std::path::Path) -> (DynamicImage, bool) {
    let reader = ImageReader::open(path).unwrap().with_guessed_format().unwrap();
    let mut decoder = reader.into_decoder().unwrap();
    let icc = decoder.icc_profile().unwrap();
    let orientation = decoder.orientation().unwrap();
    let mut picture = DynamicImage::from_decoder(decoder).unwrap();
    picture.apply_orientation(orientation);
    let alpha = picture.color().has_alpha();
    let (layout, mut bytes) = if alpha {
        (Layout::Rgba, picture.to_rgba8().into_raw())
    } else {
        (Layout::Rgb, picture.to_rgb8().into_raw())
    };
    let had_icc = icc.is_some();
    if let Some(icc) = icc
        && let Ok(profile) = ColorProfile::new_from_slice(&icc)
        && let Ok(transform) = profile.create_transform_8bit(
            layout,
            &ColorProfile::new_srgb(),
            layout,
            TransformOptions::default(),
        )
    {
        let mut out = vec![0u8; bytes.len()];
        transform.transform(&bytes, &mut out).unwrap();
        bytes = out;
    }
    let (w, h) = (picture.width(), picture.height());
    let image = if alpha {
        DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, bytes).unwrap())
    } else {
        DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, bytes).unwrap())
    };
    (image, had_icc)
}

/// The AVIF decoded by ffmpeg (dav1d), its alpha plane merged back when it has one.
fn decode_avif(avif: &[u8], alpha: bool) -> DynamicImage {
    let path = std::env::temp_dir().join(format!("convert-avif-quality-{}.avif", std::process::id()));
    std::fs::write(&path, avif).unwrap();
    let out = ffmpeg_png(&path, alpha);
    // ravif leaves out an alpha plane that is opaque everywhere.
    let out = if alpha && !out.status.success() { ffmpeg_png(&path, false) } else { out };
    std::fs::remove_file(&path).unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png).unwrap()
}

fn ffmpeg_png(path: &std::path::Path, alpha: bool) -> std::process::Output {
    let mut command = std::process::Command::new("ffmpeg");
    command.args(["-v", "error", "-i"]).arg(path);
    if alpha {
        command.args(["-filter_complex", "[0:v:0][0:v:1]alphamerge,format=rgba"]);
    } else {
        command.args(["-map", "0:v:0", "-pix_fmt", "rgb24"]);
    }
    command
        .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"])
        .output()
        .unwrap()
}

/// sRGB, alpha composited over mid grey, as SSIMULACRA2 input.
fn to_ssim_rgb(img: &DynamicImage) -> ssimulacra2::Rgb {
    let rgba = img.to_rgba8();
    let data: Vec<[f32; 3]> = rgba
        .pixels()
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            let c = |v: u8| (v as f32 / 255.0) * a + 0.5 * (1.0 - a);
            [c(p[0]), c(p[1]), c(p[2])]
        })
        .collect();
    ssimulacra2::Rgb::new(
        data,
        rgba.width() as usize,
        rgba.height() as usize,
        ssimulacra2::TransferCharacteristic::SRGB,
        ssimulacra2::ColorPrimaries::BT709,
    )
    .unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::Path::new(&args[1]);
    let threads = std::thread::available_parallelism().unwrap();
    println!("# threads available: {threads}; encoder threads: default");
    println!("image,width,height,alpha,icc,source_bytes,quality,avif_bytes,encode_s,ssimulacra2");
    for name in &args[2..] {
        let (source, icc) = decode(&dir.join(name));
        let source_bytes = std::fs::metadata(dir.join(name)).unwrap().len();
        // QUALITIES="96,98" overrides the list.
        let qualities: Vec<u8> = match std::env::var("QUALITIES") {
            Ok(list) => list.split(',').map(|q| q.parse().unwrap()).collect(),
            Err(_) => QUALITIES.to_vec(),
        };
        for quality in qualities {
            let start = Instant::now();
            let mut avif = Vec::new();
            source
                .write_with_encoder(AvifEncoder::new_with_speed_quality(&mut avif, SPEED, quality))
                .unwrap();
            let encode = start.elapsed().as_secs_f64();
            let decoded = decode_avif(&avif, source.color().has_alpha());
            assert_eq!(decoded.dimensions_tuple(), source.dimensions_tuple());
            let score =
                ssimulacra2::compute_frame_ssimulacra2(to_ssim_rgb(&source), to_ssim_rgb(&decoded))
                    .unwrap();
            println!(
                "{name},{},{},{},{icc},{source_bytes},{quality},{},{encode:.2},{score:.2}",
                source.width(),
                source.height(),
                source.color().has_alpha(),
                avif.len()
            );
            std::io::stdout().flush().unwrap();
        }
    }
}

trait Dims {
    fn dimensions_tuple(&self) -> (u32, u32);
}
impl Dims for DynamicImage {
    fn dimensions_tuple(&self) -> (u32, u32) {
        (self.width(), self.height())
    }
}
