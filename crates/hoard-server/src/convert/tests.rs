use std::path::PathBuf;

use image::{ImageBuffer, ImageFormat, Rgb, RgbImage};

use super::*;
use crate::blobs::BlobStore;
use crate::db::{self, Database};
use crate::events::Events;
use crate::items::{NewItem, NewVersion};
use crate::scratch::Scratch;
use crate::thumbnails::Thumbnails;

/// A picture of 64 by 48, its left half red and its right half blue.
fn halves() -> RgbImage {
    RgbImage::from_fn(64, 48, |x, _| {
        if x < 32 {
            Rgb([220, 20, 20])
        } else {
            Rgb([20, 20, 220])
        }
    })
}

/// Encodes `image` in `format` into a file of `scratch`.
fn file(scratch: &Scratch, name: &str, image: &DynamicImage, format: ImageFormat) -> PathBuf {
    let path = scratch.path().join(name);
    image.save_with_format(&path, format).unwrap();
    path
}

#[test]
fn a_display_p3_colour_is_converted_to_srgb() {
    let p3 = ColorProfile::new_display_p3().encode().unwrap();
    // sRGB's pure red is about (234, 51, 35) in Display P3.
    let mut pixels = vec![234, 51, 35];
    to_srgb(Some(&p3), false, &mut pixels);
    let close = |got: u8, want: u8| got.abs_diff(want) <= 4;
    assert!(
        close(pixels[0], 255) && close(pixels[1], 0) && close(pixels[2], 0),
        "{pixels:?}"
    );
    // With alpha, which is kept.
    let mut pixels = vec![234, 51, 35, 77];
    to_srgb(Some(&p3), true, &mut pixels);
    assert!(close(pixels[0], 255) && close(pixels[1], 0), "{pixels:?}");
    assert_eq!(pixels[3], 77);
    // No profile, or one that is not a profile, leaves the pixels as they are.
    let mut pixels = vec![234, 51, 35];
    to_srgb(None, false, &mut pixels);
    to_srgb(Some(b"not a profile"), false, &mut pixels);
    assert_eq!(pixels, [234, 51, 35]);
}

/// The ICC profile of the PNG `bytes`.
fn icc_of(bytes: &[u8]) -> Option<Vec<u8>> {
    PngDecoder::new(Cursor::new(bytes))
        .unwrap()
        .icc_profile()
        .unwrap()
}

#[test]
fn a_png_conversion_carries_the_pictures_icc_profile() {
    let scratch = Scratch::new();
    let p3 = ColorProfile::new_display_p3().encode().unwrap();
    let path = scratch.path().join("p3.png");
    let mut source = Vec::new();
    let mut encoder = PngEncoder::new(&mut source);
    encoder.set_icc_profile(p3.clone()).unwrap();
    DynamicImage::ImageRgb8(halves())
        .write_with_encoder(encoder)
        .unwrap();
    std::fs::write(&path, source).unwrap();

    let picture = read_picture(&path).unwrap().unwrap();
    assert_eq!(picture.icc.as_deref(), Some(&p3[..]));
    let converted = png(&picture).unwrap();
    assert_eq!(icc_of(&converted), Some(p3));
}

#[test]
fn a_png_conversion_keeps_16_bits_a_channel() {
    let deep = Picture {
        image: DynamicImage::ImageRgb16(ImageBuffer::from_pixel(4, 3, Rgb([1, 30_000, 65_535]))),
        icc: None,
    };
    let converted = png(&deep).unwrap();
    let back = image::load_from_memory_with_format(&converted, ImageFormat::Png).unwrap();
    assert_eq!(back.color(), image::ColorType::Rgb16);
    assert_eq!(back.to_rgb16().get_pixel(0, 0), &Rgb([1, 30_000, 65_535]));
    assert_eq!(icc_of(&converted), None);
}

