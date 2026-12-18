//! The `convert` job: converts a page's default version that is a picture or an
//! animation outside the set into the set, and adds the conversion as the page's default
//! version with the file as added kept as its original (docs/design/server.md,
//! "Converting" and "From a file to a ready item").
//!
//! A still picture is decoded at full size, by `image` or else by `ffmpeg`, and encoded
//! in this process: a PNG keeps up to 16 bits a channel and the ICC profile; an AVIF is
//! 8-bit sRGB, its pixels converted from the profile with moxcms. An animation becomes an
//! animated WebP by `ffmpeg`. The orientation is applied to the pixels, and no EXIF or
//! XMP is carried.

use std::io::{self, Cursor};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use hoard_api::{ItemId, Kind};
use image::codecs::avif::AvifEncoder;
use image::codecs::png::{PngDecoder, PngEncoder};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Limits};
use moxcms::{ColorProfile, Layout, TransformOptions};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::accounts::now;
use crate::blobs::{BlobId, Stored};
use crate::events::{Notice, Refusal};
use crate::formats::{self, Conversion, jxl};
use crate::items::refuse::RefusalReason;
use crate::items::{self, ready};
use crate::jobs::{self, Context, Failure, Job, Outcome};
use crate::probe::{self, Report};
use crate::thumbnails::MakeThumbnails;

/// ravif's speed (1 slowest, 10 fastest) and quality (1 to 100) for an AVIF conversion
/// (docs/design/server.md, "Measured conversion quality").
pub const AVIF_SPEED: u8 = 8;
pub const AVIF_QUALITY: u8 = 95;

/// libwebp's quality for an animation that is not lossless.
const WEBP_QUALITY: &str = "90";

/// The most bytes a decoded picture may take: a larger one fails for good.
const MAX_DECODED: u64 = 1 << 30;

/// How long one `ffmpeg` may run before it is killed and tried again later.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// The program that decodes and converts what `image` cannot, found on the `PATH`.
const FFMPEG: &str = "ffmpeg";

/// The job: convert the default version of one page of one item. `device` is the one
/// that committed the item, which the notice that it is ready names.
#[derive(Debug, Serialize, Deserialize)]
pub struct Convert {
    pub item: ItemId,
    /// The page's row ID.
    pub page: i64,
    #[serde(default)]
    pub device: Option<i64>,
}

impl Job for Convert {
    const KIND: &'static str = "convert";
    // A conversion may use every core.
    const CONCURRENCY: usize = 1;

    /// On failing for good, refuses the item if it is still processing, as not
    /// convertible, leaving its files to reconcile. Otherwise, once no `convert` of the
    /// item is queued or running, enqueues its `thumbnails`; then ends the job as one of
    /// those that make it ready.
    fn ended(
        &self,
        tx: &Transaction<'_>,
        outcome: Outcome,
    ) -> Result<Option<Notice>, crate::db::Error> {
        if outcome == Outcome::Failed
            && let Some(refused) =
                items::refuse::refuse(tx, self.item, RefusalReason::NotConvertible)?
        {
            return Ok(Some(Notice::Refused(Refusal {
                item: self.item,
                reason: RefusalReason::NotConvertible,
                device: self.device,
                hidden: refused.sensitive,
            })));
        }
        if !ready::converting(tx, self.item)? && ready::awaits_thumbnails(tx, self.item)? {
            jobs::enqueue(
                tx,
                &MakeThumbnails {
                    item: self.item,
                    device: self.device,
                },
            )?;
        }
        Ok(ready::end_job(tx, self.item, self.device)?.map(Notice::Items))
    }

    async fn run(self, context: Context) -> Result<(), Failure> {
        let (item, page) = (self.item, self.page);
        let Some(source) = context
            .database()
            .read(move |connection| to_convert(connection, item, page))
            .await?
        else {
            // Converted already, gone, or nothing to convert.
            return Ok(());
        };
        let Some(path) = context.blobs().local_path(&source.blob) else {
            return Err(Failure::permanent(format!(
                "the blob {} is not stored",
                source.blob
            )));
        };
        let encoded = convert_file(&path, FFMPEG).await?;
        if context.is_stopping() {
            return Err(Failure::stopped());
        }

        // As a commit does: nothing is removed from the store from before the blob is
        // written until the row that names it is.
        let pin = context.blobs().pin().await;
        let mut writer = context.blobs().writer().await.map_err(store_failed)?;
        writer
            .write_all(&encoded.bytes)
            .await
            .map_err(|error| store_failed(error.into()))?;
        let stored = writer.finish().await.map_err(store_failed)?;
        context
            .database()
            .write(move |tx| add(tx, item, page, &source, stored, &encoded))
            .await?;
        drop(pin);
        Ok(())
    }
}

