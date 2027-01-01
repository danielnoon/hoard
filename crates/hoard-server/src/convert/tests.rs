use std::path::PathBuf;

use image::{ImageBuffer, ImageFormat, Rgb, RgbImage};

use super::*;
use crate::blobs::BlobStore;
use crate::db::{self, Database};
use crate::events::{Events, Refusal};
use crate::items::{NewItem, NewVersion};
use crate::scratch::Scratch;
use crate::thumbnails::Thumbnails;

#[test]
fn linear_samples_are_encoded_as_srgb_and_alpha_is_left() {
    // The ends, a sample below the curve's straight part's end, and a half: the standard's
    // own formula, at 16 bits.
    let known = [(0, 0), (65535, 65535), (100, 1292), (32768, 48192)];
    for (linear, encoded) in known {
        let pixel = image::Rgba([linear, linear, linear, linear]);
        let picture = DynamicImage::from(ImageBuffer::from_pixel(1, 1, pixel));
        let found = srgb_encoded(picture).into_rgba16().get_pixel(0, 0).0;
        assert_eq!(found, [encoded, encoded, encoded, linear], "{linear}");
        let grey = DynamicImage::from(ImageBuffer::from_pixel(1, 1, image::Luma([linear])));
        assert_eq!(
            srgb_encoded(grey).into_luma16().get_pixel(0, 0).0,
            [encoded]
        );
    }
}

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

fn apng_report() -> Report {
    report(serde_json::json!({"streams": [video("apng", "rgba", "3", 32)]}))
}

#[tokio::test]
async fn a_missing_encoder_or_program_fails_for_good() {
    let scratch = Scratch::new();
    let path = apng(&scratch);
    let failure = animate(&path, &apng_report(), true, FFMPEG, "hoard-no-such-encoder")
        .await
        .unwrap_err();
    assert!(failure.is_permanent(), "{failure}");
    let failure = animate(
        &path,
        &apng_report(),
        true,
        "hoard-no-such-program",
        "libwebp_anim",
    )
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
            added: None,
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
        added: None,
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

fn report(value: serde_json::Value) -> Report {
    serde_json::from_value(value).unwrap()
}

fn video(codec: &str, pix_fmt: &str, frames: &str, width: u32) -> serde_json::Value {
    serde_json::json!({"codec_type": "video", "codec_name": codec, "pix_fmt": pix_fmt,
                       "nb_frames": frames, "width": width, "height": 48,
                       "disposition": {"attached_pic": 0}})
}

#[test]
fn an_animation_is_its_stream_of_most_frames_with_the_gray_stream_after_it_as_alpha() {
    // An animated AVIF with alpha as ffmpeg writes it: a still item and its alpha, then
    // the sequence and its alpha.
    let with_alpha = report(serde_json::json!({"streams": [
        video("av1", "yuv420p", "1", 64),
        video("av1", "gray", "1", 64),
        video("av1", "yuv420p", "4", 64),
        video("av1", "gray", "4", 64),
    ]}));
    assert_eq!(animation_streams(&with_alpha), (2, Some(3)));
    let without = report(serde_json::json!({"streams": [
        video("av1", "gbrp", "1", 64),
        video("av1", "gbrp", "4", 64),
    ]}));
    assert_eq!(animation_streams(&without), (1, None));
    // A gray stream of another size is no alpha plane; a cover picture counts too in
    // ffmpeg's numbering, and the first of equals is taken.
    let other = report(serde_json::json!({"streams": [
        {"codec_type": "audio", "codec_name": "aac"},
        video("apng", "rgba", "", 64),
        video("av1", "gray", "", 32),
    ]}));
    assert_eq!(animation_streams(&other), (0, None));
}

#[test]
fn the_pixels_asked_of_ffmpeg_keep_grey_alpha_and_depth() {
    for (format, alpha_stream, pixels) in [
        ("yuv420p", false, "rgb24"),
        ("yuv420p", true, "rgba"),
        ("yuva444p", false, "rgba"),
        ("yuv420p10le", false, "rgb48be"),
        ("yuv420p10le", true, "rgba64be"),
        ("gbrapf32le", false, "rgba64be"),
        ("gray", false, "gray"),
        ("gray", true, "ya8"),
        ("gray10le", false, "gray16be"),
        ("gray16be", true, "ya16be"),
        ("ya8", false, "ya8"),
        ("ya16le", false, "ya16be"),
        ("rgb565le", false, "rgb24"),
        ("bgr555be", false, "rgb24"),
        ("rgb444le", false, "rgb24"),
        ("rgb48le", false, "rgb48be"),
    ] {
        assert_eq!(
            output_pixels(format, alpha_stream),
            pixels,
            "{format} {alpha_stream}"
        );
    }
}

#[test]
fn a_profile_not_of_the_pictures_colour_space_is_dropped() {
    let p3 = ColorProfile::new_display_p3().encode().unwrap();
    assert_eq!(fitting_icc(Some(p3.clone()), false), Some(p3.clone()));
    // An RGB profile on a grey picture, a CMYK one, and bytes that are no profile.
    assert_eq!(fitting_icc(Some(p3.clone()), true), None);
    let mut cmyk = p3.clone();
    cmyk[16..20].copy_from_slice(b"CMYK");
    assert_eq!(fitting_icc(Some(cmyk.clone()), false), None);
    assert_eq!(fitting_icc(Some(b"not a profile".to_vec()), false), None);
    assert_eq!(fitting_icc(None, false), None);

    // Carried into no PNG, and used for no conversion to sRGB.
    let picture = Picture {
        image: DynamicImage::ImageRgb8(halves()),
        icc: Some(cmyk),
    };
    let decoded =
        decoded(image::codecs::png::PngDecoder::new(Cursor::new(png_with_icc(&picture))).unwrap())
            .unwrap()
            .unwrap();
    assert_eq!(decoded.icc, None);
}

/// A PNG of `picture` carrying its profile as it is, as a source file might.
fn png_with_icc(picture: &Picture) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = PngEncoder::new(&mut out);
    encoder
        .set_icc_profile(picture.icc.clone().unwrap())
        .unwrap();
    picture.image.write_with_encoder(encoder).unwrap();
    out
}