/// A JPEG of [`halves`] whose EXIF says orientation 6, turned a quarter clockwise to be
/// shown.
fn turned_jpeg(scratch: &Scratch) -> PathBuf {
    let jpeg = std::fs::read(file(
        scratch,
        "plain.jpg",
        &DynamicImage::ImageRgb8(halves()),
        ImageFormat::Jpeg,
    ))
    .unwrap();
    let field = exif::Field {
        tag: exif::Tag::Orientation,
        ifd_num: exif::In::PRIMARY,
        value: exif::Value::Short(vec![6]),
    };
    let mut writer = exif::experimental::Writer::new();
    writer.push_field(&field);
    let mut tiff = Cursor::new(Vec::new());
    writer.write(&mut tiff, false).unwrap();
    let tiff = tiff.into_inner();
    let length = u16::try_from(2 + 6 + tiff.len()).unwrap().to_be_bytes();
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1, length[0], length[1]]);
    out.extend(b"Exif\0\0");
    out.extend(&tiff);
    out.extend(&jpeg[2..]);
    let path = scratch.path().join("turned.jpg");
    std::fs::write(&path, out).unwrap();
    path
}

#[test]
fn the_orientation_is_applied_to_the_pixels_and_not_carried() {
    let scratch = Scratch::new();
    let picture = read_picture(&turned_jpeg(&scratch)).unwrap().unwrap();
    assert_eq!((picture.image.width(), picture.image.height()), (48, 64));
    // Turned clockwise, the red left half is at the top.
    let rgb = picture.image.to_rgb8();
    assert!(rgb.get_pixel(24, 8)[0] > 150, "{:?}", rgb.get_pixel(24, 8));
    assert!(
        rgb.get_pixel(24, 56)[2] > 150,
        "{:?}",
        rgb.get_pixel(24, 56)
    );
    for converted in [png(&picture).unwrap(), avif(&picture).unwrap()] {
        assert!(
            !converted.windows(4).any(|w| w == b"eXIf" || w == b"Exif"),
            "the conversion carries no EXIF"
        );
    }
    let converted = png(&picture).unwrap();
    let mut decoder = PngDecoder::new(Cursor::new(&converted[..])).unwrap();
    assert_eq!(
        decoder.orientation().unwrap(),
        image::metadata::Orientation::NoTransforms
    );
}