fn store_failed(error: crate::blobs::Error) -> Failure {
    Failure::retry(format!("could not store the conversion: {error}"))
}

/// Called in the write that ends `item`'s `probe`: enqueues a `convert` for each page
/// whose default version is convertible, when the item is processing and has no
/// `convert` queued or running. Answers whether the item awaits a conversion.
pub fn enqueue_for(
    tx: &Transaction<'_>,
    item: ItemId,
    device: Option<i64>,
) -> Result<bool, crate::db::Error> {
    if ready::converting(tx, item)? {
        return Ok(true);
    }
    let pages = tx
        .prepare_cached(
            "SELECT pages.id FROM pages \
             JOIN items ON items.id = pages.item_id \
             JOIN versions ON versions.page_id = pages.id AND versions.is_default = 1 \
             WHERE pages.item_id = ?1 AND items.processing = 1 \
               AND versions.convertible = 1 AND versions.is_original = 0 \
             ORDER BY pages.position",
        )?
        .query_map([item.as_bytes().as_slice()], |row| row.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for &page in &pages {
        jobs::enqueue(tx, &Convert { item, page, device })?;
    }
    Ok(!pages.is_empty())
}

/// The default version to convert.
#[derive(Debug)]
struct Source {
    version: i64,
    blob: BlobId,
    file_name: Option<String>,
}

/// The page's default version, when the item is processing, it is convertible and the
/// page has no original yet.
fn to_convert(
    connection: &rusqlite::Connection,
    item: ItemId,
    page: i64,
) -> Result<Option<Source>, crate::db::Error> {
    connection
        .query_row(
            "SELECT versions.id, versions.blob_id, versions.file_name FROM pages \
             JOIN items ON items.id = pages.item_id \
             JOIN versions ON versions.page_id = pages.id AND versions.is_default = 1 \
             WHERE pages.id = ?1 AND pages.item_id = ?2 AND items.processing = 1 \
               AND versions.convertible = 1 AND versions.is_original = 0 \
               AND NOT EXISTS (SELECT 1 FROM versions AS original \
                               WHERE original.page_id = pages.id AND original.is_original = 1)",
            params![page, item.as_bytes().as_slice()],
            |row| {
                let blob: String = row.get(1)?;
                Ok((row.get(0)?, blob, row.get(2)?))
            },
        )
        .optional()?
        .map(|(version, blob, file_name)| {
            let blob = blob.parse().map_err(|_| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    "not a blob ID".into(),
                )
            })?;
            Ok(Source {
                version,
                blob,
                file_name,
            })
        })
        .transpose()
}

/// The one write: adds the conversion as the page's default version and makes the
/// version it was made from the page's original, unless the page has been converted
/// since or the item is no longer processing, in which case it writes nothing.
fn add(
    tx: &Transaction<'_>,
    item: ItemId,
    page: i64,
    source: &Source,
    stored: Stored,
    encoded: &Encoded,
) -> Result<(), Failure> {
    if to_convert(tx, item, page)?.is_none_or(|now| now.version != source.version) {
        return Ok(());
    }
    items::record_blob(tx, &stored).map_err(|error| Failure::retry(error.to_string()))?;
    let kind = items::kind_column(encoded.kind).map_err(Failure::permanent)?;
    // The original first: one default a page.
    tx.execute(
        "UPDATE versions SET is_default = 0, is_original = 1 WHERE id = ?1",
        [source.version],
    )?;
    tx.execute(
        "INSERT INTO versions \
         (page_id, blob_id, is_default, file_name, media_type, kind, width, height, added_at) \
         VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            page,
            stored.id.to_string(),
            source
                .file_name
                .as_deref()
                .map(|name| renamed(name, encoded.extension)),
            encoded.media_type,
            kind,
            encoded.width,
            encoded.height,
            now()
        ],
    )?;
    Ok(())
}