#[tokio::test]
async fn output_past_the_bound_fails_for_good() {
    let scratch = Scratch::new();
    let path = file(
        &scratch,
        "a.png",
        &DynamicImage::ImageRgb8(halves()),
        ImageFormat::Png,
    );
    let mut command = Command::new(FFMPEG);
    command
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-f", "image2pipe", "-c:v", "png", "-"]);
    let failure = run_limited(command, 16).await.unwrap_err();
    assert!(failure.is_permanent(), "{failure}");
    assert!(failure.to_string().contains("too large"), "{failure}");
}

/// Whether `failure` is the one a job gives up with when the server is stopping.
fn is_stopped(failure: &Failure) -> bool {
    !failure.is_permanent() && failure.to_string().contains("stopping")
}

/// A [`Run`] of the real `ffmpeg`, staging at `staged`, that reports no progress.
fn run_of<'a>(staged: &'a Path, stopping: &'a (dyn Fn() -> bool + Sync)) -> Run<'a> {
    Run {
        ffmpeg: FFMPEG,
        stopping,
        staged,
        progress: &|_| {},
    }
}

#[tokio::test]
async fn a_conversion_stops_before_its_decode_and_before_its_encode() {
    let scratch = Scratch::new();
    let path = file(
        &scratch,
        "a.tiff",
        &DynamicImage::ImageRgb8(halves()),
        ImageFormat::Tiff,
    );
    let staged = scratch.path().join("staged");
    let failure = convert_file(&path, &run_of(&staged, &|| true))
        .await
        .unwrap_err();
    assert!(is_stopped(&failure), "{failure}");
    // Asked once before the decode, then before the encode.
    let asked = std::sync::atomic::AtomicU32::new(0);
    let stopping = || asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 1;
    let failure = convert_file(&path, &run_of(&staged, &stopping))
        .await
        .unwrap_err();
    assert!(is_stopped(&failure), "{failure}");
    assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert!(
        convert_file(&path, &run_of(&staged, &|| false))
            .await
            .is_ok()
    );
}

#[test]
fn progress_is_read_from_ffmpegs_out_time_in_microseconds() {
    assert_eq!(encoded_ms("out_time_us=1500000"), Some(1500));
    assert_eq!(encoded_ms("out_time_us=999"), Some(0));
    assert_eq!(encoded_ms("out_time_us=N/A"), None);
    assert_eq!(encoded_ms("out_time_ms=1500000"), None);
    assert_eq!(encoded_ms("progress=continue"), None);
}

#[test]
fn progress_is_published_at_most_once_a_second() {
    let start = Instant::now();
    let second = Duration::from_secs(1);
    assert!(due(None, start, second));
    assert!(!due(Some(start), start, second));
    assert!(!due(
        Some(start),
        start + Duration::from_millis(999),
        second
    ));
    assert!(due(Some(start), start + second, second));
    assert!(!due(Some(start), start + second, JOB_PROGRESS_EVERY));
    assert!(due(
        Some(start),
        start + JOB_PROGRESS_EVERY,
        JOB_PROGRESS_EVERY
    ));
}

#[test]
fn a_videos_options_map_each_kept_stream_and_say_what_becomes_of_it() {
    let plan = VideoPlan {
        picture: 1,
        hevc: false,
        encode: Some(formats::Av1 {
            ten_bit: true,
            deinterlace: true,
            small: false,
            from_zero: false,
            colour: [Some("bt2020".into()), Some("smpte2084".into()), None, None],
        }),
        sounds: vec![
            (2, Sound::Copy),
            (
                4,
                Sound::Opus {
                    kbits: 480,
                    channels: 6,
                },
            ),
        ],
        subtitles: vec![5],
    };
    let args = video_args(&plan).join(" ");
    let preset = format!("-c:v libsvtav1 -preset {AV1_PRESET} -crf {AV1_CRF}");
    for expected in [
        "-map 0:1 -map 0:2 -map 0:4 -map 0:5 ",
        &preset,
        "-svtav1-params lp=3 -pix_fmt yuv420p10le -filter:v bwdif=mode=send_frame",
        "-color_primaries bt2020 -color_trc smpte2084 -c:a:0",
        "-c:a:0 copy -c:a:1 libopus -b:a:1 480k -filter:a:1 aformat=channel_layouts=5.1 \
         -c:s mov_text",
        "-map_metadata 0 -map_chapters 0 -movflags +faststart -f mp4",
    ] {
        assert!(args.contains(expected), "{expected:?} in {args}");
    }
    let copied = VideoPlan {
        picture: 0,
        encode: None,
        hevc: false,
        sounds: vec![],
        subtitles: vec![],
    };
    let args = video_args(&copied).join(" ");
    assert!(
        args.starts_with("-map 0:0 -c:v copy -map_metadata"),
        "{args}"
    );
}

#[test]
fn a_sounds_options_keep_its_first_stream_its_tags_and_its_covers() {
    const CLEARED: &str = "-metadata:g handler_name= -metadata:g vendor_id= \
                           -metadata:g language= -metadata:g encoder= \
                           -metadata:g major_brand= -metadata:g minor_version= \
                           -metadata:g compatible_brands=";
    let plan = SoundPlan {
        stream: 1,
        sound: Sound::Flac { dsd: false },
        into: formats::SoundContainer::Flac,
        covers: vec![(0, false), (2, true)],
    };
    assert_eq!(
        sound_args(&plan).join(" "),
        format!(
            "-map 0:1 -map 0:0 -map 0:2 -c:a flac -c:v:0 copy -c:v:1 png -disposition:v attached_pic \
         -map_metadata 0 -map_metadata:g 0:s:1 {CLEARED} -f flac"
        )
    );
    let plan = SoundPlan {
        stream: 0,
        sound: Sound::Opus {
            kbits: 160,
            channels: 2,
        },
        into: formats::SoundContainer::OggOpus,
        covers: vec![],
    };
    assert_eq!(
        sound_args(&plan).join(" "),
        format!(
            "-map 0:0 -c:a libopus -b:a 160k -filter:a aformat=channel_layouts=stereo \
         -map_metadata 0 -map_metadata:g 0:s:0 {CLEARED} -f ogg"
        )
    );
    let plan = SoundPlan {
        stream: 0,
        sound: Sound::Copy,
        into: formats::SoundContainer::M4a,
        covers: vec![],
    };
    assert_eq!(
        sound_args(&plan).join(" "),
        format!(
            "-map 0:0 -c:a copy -map_metadata 0 -map_metadata:g 0:s:0 {CLEARED} \
         -movflags +faststart -f ipod"
        )
    );
}