/// A BMP whose header claims `width` by `height` pixels and holds none.
fn bmp_claiming(width: u32, height: u32) -> Vec<u8> {
    let mut bmp = b"BM".to_vec();
    bmp.extend(54u32.to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(54u32.to_le_bytes());
    bmp.extend(40u32.to_le_bytes());
    bmp.extend(width.to_le_bytes());
    bmp.extend(height.to_le_bytes());
    bmp.extend(1u16.to_le_bytes());
    bmp.extend(24u16.to_le_bytes());
    bmp.extend([0; 24]);
    bmp
}

#[test]
fn a_picture_over_a_gibibyte_decoded_fails_for_good() {
    let scratch = Scratch::new();
    let path = scratch.path().join("huge.bmp");
    // 30000 by 30000 by 3 bytes is 2.7 GB.
    std::fs::write(&path, bmp_claiming(30000, 30000)).unwrap();
    let failure = read_picture(&path).unwrap_err();
    assert!(failure.is_permanent());
}

#[tokio::test]
async fn a_picture_ffmpeg_cannot_decode_fails_for_good() {
    let scratch = Scratch::new();
    let path = scratch.path().join("noise.heic");
    std::fs::write(
        &path,
        (0..4000u32)
            .map(|n| (n * 7919 % 251) as u8)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let failure = frame(FFMPEG, &path, "rgb24", false).await.unwrap_err();
    assert!(failure.is_permanent(), "{failure}");
    assert!(
        failure.to_string().contains("ffmpeg could not convert"),
        "{failure}"
    );
}

/// An APNG of three frames made by `ffmpeg`.
fn apng(scratch: &Scratch) -> PathBuf {
    let path = scratch.path().join("a.png");
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .args(["testsrc=size=32x24:rate=5", "-frames:v", "3", "-plays", "0"])
        .args(["-f", "apng"])
        .arg(&path)
        .status()
        .expect("ffmpeg is installed: these tests need it");
    assert!(status.success());
    path
}

#[tokio::test]
async fn a_missing_encoder_or_program_fails_for_good() {
    let scratch = Scratch::new();
    let path = apng(&scratch);
    let failure = animate(&path, true, false, FFMPEG, "hoard-no-such-encoder")
        .await
        .unwrap_err();
    assert!(failure.is_permanent(), "{failure}");
    let failure = animate(&path, true, false, "hoard-no-such-program", "libwebp_anim")
        .await
        .unwrap_err();
    assert!(failure.is_permanent(), "{failure}");
    assert!(failure.to_string().contains("not installed"), "{failure}");
}

#[test]
fn a_conversion_takes_the_originals_name_with_its_own_extension() {
    assert_eq!(renamed("photo.tiff", "png"), "photo.png");
    assert_eq!(renamed("scan.2024.bmp", "png"), "scan.2024.png");
    assert_eq!(renamed("no extension", "avif"), "no extension.avif");
}

/// A library with a processing item whose one page is a TIFF found convertible, as the
/// probe leaves it.
struct Library {
    _scratch: Scratch,
    database: Database,
    blobs: BlobStore,
    thumbnails: Thumbnails,
    item: ItemId,
    page: i64,
}

async fn library_with_a_tiff() -> Library {
    let scratch = Scratch::new();
    let database = Database::open(&scratch.path().join(db::FILE)).unwrap();
    let blobs = BlobStore::open(scratch.path()).unwrap();
    let thumbnails = Thumbnails::open(scratch.path()).unwrap();
    let tiff = std::fs::read(file(
        &scratch,
        "a.tiff",
        &DynamicImage::ImageRgb8(halves()),
        ImageFormat::Tiff,
    ))
    .unwrap();
    let mut writer = blobs.writer().await.unwrap();
    writer.write_all(&tiff).await.unwrap();
    let stored = writer.finish().await.unwrap();
    let (item, page) = database
        .write(move |tx| {
            let item = items::create(
                tx,
                &NewItem {
                    pages: vec![NewVersion {
                        blob: stored,
                        file_name: Some("a.tiff".into()),
                        media_type: Some("image/tiff".into()),
                        kind: Kind::Image,
                    }],
                    attachments: vec![],
                },
                1,
            )
            .unwrap();
            tx.execute("UPDATE versions SET convertible = 1", [])?;
            let page = tx.query_row("SELECT id FROM pages", [], |row| row.get(0))?;
            Ok::<_, db::Error>((item, page))
        })
        .await
        .unwrap();
    Library {
        _scratch: scratch,
        database,
        blobs,
        thumbnails,
        item,
        page,
    }
}

#[tokio::test]
async fn a_convert_run_again_after_its_write_leaves_one_conversion() {
    let library = library_with_a_tiff().await;
    for _ in 0..2 {
        let (context, _events, _stop) = Context::for_test(
            library.database.clone(),
            library.blobs.clone(),
            library.thumbnails.clone(),
            Events::new(),
        );
        Convert {
            item: library.item,
            page: library.page,
            device: None,
        }
        .run(context)
        .await
        .unwrap();
    }
    let item = library.item;
    let found = library
        .database
        .read(move |connection| items::find(connection, item, probe::SEES_ALL))
        .await
        .unwrap()
        .unwrap();
    let versions = &found.pages[0].versions;
    assert_eq!(versions.len(), 2, "{versions:?}");
    // The conversion first, as the default; the original last, never the default.
    assert!(versions[0].is_default && !versions[0].original);
    assert_eq!(versions[0].media_type.as_deref(), Some("image/png"));
    assert_eq!(versions[0].file_name.as_deref(), Some("a.png"));
    assert_eq!(
        (versions[0].width, versions[0].height),
        (Some(64), Some(48))
    );
    assert!(!versions[1].is_default && versions[1].original);
    assert_eq!(versions[1].media_type.as_deref(), Some("image/tiff"));
    assert!(library.blobs.local_path(&versions[0].blob).is_some());
    let originals_by_default: i64 = library
        .database
        .read(|connection| {
            connection.query_row(
                "SELECT count(*) FROM versions WHERE is_original = 1 AND is_default = 1",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(originals_by_default, 0);
}

#[tokio::test]
async fn a_convert_of_an_item_no_longer_processing_writes_nothing() {
    let library = library_with_a_tiff().await;
    library
        .database
        .write(|tx| tx.execute("UPDATE items SET processing = 0", []))
        .await
        .unwrap();
    let (context, _events, _stop) = Context::for_test(
        library.database.clone(),
        library.blobs.clone(),
        library.thumbnails.clone(),
        Events::new(),
    );
    Convert {
        item: library.item,
        page: library.page,
        device: None,
    }
    .run(context)
    .await
    .unwrap();
    let versions: i64 = library
        .database
        .read(|connection| {
            connection.query_row("SELECT count(*) FROM versions", [], |row| row.get(0))
        })
        .await
        .unwrap();
    assert_eq!(versions, 1);
}