/// `name` with its extension replaced by `extension`, or given it when it has none.
fn renamed(name: &str, extension: &str) -> String {
    Path::new(name)
        .with_extension(extension)
        .to_string_lossy()
        .into_owned()
}

/// A conversion's file and what its version says of it.
#[derive(Debug)]
struct Encoded {
    bytes: Vec<u8>,
    kind: Kind,
    media_type: &'static str,
    extension: &'static str,
    width: Option<u32>,
    height: Option<u32>,
}

/// Converts the file at `path`, with `ffmpeg` the program to run.
async fn convert_file(path: &Path, ffmpeg: &str) -> Result<Encoded, Failure> {
    let Some(report) = probe::ffprobe(path).await? else {
        return Err(Failure::permanent("ffprobe cannot read the file"));
    };
    let facts = probe::facts(&report);
    let mut head = Vec::new();
    tokio::fs::File::open(path)
        .await
        .map_err(|error| Failure::retry(format!("could not read the file: {error}")))?
        .take(jxl::HEAD as u64)
        .read_to_end(&mut head)
        .await
        .map_err(|error| Failure::retry(format!("could not read the file: {error}")))?;
    let Some(conversion) = formats::conversion(&report, &facts, &head) else {
        return Err(Failure::permanent(
            "the file is not a picture or an animation",
        ));
    };
    match conversion {
        Conversion::Png | Conversion::Avif => {
            let picture = decode(path, &report, (facts.width, facts.height), ffmpeg).await?;
            tokio::task::spawn_blocking(move || encode(&picture, conversion))
                .await
                .map_err(|error| match error.try_into_panic() {
                    Ok(panic) => std::panic::resume_unwind(panic),
                    Err(_) => Failure::stopped(),
                })?
        }
        Conversion::AnimatedWebp { lossless } => {
            let alpha = picture_format(&report).is_some_and(has_alpha);
            let bytes = animate(path, lossless, alpha, ffmpeg, "libwebp_anim").await?;
            let (width, height) = probe::webp_canvas(&bytes)
                .map_or((facts.width, facts.height), |(w, h)| (Some(w), Some(h)));
            Ok(Encoded {
                bytes,
                kind: Kind::Animation,
                media_type: "image/webp",
                extension: "webp",
                width,
                height,
            })
        }
    }
}

/// A still picture decoded at full size and oriented, with its ICC profile.
#[derive(Debug)]
struct Picture {
    image: DynamicImage,
    icc: Option<Vec<u8>>,
}

/// The pixel format of the file's first picture stream.
fn picture_format(report: &Report) -> Option<&str> {
    report
        .streams()
        .iter()
        .find(|stream| stream.is_picture())
        .and_then(|stream| stream.pix_fmt())
}

/// Whether an ffmpeg pixel format carries alpha.
fn has_alpha(format: &str) -> bool {
    [
        "yuva", "gbrap", "ya", "rgba", "bgra", "argb", "abgr", "pal8",
    ]
    .iter()
    .any(|prefix| format.starts_with(prefix))
}

/// Decodes the picture at `path`, of `size` as the probe read it: by `image` when it
/// can, else by `ffmpeg`.
async fn decode(
    path: &Path,
    report: &Report,
    size: (Option<u32>, Option<u32>),
    ffmpeg: &str,
) -> Result<Picture, Failure> {
    let owned = path.to_owned();
    let read = tokio::task::spawn_blocking(move || read_picture(&owned))
        .await
        .map_err(|_| Failure::stopped())??;
    if let Some(picture) = read {
        return Ok(picture);
    }
    let format = picture_format(report).unwrap_or_default();
    let deep = formats::has_bit_depth(format);
    let alpha_stream = report.has_alpha_stream();
    let alpha = alpha_stream || has_alpha(format);
    let channels: u64 = if alpha { 4 } else { 3 };
    let bytes = u64::from(size.0.unwrap_or(0))
        * u64::from(size.1.unwrap_or(0))
        * channels
        * if deep { 2 } else { 1 };
    if bytes > MAX_DECODED {
        return Err(too_big());
    }
    let pixels = match (deep, alpha) {
        (true, true) => "rgba64be",
        (true, false) => "rgb48be",
        (false, true) => "rgba",
        (false, false) => "rgb24",
    };
    let png = match alpha_stream {
        // An alpha plane that is a second stream is put back on the picture; when that
        // fails, the picture alone.
        true => match frame(ffmpeg, path, pixels, true).await {
            Ok(png) => png,
            Err(failure) if failure.is_permanent() => frame(ffmpeg, path, pixels, false).await?,
            Err(failure) => return Err(failure),
        },
        false => frame(ffmpeg, path, pixels, false).await?,
    };
    tokio::task::spawn_blocking(move || read_png(&png))
        .await
        .map_err(|_| Failure::stopped())?
}