/// An MPEG-4 Part 2 video in AVI of `seconds` at 640 by 360, made by `ffmpeg`.
fn avi(scratch: &Scratch, seconds: u32) -> PathBuf {
    let path = scratch.path().join(format!("{seconds}.avi"));
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc2=size=640x360:rate=25:duration={seconds}"))
        .args(["-c:v", "mpeg4", "-q:v", "5"])
        .arg(&path)
        .status()
        .expect("ffmpeg is installed: these tests need it");
    assert!(status.success());
    path
}

/// A library with a processing item whose one page is the video at `path`, of
/// `seconds`, found convertible, as the probe leaves it.
async fn library_with_a_video(scratch: Scratch, path: &Path, seconds: u32) -> Library {
    let database = Database::open(&scratch.path().join(db::FILE)).unwrap();
    let blobs = BlobStore::open(scratch.path()).unwrap();
    let thumbnails = Thumbnails::open(scratch.path()).unwrap();
    let bytes = std::fs::read(path).unwrap();
    let mut writer = blobs.writer().await.unwrap();
    writer.write_all(&bytes).await.unwrap();
    let stored = writer.finish().await.unwrap();
    let (item, page) = database
        .write(move |tx| {
            let item = items::create(
                tx,
                &NewItem {
                    pages: vec![NewVersion {
                        blob: stored,
                        file_name: Some("a.avi".into()),
                        media_type: Some("video/x-msvideo".into()),
                        kind: Kind::Video,
                    }],
                    attachments: vec![],
                },
                1,
            )
            .unwrap();
            tx.execute(
                "UPDATE versions SET convertible = 1, duration_ms = ?1",
                [i64::from(seconds) * 1000],
            )?;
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

/// Whether an `ffmpeg` is writing `path`: a process's command line names it.
#[cfg(unix)]
fn being_written(path: &Path) -> bool {
    process_naming(path).is_some()
}

/// Whether an `ffmpeg` is writing `path`: another process holds it open.
#[cfg(windows)]
fn being_written(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .is_err_and(|error| error.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// The ID of a process whose command line names `path`.
#[cfg(unix)]
fn process_naming(path: &Path) -> Option<String> {
    let wanted = path.as_os_str().as_encoded_bytes();
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .find_map(|entry| {
            let names = std::fs::read(entry.path().join("cmdline"))
                .is_ok_and(|line| line.split(|b| *b == 0).any(|arg| arg == wanted));
            names.then(|| entry.file_name().to_string_lossy().into_owned())
        })
}

/// Returns once an `ffmpeg` is writing `staged`; a poll, as nothing announces it.
async fn ffmpeg_writing(staged: &Path) {
    let waiting = async {
        while !being_written(staged) {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that ffmpeg started; the timeout bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), waiting)
        .await
        .expect("ffmpeg started")
}

/// Output options that encode slowly and report progress only every 100 s, so that
/// nothing but the end of `ffmpeg` comes on its report while a test acts.
fn quiet_encode() -> Vec<String> {
    [
        "-map",
        "0:0",
        "-c:v",
        "libsvtav1",
        "-preset",
        "4",
        "-stats_period",
        "100",
        "-f",
        "mp4",
    ]
    .map(str::to_owned)
    .to_vec()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_is_seen_without_a_progress_line_and_kills_ffmpeg() {
    let scratch = Scratch::new();
    let source = avi(&scratch, 60);
    let staged = scratch.path().join("staged");
    let stopping = std::sync::atomic::AtomicBool::new(false);
    let is_stopping = || stopping.load(std::sync::atomic::Ordering::Relaxed);
    let run = run_of(&staged, &is_stopping);
    let guard = Staged(staged.clone());
    let converting = convert_media(&source, quiet_encode(), &guard, &run);
    let stop = async {
        ffmpeg_writing(&staged).await;
        stopping.store(true, std::sync::atomic::Ordering::Relaxed);
    };
    let (failure, ()) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(converting, stop)
    })
    .await
    .expect("the stop was seen");
    let failure = failure.unwrap_err();
    assert!(is_stopped(&failure), "{failure}");
    assert!(!being_written(&staged), "ffmpeg was killed");
    drop(guard);
    assert!(!staged.exists());
}

#[cfg(unix)] // Windows does not tell an ffmpeg ended by another program from one that failed.
#[tokio::test(flavor = "multi_thread")]
async fn an_ffmpeg_killed_from_outside_is_retried() {
    let scratch = Scratch::new();
    let source = avi(&scratch, 60);
    let staged = scratch.path().join("staged");
    let run = run_of(&staged, &|| false);
    let guard = Staged(staged.clone());
    let converting = convert_media(&source, quiet_encode(), &guard, &run);
    let kill = async {
        ffmpeg_writing(&staged).await;
        let id = process_naming(&staged).expect("ffmpeg runs");
        let status = std::process::Command::new("kill")
            .args(["-KILL", &id])
            .status()
            .expect("kill is installed");
        assert!(status.success());
    };
    let (failure, ()) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(converting, kill)
    })
    .await
    .expect("the kill was seen");
    let failure = failure.unwrap_err();
    assert!(!failure.is_permanent(), "{failure}");
    assert!(!is_stopped(&failure), "{failure}");
    assert!(failure.to_string().contains("ended by"), "{failure}");
    drop(guard);
    assert!(!staged.exists());
}

async fn version_count(library: &Library) -> i64 {
    library
        .database
        .read(|connection| {
            connection.query_row("SELECT count(*) FROM versions", [], |row| row.get(0))
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convert_stopped_mid_encode_kills_ffmpeg_leaves_nothing_staged_and_runs_again() {
    let scratch = Scratch::new();
    let source = avi(&scratch, 60);
    let root = scratch.path().to_owned();
    let library = library_with_a_video(scratch, &source, 60).await;
    let hub = Events::new();
    let mut stream = hub.subscribe(None);
    let (context, mut progress, stop) = Context::for_test(
        library.database.clone(),
        library.blobs.clone(),
        library.thumbnails.clone(),
        hub.clone(),
    );
    let job = Convert {
        item: library.item,
        page: library.page,
        device: None,
        added: None,
    };
    let running = tokio::spawn(job.run(context));

    // Its first progress: ffmpeg is encoding into the staged file.
    let reported = tokio::time::timeout(Duration::from_secs(120), progress.recv())
        .await
        .expect("progress was reported")
        .unwrap();
    let jobs::Happened::Progress { done, total } = reported.happened else {
        panic!("{reported:?}");
    };
    assert!(done <= total && total == 60_000, "{done} of {total}");
    let Some(events::Next::Event(published)) = stream.next().await else {
        panic!("no event");
    };
    assert_eq!(
        published.event,
        hoard_api::ServerEvent::Converting {
            item: library.item,
            page: library.page,
            done,
            total
        }
    );
    assert!(!published.hidden);
    let staged = root.join("derivatives/tmp/convert-1");
    assert!(staged.exists());
    assert!(being_written(&staged));

    stop.send(Some(std::time::Instant::now())).unwrap();
    let failure = tokio::time::timeout(Duration::from_secs(120), running)
        .await
        .expect("the job stopped")
        .unwrap()
        .unwrap_err();
    assert!(is_stopped(&failure), "{failure}");
    assert!(!being_written(&staged), "ffmpeg was killed");
    assert!(!staged.exists());
    assert_eq!(version_count(&library).await, 1);
    // Opened again, the library has nothing staged.
    drop(Thumbnails::open(&root).unwrap());
    assert_eq!(
        std::fs::read_dir(root.join("derivatives/tmp"))
            .unwrap()
            .count(),
        0
    );

    // Run again, it converts.
    let (context, _progress, _stop) = Context::for_test(
        library.database.clone(),
        library.blobs.clone(),
        library.thumbnails.clone(),
        Events::new(),
    );
    Convert {
        item: library.item,
        page: library.page,
        device: None,
        added: None,
    }
    .run(context)
    .await
    .unwrap();
    let item = library.item;
    let found = library
        .database
        .read(move |connection| items::find(connection, item, probe::SEES_ALL))
        .await
        .unwrap()
        .unwrap();
    let versions = &found.pages[0].versions;
    assert_eq!(versions.len(), 2, "{versions:?}");
    assert_eq!(versions[0].media_type.as_deref(), Some("video/mp4"));
    assert_eq!(versions[0].file_name.as_deref(), Some("a.mp4"));
    assert_eq!(versions[0].kind, Kind::Video);
    assert_eq!(
        (versions[0].width, versions[0].height),
        (Some(640), Some(360))
    );
    let ms = versions[0].duration_ms.unwrap();
    assert!(ms.abs_diff(60_000) <= 100, "{ms}");
    assert!(versions[1].original);
    assert!(!staged.exists());
}

#[tokio::test]
async fn a_conversion_ffmpeg_fails_fails_for_good_and_its_ending_refuses_the_item() {
    let scratch = Scratch::new();
    let source = avi(&scratch, 1);
    let staged = scratch.path().join("staged");
    let failure = convert_media(
        &source,
        ["-c:v", "hoard-no-such-encoder", "-f", "mp4"]
            .map(str::to_owned)
            .to_vec(),
        &Staged(staged.clone()),
        &run_of(&staged, &|| false),
    )
    .await
    .unwrap_err();
    assert!(failure.is_permanent(), "{failure}");
    assert!(
        failure.to_string().contains("ffmpeg could not convert"),
        "{failure}"
    );
    assert!(!staged.exists());
    let missing = Run {
        ffmpeg: "hoard-no-such-program",
        ..run_of(&staged, &|| false)
    };
    let failure = convert_file(&source, &missing).await.unwrap_err();
    assert!(failure.is_permanent(), "{failure}");
    assert!(failure.to_string().contains("not installed"), "{failure}");

    let library = library_with_a_video(scratch, &source, 1).await;
    let job = Convert {
        item: library.item,
        page: library.page,
        device: Some(3),
        added: None,
    };
    let notice = library
        .database
        .write(move |tx| job.ended(tx, Outcome::Failed))
        .await
        .unwrap();
    assert_eq!(
        notice,
        [Notice::Refused(Refusal {
            item: library.item,
            reason: RefusalReason::NotConvertible,
            device: Some(3),
            hidden: false,
        })]
    );
    assert_eq!(version_count(&library).await, 0);
}

#[test]
fn an_encode_of_a_tiny_picture_scales_it_up_and_a_dsd_sound_is_given_24_bits_at_88_2_khz() {
    let plan = VideoPlan {
        picture: 0,
        encode: Some(formats::Av1 {
            ten_bit: false,
            deinterlace: true,
            small: true,
            from_zero: false,
            colour: [None, None, None, None],
        }),
        hevc: false,
        sounds: vec![],
        subtitles: vec![],
    };
    let args = video_args(&plan).join(" ");
    assert!(
        args.contains("-filter:v scale=w='max(4,iw)':h='max(4,ih)':flags=neighbor"),
        "{args}"
    );
    let plan = SoundPlan {
        stream: 0,
        sound: Sound::Flac { dsd: true },
        into: formats::SoundContainer::Flac,
        covers: vec![],
    };
    let args = sound_args(&plan).join(" ");
    assert!(
        args.contains("-c:a flac -sample_fmt:a s32 -ar:a 88200 -bits_per_raw_sample:a 24 "),
        "{args}"
    );
}

#[test]
fn an_avif_takes_half_the_cores_shared_by_colour_and_alpha_and_at_least_one() {
    for (cores, opaque, alpha) in [(1, 1, 1), (2, 1, 1), (3, 1, 1), (12, 6, 3), (16, 8, 4)] {
        assert_eq!(
            (avif_threads(cores, false), avif_threads(cores, true)),
            (opaque, alpha),
            "{cores}"
        );
    }
}

#[test]
fn image_is_built_with_the_feature_that_threads_its_avif_encoder() {
    // `par_pixels` is there with `image`'s `rayon` feature alone, which is what gives
    // ravif its threads: without it this does not compile.
    let _ = RgbImage::new(1, 1).par_pixels();
}

#[test]
fn an_animated_webps_duration_is_the_sum_of_its_frames() {
    let chunk = |kind: &[u8], body: &[u8]| {
        let mut out = kind.to_vec();
        out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
        out.extend(body);
        out.extend(vec![0; body.len() % 2]);
        out
    };
    let frame = |ms: u32| {
        let mut body = vec![0; 12];
        body.extend(&ms.to_le_bytes()[..3]);
        // Its flags and an odd-sized picture, padded.
        body.extend([0, 1]);
        chunk(b"ANMF", &body)
    };
    let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
    webp.extend(chunk(b"VP8X", &[0; 10]));
    webp.extend(frame(100));
    webp.extend(frame(70_000));
    assert_eq!(webp_duration(&webp), Some(70_100));
    assert_eq!(webp_duration(b"RIFF\0\0\0\0WEBP"), None);
}

/// A 16-bit RGB gradient, one level of red a column, in the Display P3 profile.
fn gradient() -> Picture {
    Picture {
        image: DynamicImage::ImageRgb16(ImageBuffer::from_fn(2048, 1, |x, _| {
            Rgb([u16::try_from(x * 16).unwrap() + 16_000, 8_000, 8_000])
        })),
        icc: Some(ColorProfile::new_display_p3().encode().unwrap()),
    }
}

#[test]
fn a_16_bit_wide_gamut_picture_is_converted_at_16_bits_and_cut_after() {
    let distinct = |pixels: &[u8]| {
        let mut seen: Vec<_> = pixels.chunks(3).map(<[u8]>::to_vec).collect();
        seen.sort();
        seen.dedup();
        seen.len()
    };
    let deep = srgb8(&gradient()).into_rgb8().into_raw();
    let mut cut = gradient().image.to_rgb8().into_raw();
    to_srgb(gradient().icc.as_deref(), false, &mut cut);
    assert!(
        distinct(&deep) > distinct(&cut),
        "{} levels against {}",
        distinct(&deep),
        distinct(&cut)
    );
}

/// Runs `ffmpeg` to make `name` in `scratch`.
fn made(scratch: &Scratch, name: &str, args: &[&str]) -> PathBuf {
    let path = scratch.path().join(name);
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(&path)
        .status()
        .expect("ffmpeg is installed: these tests need it");
    assert!(status.success(), "{name}");
    path
}

/// The conversion of the file at `path`, its bytes, and what its version says of it.
async fn conversion_of(scratch: &Scratch, path: &Path) -> (Vec<u8>, Encoded) {
    let staged = scratch.path().join("staged");
    let encoded = convert_file(path, &run_of(&staged, &|| false))
        .await
        .unwrap();
    let bytes = match &encoded.body {
        Body::Bytes(bytes) => bytes.clone(),
        Body::Staged(file) => std::fs::read(file.path()).unwrap(),
    };
    (bytes, encoded)
}

/// The pixels of the picture file `bytes` as 8-bit RGBA, decoded by `ffmpeg`.
async fn rgba_of(scratch: &Scratch, bytes: &[u8]) -> Vec<u8> {
    let path = scratch.path().join("decode-me");
    std::fs::write(&path, bytes).unwrap();
    // An AVIF's alpha plane is a second stream, merged in here.
    let report = probe::ffprobe(&path).await.unwrap().unwrap();
    let png = frame(FFMPEG, &path, "rgba", report.has_alpha_stream())
        .await
        .unwrap();
    image::load_from_memory_with_format(&png, ImageFormat::Png)
        .unwrap()
        .into_rgba8()
        .into_raw()
}

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/media")
        .join(name)
}

/// `iphone.heic` with its `irot` a quarter turn more, in `scratch`.
fn turned_heic(scratch: &Scratch) -> PathBuf {
    let mut turned = std::fs::read(sample("iphone.heic")).unwrap();
    let irot = turned.windows(4).position(|w| w == b"irot").unwrap();
    turned[irot + 4] = (turned[irot + 4] + 1) % 4;
    let path = scratch.path().join("turned.heic");
    std::fs::write(&path, turned).unwrap();
    path
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phones_heic_is_decoded_whole_for_an_avif_and_turned_as_its_irot_says() {
    let scratch = Scratch::new();
    for (path, size) in [
        (sample("iphone.heic"), (3024, 4032)),
        (turned_heic(&scratch), (4032, 3024)),
    ] {
        let report = probe::ffprobe(&path).await.unwrap().unwrap();
        let facts = probe::facts(&report);
        assert_eq!(
            formats::conversion(&report, &facts, None),
            Some(Conversion::Avif)
        );
        let picture = decode(&path, &report, (facts.width, facts.height), FFMPEG)
            .await
            .unwrap();
        assert_eq!((picture.image.width(), picture.image.height()), size);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "encodes 12 MP twice, a minute and a half each unoptimised on 6 threads: run by name"]
async fn a_phones_heic_becomes_an_avif_of_its_size() {
    let scratch = Scratch::new();
    for (path, size) in [
        (sample("iphone.heic"), (3024, 4032)),
        (turned_heic(&scratch), (4032, 3024)),
    ] {
        let (_, encoded) = conversion_of(&scratch, &path).await;
        assert_eq!(encoded.media_type, "image/avif");
        assert_eq!(
            (encoded.width, encoded.height),
            (Some(size.0), Some(size.1))
        );
    }
}

/// A still of `testsrc` at 64 by 48 in the pixel format `pix_fmt`, by `args`.
fn still(scratch: &Scratch, name: &str, pix_fmt: &str, args: &[&str]) -> PathBuf {
    let input = format!("testsrc=size=64x48:rate=1:duration=1,format={pix_fmt}");
    let mut all = vec!["-f", "lavfi", "-i", &input, "-frames:v", "1"];
    all.extend(args);
    made(scratch, name, &all)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jpeg_2000_and_a_lossy_jpeg_xl_become_avif_and_a_lossless_one_png() {
    let scratch = Scratch::new();
    for (path, media_type) in [
        (still(&scratch, "a.jp2", "rgb24", &[]), "image/avif"),
        (
            still(
                &scratch,
                "lossy.jxl",
                "rgb24",
                &["-c:v", "libjxl", "-distance", "1"],
            ),
            "image/avif",
        ),
        (
            still(
                &scratch,
                "lossless.jxl",
                "rgb24",
                &["-c:v", "libjxl", "-distance", "0"],
            ),
            "image/png",
        ),
    ] {
        let (_, encoded) = conversion_of(&scratch, &path).await;
        assert_eq!(encoded.media_type, media_type, "{path:?}");
        assert_eq!((encoded.width, encoded.height), (Some(64), Some(48)));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_avif_of_10_bits_with_an_alpha_plane_keeps_its_alpha() {
    let scratch = Scratch::new();
    let path = made(
        &scratch,
        "alpha.avif",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=1:duration=1,format=rgba,colorchannelmixer=aa=0.5",
            "-frames:v",
            "1",
            "-filter_complex",
            "[0:v]split[c][a];[c]format=yuv420p10le[cy];\
             [a]alphaextract,format=gray10le[al]",
            "-map",
            "[cy]",
            "-map",
            "[al]",
            "-c:v",
            "libaom-av1",
            "-still-picture",
            "1",
        ],
    );
    let (bytes, encoded) = conversion_of(&scratch, &path).await;
    assert_eq!(encoded.media_type, "image/avif");
    let alpha = rgba_of(&scratch, &bytes).await[3 + 4 * (10 * 64 + 10)];
    assert!((110..=145).contains(&alpha), "{alpha}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_animated_avif_becomes_a_lossy_animated_webp_with_alpha_and_its_duration() {
    let scratch = Scratch::new();
    let (bytes, encoded) = conversion_of(&scratch, &sample("sequence.avif")).await;
    assert_eq!(encoded.media_type, "image/webp");
    assert_eq!(encoded.kind, Kind::Animation);
    // Lossy (`VP8 ` frames, not `VP8L`), with alpha.
    assert!(bytes.windows(4).any(|w| w == b"ALPH"));
    assert!(bytes.windows(4).any(|w| w == b"VP8 "));
    let duration = encoded.duration_ms.unwrap();
    assert_eq!(Some(duration), webp_duration(&bytes));
    assert!(duration > 0, "{duration}");
}

/// An AVIF of 10 bits of one colour, lossless, tagged with `primaries` and `transfer`.
fn tagged_avif(scratch: &Scratch, primaries: &str, transfer: &str) -> PathBuf {
    let filter = format!(
        "setparams=color_primaries={primaries}:color_trc={transfer}:colorspace=bt709:\
         range=tv,format=yuv444p10le"
    );
    made(
        scratch,
        &format!("{primaries}.avif"),
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=0xc86432:size=64x48,format=rgb48le",
            "-frames:v",
            "1",
            "-vf",
            &filter,
            "-c:v",
            "libaom-av1",
            "-still-picture",
            "1",
            "-aom-params",
            "lossless=1",
        ],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn untagged_wide_gamut_pixels_convert_as_the_same_pixels_with_a_profile() {
    let scratch = Scratch::new();
    let mut bt2020_srgb = ColorProfile::new_bt2020();
    let srgb = ColorProfile::new_srgb();
    bt2020_srgb.red_trc = srgb.red_trc.clone();
    bt2020_srgb.green_trc = srgb.green_trc.clone();
    bt2020_srgb.blue_trc = srgb.blue_trc.clone();
    for (primaries, transfer, profile) in [
        ("smpte432", "iec61966-2-1", ColorProfile::new_display_p3()),
        ("bt2020", "bt2020-10", ColorProfile::new_bt2020()),
        ("bt2020", "iec61966-2-1", bt2020_srgb),
    ] {
        let path = tagged_avif(&scratch, primaries, transfer);
        let (converted, _) = conversion_of(&scratch, &path).await;
        // The same pixels, as decoded, with the profile.
        let png = frame(FFMPEG, &path, "rgb48be", false).await.unwrap();
        let mut picture = read_png(&png).unwrap();
        picture.icc = Some(profile.encode().unwrap());
        let expected = rgba_of(&scratch, &avif(&picture).unwrap()).await;
        let found = rgba_of(&scratch, &converted).await;
        picture.icc = None;
        let unmapped = rgba_of(&scratch, &avif(&picture).unwrap()).await;
        let apart =
            |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(
            apart(&found, &expected) <= 2,
            "{primaries}: {:?}",
            &found[..4]
        );
        // Mapped, and not taken as sRGB already.
        assert!(
            apart(&found, &unmapped) > 5,
            "{primaries}: {:?}",
            &found[..4]
        );
    }
}

#[test]
fn a_grey_of_untagged_wide_gamut_with_srgbs_transfer_stays_as_it_is() {
    for primaries in ["smpte432", "smpte431", "bt2020"] {
        let mut stream = video("av1", "yuv444p10le", "1", 64);
        stream["color_primaries"] = serde_json::json!(primaries);
        stream["color_transfer"] = serde_json::json!("iec61966-2-1");
        let profile = untagged_profile(&report(serde_json::json!({"streams": [stream]})));
        let mut pixels = vec![60, 60, 60, 180, 180, 180];
        to_srgb(profile.as_deref(), false, &mut pixels);
        // DCI's white is not sRGB's: its greys are adapted, and near.
        assert!(
            pixels[..3].iter().all(|p| p.abs_diff(60) <= 2)
                && pixels[3..].iter().all(|p| p.abs_diff(180) <= 2),
            "{primaries}: {pixels:?}"
        );
    }
}

#[test]
fn a_profile_is_made_for_untagged_wide_gamut_primaries_alone() {
    let made = |primaries: &str, transfer: &str| {
        let mut stream = video("av1", "yuv444p10le", "1", 64);
        stream["color_primaries"] = serde_json::json!(primaries);
        stream["color_transfer"] = serde_json::json!(transfer);
        untagged_profile(&report(serde_json::json!({"streams": [stream]}))).is_some()
    };
    assert!(made("smpte432", "iec61966-2-1"));
    assert!(made("smpte431", "bt709"));
    assert!(made("bt2020", "bt2020-10"));
    assert!(!made("bt709", "bt709"));
    assert!(!made("bt2020", "smpte2084"));
    assert!(!made("smpte432", "arib-std-b67"));
}

#[tokio::test(flavor = "multi_thread")]
async fn hevc_copied_into_an_mp4_is_tagged_hvc1() {
    let scratch = Scratch::new();
    let path = made(
        &scratch,
        "a.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=10:duration=1",
            "-c:v",
            "libx265",
            "-pix_fmt",
            "yuv420p",
            "-x265-params",
            "log-level=error",
        ],
    );
    let (bytes, _) = conversion_of(&scratch, &path).await;
    assert!(bytes.windows(4).any(|w| w == b"hvc1"));
    assert!(!bytes.windows(4).any(|w| w == b"hev1"));
}

/// The times of the frames of the picture at `path`, in seconds, in the order the decoder
/// gives them.
fn frame_times(path: &Path) -> Vec<f64> {
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0"])
        .args(["-show_entries", "frame=pts_time", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe is installed");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split(',').next()?.parse().ok())
        .collect()
}

/// The codec and `start_time` of each stream of `path`, in order.
fn starts(path: &Path) -> Vec<(String, f64)> {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,start_time",
        ])
        .args(["-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe is installed");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let mut fields = line.split(',');
            let codec = fields.next().unwrap().to_owned();
            (codec, fields.next().unwrap().parse().unwrap())
        })
        .collect()
}

/// The conversion of an AVI of two seconds of H.264 with `b_frames` and MP3 sound, as a
/// file of `scratch`.
async fn converted_avi(scratch: &Scratch, b_frames: &str) -> PathBuf {
    let path = made(
        scratch,
        "a.avi",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=25:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=d=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-bf",
            b_frames,
            "-g",
            "12",
            "-c:a",
            "libmp3lame",
        ],
    );
    let (bytes, _) = conversion_of(scratch, &path).await;
    let mp4 = scratch.path().join("out.mp4");
    std::fs::write(&mp4, bytes).unwrap();
    mp4
}

#[tokio::test(flavor = "multi_thread")]
async fn h264_with_b_frames_from_an_avi_is_encoded_again_and_plays_in_order_with_its_sound() {
    let scratch = Scratch::new();
    let mp4 = converted_avi(&scratch, "3").await;
    let streams = starts(&mp4);
    assert_eq!(streams[0].0, "av1");
    let times = frame_times(&mp4);
    assert_eq!(times.len(), 50);
    assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
    assert!((streams[0].1 - streams[1].1).abs() <= 0.04, "{streams:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn h264_without_b_frames_from_an_avi_is_copied_from_0() {
    let scratch = Scratch::new();
    let mp4 = converted_avi(&scratch, "0").await;
    let streams = starts(&mp4);
    assert_eq!(streams[0], ("h264".to_owned(), 0.0));
    let times = frame_times(&mp4);
    assert_eq!(times.len(), 50);
    assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_of_2_by_2_becomes_one_of_4_by_4() {
    let scratch = Scratch::new();
    let path = made(
        &scratch,
        "a.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=red:size=2x2:rate=10:duration=1,format=yuv420p",
            "-c:v",
            "ffv1",
        ],
    );
    let (_, encoded) = conversion_of(&scratch, &path).await;
    assert_eq!((encoded.width, encoded.height), (Some(4), Some(4)));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interlaced_video_of_2_by_2_converts() {
    let scratch = Scratch::new();
    let path = made(
        &scratch,
        "a.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=red:size=2x2:rate=10:duration=1,format=yuv420p,setfield=tff",
            "-c:v",
            "ffv1",
        ],
    );
    let (_, encoded) = conversion_of(&scratch, &path).await;
    assert_eq!((encoded.width, encoded.height), (Some(4), Some(4)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cover_neither_png_nor_jpeg_is_a_png_in_the_conversion() {
    let scratch = Scratch::new();
    let cover = still(&scratch, "cover.bmp", "bgr24", &[]);
    let path = made(
        &scratch,
        "a.m4a",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-i",
            cover.to_str().unwrap(),
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:a",
            "alac",
            "-c:v",
            "copy",
            "-disposition:v",
            "attached_pic",
        ],
    );
    let (bytes, _) = conversion_of(&scratch, &path).await;
    let flac = scratch.path().join("out.flac");
    std::fs::write(&flac, bytes).unwrap();
    let report = probe::ffprobe(&flac).await.unwrap().unwrap();
    let covers: Vec<_> = report
        .streams()
        .iter()
        .filter(|stream| stream.is_video() && !stream.is_picture())
        .map(|stream| stream.codec_name().unwrap())
        .collect();
    assert_eq!(covers, ["png"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cover_that_cannot_be_decoded_is_left_out_and_the_sound_converts() {
    let scratch = Scratch::new();
    let cover = still(&scratch, "cover.bmp", "bgr24", &[]);
    let path = made(
        &scratch,
        "a.m4a",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-i",
            cover.to_str().unwrap(),
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:a",
            "alac",
            "-c:v",
            "copy",
            "-disposition:v",
            "attached_pic",
        ],
    );
    // A BMP of no bits a pixel, which ffmpeg cannot decode.
    let mut damaged = std::fs::read(&path).unwrap();
    let covr = damaged.windows(4).position(|w| w == b"covr").unwrap();
    let bmp = covr + damaged[covr..].windows(2).position(|w| w == b"BM").unwrap();
    damaged[bmp + 28..bmp + 30].copy_from_slice(&[0, 0]);
    std::fs::write(&path, damaged).unwrap();
    let (bytes, encoded) = conversion_of(&scratch, &path).await;
    assert_eq!(encoded.media_type, "audio/flac");
    let flac = scratch.path().join("out.flac");
    std::fs::write(&flac, bytes).unwrap();
    let report = probe::ffprobe(&flac).await.unwrap().unwrap();
    assert!(report.streams().iter().all(|stream| !stream.is_video()));
}

/// A second page of the video at `path`, of `seconds`, in `library`'s item.
async fn add_page(library: &Library, path: &Path, seconds: u32) -> i64 {
    let bytes = std::fs::read(path).unwrap();
    let mut writer = library.blobs.writer().await.unwrap();
    writer.write_all(&bytes).await.unwrap();
    let stored = writer.finish().await.unwrap();
    let item = library.item;
    library
        .database
        .write(move |tx| {
            items::record_blob(tx, &stored).unwrap();
            tx.execute(
                "INSERT INTO pages (item_id, position) VALUES (?1, 2)",
                [item.as_bytes().as_slice()],
            )?;
            let page = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO versions (page_id, blob_id, is_default, kind, duration_ms, \
                 convertible, added_at) VALUES (?1, ?2, 1, ?3, ?4, 1, 1)",
                params![
                    page,
                    stored.id.to_string(),
                    items::kind_column(Kind::Video).unwrap(),
                    i64::from(seconds) * 1000
                ],
            )?;
            Ok::<_, db::Error>(page)
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_progress_of_an_item_of_several_pages_counts_them_all_and_never_goes_back() {
    let scratch = Scratch::new();
    let first = avi(&scratch, 1);
    let second = avi(&scratch, 2);
    let library = library_with_a_video(scratch, &first, 1).await;
    let page = add_page(&library, &second, 2).await;
    let hub = Events::new();
    let mut stream = hub.subscribe(None);
    for page in [library.page, page] {
        let (context, _progress, _stop) = Context::for_test(
            library.database.clone(),
            library.blobs.clone(),
            library.thumbnails.clone(),
            hub.clone(),
        );
        Convert {
            item: library.item,
            page,
            device: None,
            added: None,
        }
        .run(context)
        .await
        .unwrap();
    }
    // Every event published is here already; a last one marks their end.
    hub.item_refused(Refusal {
        item: library.item,
        reason: RefusalReason::NotMedia,
        device: None,
        hidden: false,
    });
    let (mut pages, mut seen) = (Vec::new(), Vec::new());
    while let Some(events::Next::Event(published)) = stream.next().await {
        match published.event {
            hoard_api::ServerEvent::Converting {
                page, done, total, ..
            } => {
                pages.push(page);
                seen.push((done, total));
            }
            _ => break,
        }
    }
    // Each names the page being converted.
    pages.dedup();
    assert_eq!(pages, [library.page, page]);
    assert!(seen.len() >= 2, "{seen:?}");
    assert!(seen.iter().all(|(_, total)| *total == 3000), "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "{seen:?}");
    assert!(seen[0].0 <= 1000, "{seen:?}");
    assert!(seen.last().unwrap().0 >= 1000, "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convert_whose_item_is_deleted_stops_its_ffmpeg_and_writes_nothing() {
    let scratch = Scratch::new();
    let source = avi(&scratch, 120);
    let root = scratch.path().to_owned();
    let library = library_with_a_video(scratch, &source, 120).await;
    let (context, mut progress, _stop) = Context::for_test(
        library.database.clone(),
        library.blobs.clone(),
        library.thumbnails.clone(),
        Events::new(),
    );
    let job = Convert {
        item: library.item,
        page: library.page,
        device: None,
        added: None,
    };
    let running = tokio::spawn(job.run(context));
    tokio::time::timeout(Duration::from_secs(120), progress.recv())
        .await
        .expect("progress was reported")
        .unwrap();
    let staged = root.join("derivatives/tmp/convert-1");
    assert!(being_written(&staged));
    #[cfg(target_os = "linux")]
    assert_eq!(nice_of(&process_naming(&staged).unwrap()), 10);
    let item = library.item;
    library
        .database
        .write(move |tx| {
            tx.execute(
                "DELETE FROM items WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
        })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(60), running)
        .await
        .expect("the job ended")
        .unwrap()
        .expect("and succeeded");
    assert!(!being_written(&staged), "ffmpeg was killed");
    assert!(!staged.exists());
    assert_eq!(version_count(&library).await, 0);
}

/// The niceness of the main thread of the process `id`. Not of its others: the priority
/// is set once it has started, and a thread it started before keeps its own.
#[cfg(target_os = "linux")]
fn nice_of(id: &str) -> i32 {
    let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap();
    // The 19th field, the 17th after the program's name in parentheses.
    let after = &stat[stat.rfind(')').unwrap() + 2..];
    after.split(' ').nth(16).unwrap().parse().unwrap()
}

#[tokio::test]
async fn an_added_pages_progress_counts_it_alone_and_the_items_own_leaves_it_out() {
    let library = library_with_a_tiff().await;
    let (item, own) = (library.item, library.page);
    let (own, added) = library
        .database
        .write(move |tx| {
            let new = NewVersion {
                blob: Stored {
                    id: BlobId::of(b"added"),
                    size: 5,
                },
                file_name: None,
                media_type: None,
                kind: Kind::Video,
            };
            let added = items::add_pending(tx, item, &[new], 1, Some(3)).unwrap()[0];
            for (page, ms) in [(own, 100), (added, 7)] {
                tx.execute(
                    "UPDATE versions SET convertible = 1, duration_ms = ?2 WHERE page_id = ?1",
                    [page, ms],
                )?;
            }
            let read = |page| to_convert(tx, item, page).map(|source| source.unwrap().total_ms);
            let totals = (read(own)?, read(added)?);
            // Ready, only the added page is still to convert.
            items::make_ready(tx, item)?;
            assert!(to_convert(tx, item, own)?.is_none());
            assert_eq!(read(added)?, 7);
            Ok::<_, db::Error>(totals)
        })
        .await
        .unwrap();
    assert_eq!((own, added), (100, 7));
}