fn too_big() -> Failure {
    Failure::permanent("the picture is too large to convert")
}

/// Decodes with `image`, its ICC profile read and its orientation applied; `None` when
/// it cannot (a format it does not read, a file it fails on, a panic in a decoder
/// included), for `ffmpeg` to try. A picture larger than [`MAX_DECODED`] fails for good.
fn read_picture(path: &Path) -> Result<Option<Picture>, Failure> {
    std::panic::catch_unwind(|| read_picture_unguarded(path)).unwrap_or(Ok(None))
}

fn read_picture_unguarded(path: &Path) -> Result<Option<Picture>, Failure> {
    let Some(mut reader) = ImageReader::open(path)
        .ok()
        .and_then(|reader| reader.with_guessed_format().ok())
    else {
        return Ok(None);
    };
    reader.limits(limits());
    let Ok(decoder) = reader.into_decoder() else {
        return Ok(None);
    };
    decoded(decoder)
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED);
    limits
}

/// The picture of `decoder`, oriented, with its profile; `None` when it fails or has no
/// pixels.
fn decoded(mut decoder: impl ImageDecoder) -> Result<Option<Picture>, Failure> {
    if decoder.total_bytes() > MAX_DECODED {
        return Err(too_big());
    }
    let icc = decoder.icc_profile().ok().flatten();
    let Ok(orientation) = decoder.orientation() else {
        return Ok(None);
    };
    let Ok(mut image) = DynamicImage::from_decoder(decoder) else {
        return Ok(None);
    };
    if image.width() == 0 || image.height() == 0 {
        return Ok(None);
    }
    image.apply_orientation(orientation);
    Ok(Some(Picture { image, icc }))
}

/// Decodes the PNG `ffmpeg` wrote.
fn read_png(png: &[u8]) -> Result<Picture, Failure> {
    let failed = || Failure::permanent("ffmpeg wrote no picture that can be read");
    let mut decoder = PngDecoder::new(Cursor::new(png)).map_err(|_| failed())?;
    decoder.set_limits(limits()).map_err(|_| too_big())?;
    decoded(decoder)?.ok_or_else(failed)
}

/// The PNG of the whole picture at `path` in the pixel format `pixels`, its alpha plane
/// merged from the second stream when `merge_alpha`. ffmpeg's last line of errors fails
/// it for good; a timeout or a failure to run it is retried; a missing program fails for
/// good.
async fn frame(
    ffmpeg: &str,
    path: &Path,
    pixels: &str,
    merge_alpha: bool,
) -> Result<Vec<u8>, Failure> {
    let mut command = Command::new(ffmpeg);
    command.args(["-v", "error", "-i"]).arg(path);
    if merge_alpha {
        command.args([
            "-filter_complex",
            &format!("[0:v:0][0:v:1]alphamerge,format={pixels}"),
        ]);
    } else {
        command.args(["-pix_fmt", pixels]);
    }
    command.args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"]);
    run(command).await
}

/// The animated WebP of the animation at `path` by the encoder `encoder`, lossless or at
/// libwebp's quality 90, keeping its alpha when it has one.
async fn animate(
    path: &Path,
    lossless: bool,
    alpha: bool,
    ffmpeg: &str,
    encoder: &str,
) -> Result<Vec<u8>, Failure> {
    let mut command = Command::new(ffmpeg);
    command
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-c:v", encoder]);
    if lossless {
        command.args(["-lossless", "1"]);
    } else {
        command.args(["-quality", WEBP_QUALITY]);
        if alpha {
            command.args(["-pix_fmt", "yuva420p"]);
        }
    }
    command.args(["-loop", "0", "-f", "webp", "-"]);
    run(command).await
}

/// Runs `command`, answering what it wrote to its standard output.
async fn run(mut command: Command) -> Result<Vec<u8>, Failure> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(Failure::permanent("ffmpeg is not installed"));
        }
        Err(error) => return Err(Failure::retry(format!("could not run ffmpeg: {error}"))),
    };
    let output = match tokio::time::timeout(TIMEOUT, child.wait_with_output()).await {
        Err(_) => return Err(Failure::retry("ffmpeg took too long")),
        Ok(Err(error)) => return Err(Failure::retry(format!("could not run ffmpeg: {error}"))),
        Ok(Ok(output)) => output,
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let last = stderr.lines().rev().find(|line| !line.trim().is_empty());
        return Err(Failure::permanent(format!(
            "ffmpeg could not convert the file: {}",
            last.unwrap_or("it gave no reason")
        )));
    }
    if output.stdout.is_empty() {
        return Err(Failure::permanent("ffmpeg wrote nothing"));
    }
    if output.stdout.len() as u64 > MAX_DECODED {
        return Err(too_big());
    }
    Ok(output.stdout)
}

/// Encodes a still picture as its conversion says.
fn encode(picture: &Picture, conversion: Conversion) -> Result<Encoded, Failure> {
    let (width, height) = (picture.image.width(), picture.image.height());
    let (bytes, media_type, extension) = match conversion {
        Conversion::Avif => (avif(picture)?, "image/avif", "avif"),
        _ => (png(picture)?, "image/png", "png"),
    };
    Ok(Encoded {
        bytes,
        kind: Kind::Image,
        media_type,
        extension,
        width: Some(width),
        height: Some(height),
    })
}

/// A PNG of up to 16 bits a channel, with the picture's ICC profile.
fn png(picture: &Picture) -> Result<Vec<u8>, Failure> {
    let image = match &picture.image {
        DynamicImage::ImageRgb32F(_) => DynamicImage::ImageRgb16(picture.image.to_rgb16()),
        DynamicImage::ImageRgba32F(_) => DynamicImage::ImageRgba16(picture.image.to_rgba16()),
        _ => picture.image.clone(),
    };
    let mut out = Vec::new();
    let mut encoder = PngEncoder::new(&mut out);
    if let Some(icc) = &picture.icc {
        // The PNG encoder takes any profile.
        let _ = encoder.set_icc_profile(icc.clone());
    }
    image
        .write_with_encoder(encoder)
        .map_err(|error| Failure::permanent(format!("could not encode the PNG: {error}")))?;
    Ok(out)
}

/// An 8-bit sRGB AVIF, full chroma, its alpha kept.
fn avif(picture: &Picture) -> Result<Vec<u8>, Failure> {
    let (width, height) = (picture.image.width(), picture.image.height());
    let alpha = picture.image.color().has_alpha();
    let mut pixels = if alpha {
        picture.image.to_rgba8().into_raw()
    } else {
        picture.image.to_rgb8().into_raw()
    };
    to_srgb(picture.icc.as_deref(), alpha, &mut pixels);
    let image = if alpha {
        image::RgbaImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgba8)
    } else {
        image::RgbImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8)
    }
    .expect("the pixels are the picture's size");
    let mut out = Vec::new();
    image
        .write_with_encoder(AvifEncoder::new_with_speed_quality(
            &mut out,
            AVIF_SPEED,
            AVIF_QUALITY,
        ))
        .map_err(|error| Failure::permanent(format!("could not encode the AVIF: {error}")))?;
    Ok(out)
}

/// Converts 8-bit RGB or RGBA `pixels` from the ICC profile `icc` to sRGB in place. No
/// profile, or one moxcms rejects, is taken as sRGB already.
fn to_srgb(icc: Option<&[u8]>, alpha: bool, pixels: &mut Vec<u8>) {
    let Some(profile) = icc.and_then(|icc| ColorProfile::new_from_slice(icc).ok()) else {
        return;
    };
    let layout = if alpha { Layout::Rgba } else { Layout::Rgb };
    let Ok(transform) = profile.create_transform_8bit(
        layout,
        &ColorProfile::new_srgb(),
        layout,
        TransformOptions::default(),
    ) else {
        return;
    };
    let mut out = vec![0; pixels.len()];
    if transform.transform(pixels, &mut out).is_ok() {
        *pixels = out;
    }
}

#[cfg(test)]
mod tests;
