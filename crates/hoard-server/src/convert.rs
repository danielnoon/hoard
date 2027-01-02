//! The `convert` job: converts a page's default version that is outside the set into the
//! set, and adds the conversion as the page's default version with the file as added
//! kept as its original (docs/design/server.md, "Converting" and "From a file to a ready
//! item").
//!
//! A still picture is decoded at full size, by `image` or else by `ffmpeg`, and encoded
//! in this process: a PNG keeps up to 16 bits a channel and the ICC profile; an AVIF is
//! 8-bit sRGB, its pixels converted from the profile with moxcms. An animation becomes an
//! animated WebP by `ffmpeg`. The orientation is applied to the pixels, and no EXIF or
//! XMP is carried. A video or a sound is converted by `ffmpeg` into a staged file, as
//! its plan says (`formats::VideoPlan`, `formats::SoundPlan`), reporting how far it has
//! got, and the file is then moved into the blob store.

use std::borrow::Cow;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use hoard_api::{ItemId, Kind};
use image::codecs::avif::AvifEncoder;
use image::codecs::png::{PngDecoder, PngEncoder};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Limits};
use moxcms::{
    CicpColorPrimaries, CicpProfile, ColorProfile, DataColorSpace, Layout, MatrixCoefficients,
    TransferCharacteristics, TransformOptions,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

use crate::accounts::now;
use crate::blobs::{BlobId, Stored};
use crate::events::{self, Notice};
use crate::formats::{self, Conversion, Sound, SoundPlan, VideoPlan, jxl};
use crate::items::refuse::{RefusalReason, refuse_pages};
use crate::items::{self, ready};
use crate::jobs::{self, Context, Failure, Job, Outcome};
use crate::probe::{self, Report};
use crate::thumbnails::MakeThumbnails;

/// ravif's speed (1 slowest, 10 fastest) and quality (1 to 100) for an AVIF conversion
/// (docs/design/server.md, "Measured conversion quality").
pub const AVIF_SPEED: u8 = 8;
pub const AVIF_QUALITY: u8 = 95;

/// SVT-AV1's preset (slower to faster) and CRF (better to smaller) for a video's
/// conversion (docs/design/server.md, "Measured video conversion").
pub const AV1_PRESET: u8 = 6;
pub const AV1_CRF: u8 = 24;

/// The longest a video's or a sound's `ffmpeg` may run, and the longest it may go without
/// reporting progress, before it is killed and tried again later.
const MEDIA_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);
const SILENCE: Duration = Duration::from_secs(10 * 60);

/// How often a conversion's `converting` event is published, at most, and its job's
/// progress, which the event ring keeps.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);
const JOB_PROGRESS_EVERY: Duration = Duration::from_secs(30);

/// How often a running `ffmpeg`'s job looks whether the server is stopping.
const STOP_POLL: Duration = Duration::from_millis(200);

/// How often a running conversion's job looks whether its item is gone.
const GONE_POLL: Duration = Duration::from_secs(2);

/// How much the conversion's `ffmpeg` gives way to the rest of the machine: its niceness
/// on Unix.
#[cfg(unix)]
const NICE: i32 = 10;

/// SVT-AV1's level of parallelism, which bounds the threads it takes.
const AV1_PARALLELISM: u8 = 3;

/// libwebp's quality for an animation that is not lossless.
const WEBP_QUALITY: &str = "90";

/// The most bytes a decoded picture may take: a larger one fails for good.
const MAX_DECODED: u64 = 1 << 30;

/// How long one `ffmpeg` may run before it is killed and tried again later.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// The program that decodes and converts what `image` cannot, found on the `PATH`.
const FFMPEG: &str = "ffmpeg";

/// The job: convert the default version of one page of one item. `device` is the one
/// that committed the item or added the page, which the notices name.
#[derive(Debug, Serialize, Deserialize)]
pub struct Convert {
    pub item: ItemId,
    /// The page's row ID.
    pub page: i64,
    #[serde(default)]
    pub device: Option<i64>,
    /// The page again when it was added to an item that exists, and is pending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<i64>,
}

impl Job for Convert {
    const KIND: &'static str = "convert";
    // A conversion may use every core.
    const CONCURRENCY: usize = 1;

    /// On failing for good, refuses its page if the item is still processing, or the page
    /// pending, as not convertible, leaving the files to reconcile; once no `convert` of the
    /// item's own is queued or running, every other page of its own still unconverted too
    /// (its `convert` failed by the runner itself). When that left the item no page, the item
    /// went with them. Otherwise, once no `convert` is queued or running, enqueues the
    /// `thumbnails`, the item's or the added page's; then settles the item.
    fn ended(
        &self,
        tx: &Transaction<'_>,
        outcome: Outcome,
    ) -> Result<Vec<Notice>, crate::db::Error> {
        let converting = ready::converting(tx, self.item, self.added)?;
        // A page converted already is fine, however this run of its job ended.
        let refused: Vec<_> = unconverted(tx, self.item, self.added)?
            .into_iter()
            .filter(|&page| !converting || (outcome == Outcome::Failed && page == self.page))
            .map(|page| (page, RefusalReason::NotConvertible))
            .collect();
        let mut notices = refuse_pages(tx, self.item, &refused)?
            .map(|refused| refused.notices(self.item, self.device))
            .unwrap_or_default();
        if !converting && ready::awaits_thumbnails(tx, self.item, self.added)? {
            jobs::enqueue(
                tx,
                &MakeThumbnails {
                    item: self.item,
                    device: self.device,
                    added: self.added,
                },
            )?;
        }
        notices.extend(ready::settle(tx, self.item, self.device)?);
        Ok(notices)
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
        let staged = context
            .thumbnails()
            .staging(&format!("convert-{}", context.id()));
        let (own, before, total) = (
            source.duration_ms.unwrap_or(0),
            source.converted_ms,
            source.total_ms,
        );
        // The job's progress, which the event ring keeps, less often than `converting`.
        let job_progress = std::sync::Mutex::new(None);
        let progress = |done: u64| {
            if total == 0 {
                return;
            }
            let done = (before + done.min(own)).min(total);
            let mut last = job_progress
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = Instant::now();
            if due(*last, now, JOB_PROGRESS_EVERY) {
                *last = Some(now);
                context.progress(done, total);
            }
            drop(last);
            context.events().converting(events::Conversion {
                item,
                page,
                done,
                total,
                hidden: source.sensitive,
            });
        };
        // Set once the item is gone, which stops the conversion as a stopping server does.
        let gone = AtomicBool::new(false);
        let stopping = || context.is_stopping() || gone.load(Ordering::Relaxed);
        let run = Run {
            ffmpeg: FFMPEG,
            stopping: &stopping,
            staged: &staged,
            progress: &progress,
        };
        let encoded = tokio::select! {
            encoded = convert_file(&path, &run) => encoded,
            never = watch_for_removal(&context, item, page, &gone) => match never {},
        };
        if context.is_stopping() {
            return Err(Failure::stopped());
        }
        // Gone, however the conversion ended: nothing is to be written.
        if gone.load(Ordering::Relaxed) || (encoded.is_err() && is_gone(&context, item, page).await)
        {
            return Ok(());
        }
        let encoded = encoded?;

        // As a commit does: a staged file, which may be large, is hashed before the pin,
        // and nothing is removed from the store from before the blob is written until the
        // row that names it is.
        let hashed = match &encoded.body {
            Body::Bytes(_) => None,
            Body::Staged(file) => Some(
                context
                    .blobs()
                    .hash(file.path())
                    .await
                    .map_err(store_failed)?,
            ),
        };
        let pin = context.blobs().pin().await;
        let stored = match (&encoded.body, hashed) {
            (Body::Bytes(bytes), _) => {
                let mut writer = context.blobs().writer().await.map_err(store_failed)?;
                writer
                    .write_all(bytes)
                    .await
                    .map_err(|error| store_failed(error.into()))?;
                writer.finish().await.map_err(store_failed)?
            }
            (Body::Staged(_), hashed) => {
                let hashed = hashed.expect("a staged file was hashed above");
                context.blobs().place(hashed).await.map_err(store_failed)?
            }
        };
        context
            .database()
            .write(move |tx| add(tx, item, page, &source, stored, &encoded))
            .await?;
        drop(pin);
        Ok(())
    }
}

/// Whether there is nothing left to convert at `page` of `item`: the item is gone. A
/// database that cannot be read says nothing.
async fn is_gone(context: &Context, item: ItemId, page: i64) -> bool {
    let found = context
        .database()
        .read(move |connection| to_convert(connection, item, page))
        .await;
    matches!(found, Ok(None))
}

/// Looks every [`GONE_POLL`] whether the item is gone, and sets `gone` once it is. Never
/// returns: it is dropped with the conversion.
async fn watch_for_removal(
    context: &Context,
    item: ItemId,
    page: i64,
    gone: &AtomicBool,
) -> std::convert::Infallible {
    let mut poll = tokio::time::interval(GONE_POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        poll.tick().await;
        if is_gone(context, item, page).await {
            gone.store(true, Ordering::Relaxed);
        }
    }
}

fn store_failed(error: crate::blobs::Error) -> Failure {
    Failure::retry(format!("could not store the conversion: {error}"))
}

/// Called in the write that ends `item`'s `probe`, or that of the page `added` to it:
/// enqueues a `convert` for each page of [`unconverted`], when none of them is queued or
/// running. Answers whether a conversion is awaited.
pub fn enqueue_for(
    tx: &Transaction<'_>,
    item: ItemId,
    device: Option<i64>,
    added: Option<i64>,
) -> Result<bool, crate::db::Error> {
    if ready::converting(tx, item, added)? {
        return Ok(true);
    }
    let pages = unconverted(tx, item, added)?;
    for &page in &pages {
        jobs::enqueue(
            tx,
            &Convert {
                item,
                page,
                device,
                added,
            },
        )?;
    }
    Ok(!pages.is_empty())
}

/// The pages of the processing `item` whose default version is still convertible, in order,
/// the pending ones left out; or the page `added` to `item`, while it is pending and its
/// default version still convertible.
pub(crate) fn unconverted(
    tx: &Transaction<'_>,
    item: ItemId,
    added: Option<i64>,
) -> Result<Vec<i64>, crate::db::Error> {
    tx.prepare_cached(
        "SELECT pages.id FROM pages \
         JOIN items ON items.id = pages.item_id \
         JOIN versions ON versions.page_id = pages.id AND versions.is_default = 1 \
         WHERE pages.item_id = ?1 \
           AND CASE WHEN ?2 IS NULL THEN items.processing = 1 AND pages.pending = 0 \
               ELSE pages.id = ?2 AND pages.pending = 1 END \
           AND versions.convertible = 1 AND versions.is_original = 0 \
         ORDER BY pages.position",
    )?
    .query_map(params![item.as_bytes().as_slice(), added], |row| row.get(0))?
    .collect()
}

/// The default version to convert.
#[derive(Debug)]
struct Source {
    version: i64,
    blob: BlobId,
    file_name: Option<String>,
    /// Its duration as the probe read it, the whole of a conversion's progress.
    duration_ms: Option<u64>,
    /// The durations of the item's pages converted already, and of those converted or to
    /// convert: a conversion's progress counts them all, without the pending ones. That of a
    /// pending page counts it alone.
    converted_ms: u64,
    total_ms: u64,
    /// Whether the item is sensitive, which hides its progress from those who do not see
    /// sensitive items.
    sensitive: bool,
}

/// The page's default version, when the item is processing or the page pending, it is
/// convertible and the page has no original yet.
fn to_convert(
    connection: &rusqlite::Connection,
    item: ItemId,
    page: i64,
) -> Result<Option<Source>, crate::db::Error> {
    connection
        .query_row(
            "SELECT versions.id, versions.blob_id, versions.file_name, versions.duration_ms, \
                    items.sensitive, \
                    (SELECT coalesce(sum(v.duration_ms), 0) FROM pages AS p \
                     JOIN versions AS v ON v.page_id = p.id \
                     WHERE p.item_id = ?2 AND (p.id = ?1 OR (p.pending = 0 AND pages.pending = 0)) \
                       AND v.is_original = 1), \
                    (SELECT coalesce(sum(v.duration_ms), 0) FROM pages AS p \
                     JOIN versions AS v ON v.page_id = p.id \
                     WHERE p.item_id = ?2 AND (p.id = ?1 OR (p.pending = 0 AND pages.pending = 0)) \
                       AND (v.is_original = 1 OR \
                           (v.is_default = 1 AND v.convertible = 1 AND NOT EXISTS \
                            (SELECT 1 FROM versions AS o \
                             WHERE o.page_id = p.id AND o.is_original = 1)))) \
             FROM pages \
             JOIN items ON items.id = pages.item_id \
             JOIN versions ON versions.page_id = pages.id AND versions.is_default = 1 \
             WHERE pages.id = ?1 AND pages.item_id = ?2 AND (items.processing = 1 OR pages.pending = 1) \
               AND versions.convertible = 1 AND versions.is_original = 0 \
               AND NOT EXISTS (SELECT 1 FROM versions AS original \
                               WHERE original.page_id = pages.id AND original.is_original = 1)",
            params![page, item.as_bytes().as_slice()],
            |row| {
                let blob: String = row.get(1)?;
                let duration: Option<i64> = row.get(3)?;
                Ok((
                    row.get(0)?,
                    blob,
                    row.get(2)?,
                    duration.and_then(|ms| u64::try_from(ms).ok()),
                    row.get(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            },
        )
        .optional()?
        .map(
            |(version, blob, file_name, duration_ms, sensitive, converted, total)| {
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
                    duration_ms,
                    converted_ms: u64::try_from(converted).unwrap_or(0),
                    total_ms: u64::try_from(total).unwrap_or(0),
                    sensitive,
                })
            },
        )
        .transpose()
}

/// The one write: adds the conversion as the page's default version and makes the
/// version it was made from the page's original, unless the page has been converted
/// since or is no longer to convert, in which case it writes nothing.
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
         (page_id, blob_id, is_default, file_name, media_type, kind, width, height, \
          duration_ms, added_at) \
         VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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
            encoded.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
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
    body: Body,
    kind: Kind,
    media_type: &'static str,
    extension: &'static str,
    width: Option<u32>,
    height: Option<u32>,
    duration_ms: Option<u64>,
}

/// A conversion's bytes: in memory, for a picture's, or in a staged file.
#[derive(Debug)]
enum Body {
    Bytes(Vec<u8>),
    Staged(Staged),
}

/// A staged file, removed when this is dropped: once its conversion is stored, or when
/// the conversion fails or stops.
#[derive(Debug)]
struct Staged(PathBuf);

impl Staged {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.0) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => tracing::warn!(
                "could not remove the staged conversion {}: {error}",
                self.0.display()
            ),
            _ => {}
        }
    }
}

/// What a conversion is given besides its file.
struct Run<'a> {
    /// The program to run.
    ffmpeg: &'a str,
    /// Whether to give up: the server is stopping, or the item is gone.
    stopping: &'a (dyn Fn() -> bool + Sync),
    /// Where a video's or a sound's conversion is written.
    staged: &'a Path,
    /// Told the milliseconds a video or a sound has been converted up to, at most once a
    /// second.
    progress: &'a (dyn Fn(u64) + Sync),
}

/// Converts the file at `path`, giving up when `run` says to: before a picture's decode
/// and before its encode, during an animation's `ffmpeg`, and between the progress
/// reports of a video or a sound.
async fn convert_file(path: &Path, run: &Run<'_>) -> Result<Encoded, Failure> {
    let Some(report) = probe::ffprobe(path).await? else {
        return Err(Failure::permanent("ffprobe cannot read the file"));
    };
    let facts = probe::facts(&report);
    let jxl_lossless = jxl_lossless(path, &report).await?;
    let Some(conversion) = formats::conversion(&report, &facts, jxl_lossless) else {
        return Err(Failure::permanent(
            "the file is neither a picture nor a sound",
        ));
    };
    if (run.stopping)() {
        return Err(Failure::stopped());
    }
    let ffmpeg = run.ffmpeg;
    match conversion {
        Conversion::Png | Conversion::Avif => {
            let mut picture = decode(path, &report, (facts.width, facts.height), ffmpeg).await?;
            if picture.icc.is_none() && picture.image.color().has_color() {
                picture.icc = untagged_profile(&report);
            }
            if (run.stopping)() {
                return Err(Failure::stopped());
            }
            tokio::task::spawn_blocking(move || encode(&picture, &conversion))
                .await
                .map_err(|error| match error.try_into_panic() {
                    Ok(panic) => std::panic::resume_unwind(panic),
                    Err(_) => Failure::stopped(),
                })?
        }
        Conversion::AnimatedWebp { lossless } => {
            let animating = animate(path, &report, lossless, ffmpeg, "libwebp_anim");
            let bytes = unless_stopping(run.stopping, animating).await?;
            let duration_ms = webp_duration(&bytes);
            let (width, height) = probe::webp_canvas(&bytes)
                .map_or((facts.width, facts.height), |(w, h)| (Some(w), Some(h)));
            Ok(Encoded {
                body: Body::Bytes(bytes),
                kind: Kind::Animation,
                media_type: "image/webp",
                extension: "webp",
                width,
                height,
                duration_ms,
            })
        }
        Conversion::Video(plan) => {
            let staged = Staged(run.staged.to_owned());
            convert_media(path, video_args(&plan), &staged, run).await?;
            stored_as(staged, Kind::Video, "video/mp4", "mp4").await
        }
        Conversion::Sound(plan) => {
            let staged = Staged(run.staged.to_owned());
            convert_sound(path, &plan, &staged, run).await?;
            let into = plan.into;
            stored_as(staged, Kind::Audio, into.media_type(), into.extension()).await
        }
    }
}

/// Whether the file at `path` is stored without loss, as its own header says, when its
/// picture is a JPEG XL.
async fn jxl_lossless(path: &Path, report: &Report) -> Result<Option<bool>, Failure> {
    let codec = report
        .streams()
        .iter()
        .find(|stream| stream.is_picture())
        .and_then(|stream| stream.codec_name());
    if !matches!(codec, Some("jpegxl" | "jpegxl_anim")) {
        return Ok(None);
    }
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(path)
            .map_err(|error| Failure::retry(format!("could not read the file: {error}")))?;
        Ok(jxl::lossless(io::BufReader::new(file)))
    })
    .await
    .map_err(|_| Failure::stopped())?
}

/// `work`'s answer, or the stop, once `stopping` says so, looked at every [`STOP_POLL`]:
/// `work` is then dropped, which kills the `ffmpeg` it runs.
async fn unless_stopping<T>(
    stopping: &(dyn Fn() -> bool + Sync),
    work: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    let mut poll = tokio::time::interval(STOP_POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio::pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return done,
            _ = poll.tick() => if stopping() {
                return Err(Failure::stopped());
            },
        }
    }
}

/// The milliseconds the animated WebP `bytes` plays for once: the sum of its frames'
/// durations, each in its `ANMF` chunk; `None` when it has none.
fn webp_duration(bytes: &[u8]) -> Option<u64> {
    let mut total = None;
    let mut at = 12;
    while let Some(header) = bytes.get(at..at + 8) {
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if &header[..4] == b"ANMF"
            && let Some(ms) = bytes.get(at + 20..at + 23)
        {
            let ms = u32::from_le_bytes([ms[0], ms[1], ms[2], 0]);
            total = Some(total.unwrap_or(0) + u64::from(ms));
        }
        at += 8 + size + (size & 1);
    }
    total
}

/// Converts the sound of `path` by `plan`. When it fails for good with a cover to encode,
/// which `ffmpeg` may not decode, it is made once more without those covers.
async fn convert_sound(
    path: &Path,
    plan: &SoundPlan,
    staged: &Staged,
    run: &Run<'_>,
) -> Result<(), Failure> {
    let done = convert_media(path, sound_args(plan), staged, run).await;
    let encoded = plan.covers.iter().any(|(_, png)| *png);
    if !encoded || !matches!(&done, Err(failure) if failure.is_permanent()) {
        return done;
    }
    let mut plan = plan.clone();
    plan.covers.retain(|(_, png)| !png);
    convert_media(path, sound_args(&plan), staged, run).await
}

/// The staged conversion with what its version says of it: its size and duration as
/// `ffprobe` reads them from it.
async fn stored_as(
    staged: Staged,
    kind: Kind,
    media_type: &'static str,
    extension: &'static str,
) -> Result<Encoded, Failure> {
    let Some(report) = probe::ffprobe(staged.path()).await? else {
        return Err(Failure::permanent("ffprobe cannot read the conversion"));
    };
    let facts = probe::facts(&report);
    Ok(Encoded {
        body: Body::Staged(staged),
        kind,
        media_type,
        extension,
        width: facts.width,
        height: facts.height,
        duration_ms: facts.duration_ms,
    })
}

/// ffmpeg's output options for a video's conversion: an MP4 of the streams `plan` keeps,
/// each copied or encoded, with the file's tags and chapters.
fn video_args(plan: &VideoPlan) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));
    // HEVC is tagged as Apple's players want it, not as `hev1`.
    if plan.encode.is_none() && plan.hevc {
        push(&["-tag:v", "hvc1"]);
    }
    push(&["-map", &format!("0:{}", plan.picture)]);
    for (index, _) in &plan.sounds {
        push(&["-map", &format!("0:{index}")]);
    }
    for index in &plan.subtitles {
        push(&["-map", &format!("0:{index}")]);
    }
    match &plan.encode {
        None => push(&["-c:v", "copy"]),
        Some(av1) => {
            let pixels = if av1.ten_bit {
                "yuv420p10le"
            } else {
                "yuv420p"
            };
            push(&["-c:v", "libsvtav1", "-preset", &AV1_PRESET.to_string()]);
            let parallel = format!("lp={AV1_PARALLELISM}");
            push(&["-crf", &AV1_CRF.to_string(), "-svtav1-params", &parallel]);
            push(&["-pix_fmt", pixels]);
            let mut filters = Vec::new();
            if av1.from_zero {
                filters.push("setpts=PTS-STARTPTS");
            }
            // `bwdif` refuses a picture that small.
            if av1.deinterlace && !av1.small {
                // One frame for each frame, not one for each field: the frame rate is
                // kept.
                filters.push("bwdif=mode=send_frame");
            }
            if av1.small {
                filters.push("scale=w='max(4,iw)':h='max(4,ih)':flags=neighbor");
            }
            if !filters.is_empty() {
                push(&["-filter:v", &filters.join(",")]);
            }
            let names = [
                "-color_primaries",
                "-color_trc",
                "-colorspace",
                "-color_range",
            ];
            for (name, tag) in names.iter().zip(&av1.colour) {
                if let Some(tag) = tag {
                    push(&[name, tag]);
                }
            }
        }
    }
    for (at, (_, sound)) in plan.sounds.iter().enumerate() {
        let codec = sound_codec(*sound, &format!(":a:{at}"));
        push(&codec.iter().map(String::as_str).collect::<Vec<_>>());
    }
    if !plan.subtitles.is_empty() {
        push(&["-c:s", "mov_text"]);
    }
    push(&["-map_metadata", "0", "-map_chapters", "0"]);
    push(&["-movflags", "+faststart", "-f", "mp4"]);
    args
}

/// ffmpeg's output options for a sound's conversion: its first sound stream, with the
/// file's tags and the cover pictures `plan` copies.
fn sound_args(plan: &SoundPlan) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));
    push(&["-map", &format!("0:{}", plan.stream)]);
    for (index, _) in &plan.covers {
        push(&["-map", &format!("0:{index}")]);
    }
    let codec = sound_codec(plan.sound, ":a");
    push(&codec.iter().map(String::as_str).collect::<Vec<_>>());
    for (at, (_, png)) in plan.covers.iter().enumerate() {
        let codec = if *png { "png" } else { "copy" };
        push(&[&format!("-c:v:{at}"), codec]);
    }
    if !plan.covers.is_empty() {
        push(&["-disposition:v", "attached_pic"]);
    }
    // The file's tags, and its sound stream's, which is where Ogg and Matroska keep
    // them, into the file's.
    push(&["-map_metadata", "0"]);
    push(&["-map_metadata:g", &format!("0:s:{}", plan.stream)]);
    // Less the fields of the old container that come with them.
    for field in CONTAINER_FIELDS {
        push(&["-metadata:g", &format!("{field}=")]);
    }
    if plan.into == formats::SoundContainer::M4a {
        push(&["-movflags", "+faststart"]);
    }
    push(&["-f", plan.into.muxer()]);
    args
}

/// The tags a container keeps of itself, which are not the sound's: cleared from a
/// sound's conversion, whose own muxer writes its own.
const CONTAINER_FIELDS: [&str; 7] = [
    "handler_name",
    "vendor_id",
    "language",
    "encoder",
    "major_brand",
    "minor_version",
    "compatible_brands",
];

/// The options that make the sound stream `specifier` (`:a`, `:a:1`) what `sound` says.
fn sound_codec(sound: Sound, specifier: &str) -> Vec<String> {
    let codec = format!("-c{specifier}");
    match sound {
        Sound::Copy => vec![codec, "copy".into()],
        Sound::Flac { dsd: false } => vec![codec, "flac".into()],
        Sound::Flac { dsd: true } => {
            let mut options = vec![codec, "flac".into()];
            for (name, value) in [
                ("-sample_fmt", "s32"),
                ("-ar", "88200"),
                ("-bits_per_raw_sample", "24"),
            ] {
                options.extend([format!("{name}{specifier}"), value.to_owned()]);
            }
            options
        }
        Sound::Opus { kbits, channels } => vec![
            codec,
            "libopus".into(),
            format!("-b{specifier}"),
            format!("{kbits}k"),
            format!("-filter{specifier}"),
            format!("aformat=channel_layouts={}", formats::opus_layout(channels)),
        ],
    }
}

/// Runs `ffmpeg` on `path` with the output options `args`, writing `staged`. Reports
/// progress as `run` says. Looks every [`STOP_POLL`] whether the server is stopping, and
/// then kills `ffmpeg` and gives up; once the server is stopping, any end of `ffmpeg`
/// gives up so. One that reports nothing for [`SILENCE`], or is ended by a signal, is
/// retried; one that runs over [`MEDIA_TIMEOUT`] fails for good, as one that fails does,
/// with its last line of errors.
async fn convert_media(
    path: &Path,
    args: Vec<String>,
    staged: &Staged,
    run: &Run<'_>,
) -> Result<(), Failure> {
    let mut command = Command::new(run.ffmpeg);
    command
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(args)
        .args(["-progress", "pipe:1", "-nostats", "-y"])
        .arg(staged.path())
        // SVT-AV1 prints its settings to stderr unless told to keep to errors, which
        // would hide ffmpeg's last line.
        .env("SVT_LOG", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = spawn(command)?;
    let mut lines = BufReader::new(child.stdout.take().expect("stdout was piped")).lines();
    let mut stderr = child.stderr.take().expect("stderr was piped");
    // Read apart, so that a full stderr never holds ffmpeg up; the last 64 KiB kept.
    let errors = tokio::spawn(async move {
        let mut kept = Vec::new();
        let mut buffer = [0; 8192];
        while let Ok(read) = stderr.read(&mut buffer).await {
            if read == 0 {
                break;
            }
            kept.extend_from_slice(&buffer[..read]);
            if kept.len() > 64 * 1024 {
                kept.drain(..kept.len() - 64 * 1024);
            }
        }
        kept
    });
    let ended = watch(&mut lines, run).await;
    if let Err(failure) = ended {
        // Killed and waited for, so that nothing writes the staged file once it is
        // removed.
        let _ = child.start_kill();
        let _ = child.wait().await;
        return Err(stopped_or(failure, run));
    }
    let status = match tokio::time::timeout(SILENCE, child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => {
            let failure = Failure::retry(format!("could not run ffmpeg: {error}"));
            return Err(stopped_or(failure, run));
        }
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Err(stopped_or(Failure::retry("ffmpeg did not exit"), run));
        }
    };
    if probe::ended_by_system(status) {
        // Killed from outside, out of memory or by a stop sent to the process group, or
        // crashed.
        let failure = Failure::retry(format!("ffmpeg was ended by {status}"));
        return Err(stopped_or(failure, run));
    }
    if !status.success() {
        let errors = errors.await.unwrap_or_default();
        let stderr = String::from_utf8_lossy(&errors);
        let last = stderr.lines().rev().find(|line| !line.trim().is_empty());
        let failure = Failure::permanent(format!(
            "ffmpeg could not convert the file: {}",
            last.unwrap_or("it gave no reason")
        ));
        return Err(stopped_or(failure, run));
    }
    Ok(())
}

/// Starts the `ffmpeg` of `command` at a low priority, so that it gives way to the rest
/// of the machine.
fn spawn(mut command: Command) -> Result<Child, Failure> {
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS);
    match command.spawn() {
        Ok(child) => {
            #[cfg(unix)]
            lower_priority(&child);
            Ok(child)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(Failure::permanent("ffmpeg is not installed"))
        }
        Err(error) => Err(Failure::retry(format!("could not run ffmpeg: {error}"))),
    }
}

/// Sets the niceness of `child`, whose threads inherit it, to [`NICE`]. A failure is
/// logged: the conversion goes on as it is.
#[cfg(unix)]
fn lower_priority(child: &Child) {
    let pid = child
        .id()
        .and_then(|id| rustix::process::Pid::from_raw(id.cast_signed()));
    if let Some(pid) = pid
        && let Err(error) = rustix::process::setpriority_process(Some(pid), NICE)
    {
        tracing::warn!("could not lower ffmpeg's priority: {error}");
    }
}

/// `failure`, or the stop when the server is stopping: an `ffmpeg` that ends then may
/// have been ended by the stop.
fn stopped_or(failure: Failure, run: &Run<'_>) -> Failure {
    if (run.stopping)() {
        Failure::stopped()
    } else {
        failure
    }
}

/// Reads ffmpeg's progress report until it ends, reporting progress as `run` says; gives
/// up when the server is stopping, when nothing comes for [`SILENCE`] and past
/// [`MEDIA_TIMEOUT`].
async fn watch<R: tokio::io::AsyncBufRead + Unpin>(
    lines: &mut tokio::io::Lines<R>,
    run: &Run<'_>,
) -> Result<(), Failure> {
    let begun = tokio::time::Instant::now();
    let mut heard = begun;
    let mut published: Option<Instant> = None;
    let mut poll = tokio::time::interval(STOP_POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if (run.stopping)() {
            return Err(Failure::stopped());
        }
        let now = tokio::time::Instant::now();
        if now.duration_since(begun) >= MEDIA_TIMEOUT {
            return Err(Failure::permanent("ffmpeg ran over 24 hours"));
        }
        if now.duration_since(heard) >= SILENCE {
            return Err(Failure::retry("ffmpeg reported nothing for 10 minutes"));
        }
        tokio::select! {
            // Cancel-safe: a line half read is kept for the next call.
            line = lines.next_line() => match line {
                Err(error) => {
                    return Err(Failure::retry(format!("could not read ffmpeg: {error}")));
                }
                Ok(None) => return Ok(()),
                Ok(Some(line)) => {
                    heard = tokio::time::Instant::now();
                    if let Some(done) = encoded_ms(&line) {
                        let now = Instant::now();
                        if due(published, now, PROGRESS_EVERY) {
                            published = Some(now);
                            (run.progress)(done);
                        }
                    }
                }
            },
            _ = poll.tick() => {}
        }
    }
}

/// The milliseconds converted, from a line of ffmpeg's `-progress` report:
/// `out_time_us=<microseconds>`.
fn encoded_ms(line: &str) -> Option<u64> {
    let micros: u64 = line.strip_prefix("out_time_us=")?.trim().parse().ok()?;
    Some(micros / 1000)
}

/// Whether progress is to be published at `now`, when it was last published at `last`:
/// at most once `every`.
fn due(last: Option<Instant>, now: Instant, every: Duration) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= every)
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

/// The animation's picture stream and the gray stream of its alpha plane that follows
/// it, if one does, as ffmpeg's `v` stream specifier numbers them: the picture stream
/// with the most frames (an animated AVIF's sequence, not its still item), the first of
/// equals.
fn animation_streams(report: &Report) -> (usize, Option<usize>) {
    let videos: Vec<_> = report.streams().iter().filter(|s| s.is_video()).collect();
    let mut chosen: Option<(usize, u64)> = None;
    for (at, stream) in videos.iter().enumerate() {
        let frames = stream.frames().unwrap_or(0);
        if stream.is_picture() && chosen.is_none_or(|(_, most)| frames > most) {
            chosen = Some((at, frames));
        }
    }
    let picture = chosen.map_or(0, |(at, _)| at);
    let alpha = videos.get(picture + 1).filter(|alpha| {
        alpha.is_picture()
            && alpha
                .pix_fmt()
                .is_some_and(|format| format.starts_with("gray"))
            && videos
                .get(picture)
                .is_some_and(|colour| colour.size() == alpha.size())
    });
    (picture, alpha.map(|_| picture + 1))
}

/// The pixel format to ask of ffmpeg for a still picture whose pixel format is `format`,
/// with an alpha plane as a second stream when `alpha_stream`: grey or colour, with alpha
/// or not, 16 bits a channel when the source has more than 8, else 8.
fn output_pixels(format: &str, alpha_stream: bool) -> &'static str {
    let grey = format.starts_with("gray") || format.starts_with("ya");
    let alpha = alpha_stream || has_alpha(format);
    match (grey, more_than_8_bits(format), alpha) {
        (true, true, true) => "ya16be",
        (true, true, false) => "gray16be",
        (true, false, true) => "ya8",
        (true, false, false) => "gray",
        (false, true, true) => "rgba64be",
        (false, true, false) => "rgb48be",
        (false, false, true) => "rgba",
        (false, false, false) => "rgb24",
    }
}

/// Whether a pixel format holds more than 8 bits a channel: one whose name ends in a
/// bit depth, but not RGB packed in 12, 15 or 16 bits (`rgb444le`, `rgb555le`,
/// `rgb565le`), whose channels hold at most 6.
fn more_than_8_bits(format: &str) -> bool {
    let packed = (format.starts_with("rgb") || format.starts_with("bgr"))
        && ["444", "555", "565"]
            .iter()
            .any(|bits| format.contains(bits));
    formats::has_bit_depth(format) && !packed
}

/// `icc` when it is a profile of the picture's colour space, RGB or, for a grey picture,
/// grey; `None` for any other, or bytes moxcms cannot read.
fn fitting_icc(icc: Option<Vec<u8>>, grey: bool) -> Option<Vec<u8>> {
    let space = ColorProfile::new_from_slice(icc.as_deref()?)
        .ok()?
        .color_space;
    let wanted = if grey {
        DataColorSpace::Gray
    } else {
        DataColorSpace::Rgb
    };
    (space == wanted).then_some(icc).flatten()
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
    let alpha_stream = report.has_alpha_stream();
    let pixels = output_pixels(format, alpha_stream);
    let channels: u64 = match pixels {
        "gray" | "gray16be" => 1,
        "ya8" | "ya16be" => 2,
        "rgb24" | "rgb48be" => 3,
        _ => 4,
    };
    let depth: u64 = if pixels.contains("16") || pixels.contains("48") || pixels.contains("64") {
        2
    } else {
        1
    };
    let bytes = u64::from(size.0.unwrap_or(0)) * u64::from(size.1.unwrap_or(0)) * channels * depth;
    if bytes > MAX_DECODED {
        return Err(too_big());
    }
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
    // An EXR holds linear light, and ffmpeg hands its samples over as they are.
    let linear = report
        .streams()
        .iter()
        .find(|stream| stream.is_picture())
        .is_some_and(|stream| stream.codec_name() == Some("exr"));
    tokio::task::spawn_blocking(move || {
        let mut picture = read_png(&png)?;
        if linear {
            picture.image = srgb_encoded(picture.image);
        }
        Ok(picture)
    })
    .await
    .map_err(|_| Failure::stopped())?
}

/// `image`, whose samples are linear light at 16 bits, with them encoded as sRGB, as a PNG
/// holds them; its alpha as it is. Done here since ffmpeg's EXR decoder lost the option for
/// it, `-apply_trc`, by 9.1.
fn srgb_encoded(mut image: DynamicImage) -> DynamicImage {
    let curve: Vec<u16> = (0..=u16::MAX)
        .map(|sample| {
            let linear = f64::from(sample) / f64::from(u16::MAX);
            let encoded = if linear <= 0.003_130_8 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            };
            (encoded * f64::from(u16::MAX)).round() as u16
        })
        .collect();
    let encode = |samples: &mut [u16]| {
        for sample in samples {
            *sample = curve[usize::from(*sample)];
        }
    };
    match &mut image {
        DynamicImage::ImageLuma16(pixels) => encode(pixels),
        DynamicImage::ImageRgb16(pixels) => encode(pixels),
        DynamicImage::ImageLumaA16(pixels) => {
            pixels.pixels_mut().for_each(|p| encode(&mut p.0[..1]))
        }
        DynamicImage::ImageRgba16(pixels) => {
            pixels.pixels_mut().for_each(|p| encode(&mut p.0[..3]))
        }
        // ffmpeg is asked for 16 bits for an EXR's floats.
        _ => {}
    }
    image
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
    let grey = !decoder.color_type().has_color();
    let icc = fitting_icc(icc, grey);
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
/// merged from the second stream when `merge_alpha`. ffmpeg's last line of errors fails it
/// for good; a timeout or a failure to run it is retried; a missing program fails for good.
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

/// The animated WebP of the animation at `path`, whose report is `report`, by the
/// encoder `encoder`: lossless or at libwebp's quality 90, keeping its alpha, each frame
/// with its own delay. Its picture stream is the one of most frames; a gray alpha plane
/// that follows it is merged, and when that fails the picture is taken alone.
async fn animate(
    path: &Path,
    report: &Report,
    lossless: bool,
    ffmpeg: &str,
    encoder: &str,
) -> Result<Vec<u8>, Failure> {
    let (picture, alpha_stream) = animation_streams(report);
    let format = report
        .streams()
        .iter()
        .filter(|stream| stream.is_video())
        .nth(picture)
        .and_then(|stream| stream.pix_fmt())
        .unwrap_or_default();
    let has_alpha = has_alpha(format);
    if let Some(alpha) = alpha_stream {
        match animate_streams(path, picture, Some(alpha), lossless, true, ffmpeg, encoder).await {
            Err(failure) if failure.is_permanent() => {}
            done => return done,
        }
    }
    animate_streams(path, picture, None, lossless, has_alpha, ffmpeg, encoder).await
}

async fn animate_streams(
    path: &Path,
    picture: usize,
    alpha: Option<usize>,
    lossless: bool,
    has_alpha: bool,
    ffmpeg: &str,
    encoder: &str,
) -> Result<Vec<u8>, Failure> {
    let mut command = Command::new(ffmpeg);
    command.args(["-v", "error", "-i"]).arg(path);
    match alpha {
        Some(alpha) => command.args([
            "-filter_complex",
            &format!("[0:v:{picture}][0:v:{alpha}]alphamerge[animation]"),
            "-map",
            "[animation]",
        ]),
        None => command.args(["-map", &format!("0:v:{picture}")]),
    };
    // Each frame keeps its own delay, in WebP's milliseconds.
    command.args(["-fps_mode", "passthrough", "-enc_time_base", "1/1000"]);
    command.args(["-c:v", encoder]);
    if lossless {
        command.args(["-lossless", "1"]);
    } else {
        command.args(["-quality", WEBP_QUALITY]);
        if has_alpha {
            command.args(["-pix_fmt", "yuva420p"]);
        }
    }
    command.args(["-loop", "0", "-f", "webp", "-"]);
    run(command).await
}

/// The most of a PNG or an animated WebP that is read from `ffmpeg`: the largest picture
/// decoded, and room for a PNG's overhead.
const MAX_OUTPUT: u64 = MAX_DECODED + 64 * 1024 * 1024;

/// Runs `command`, answering what it wrote to its standard output.
async fn run(command: Command) -> Result<Vec<u8>, Failure> {
    run_limited(command, MAX_OUTPUT).await
}

/// Runs `command`, answering what it wrote to its standard output, which may be at most
/// `limit` bytes: past that it is killed and fails for good.
async fn run_limited(mut command: Command, limit: u64) -> Result<Vec<u8>, Failure> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = spawn(command)?;
    let mut stdout = child
        .stdout
        .take()
        .expect("stdout was piped")
        .take(limit + 1);
    let mut stderr = child.stderr.take().expect("stderr was piped");
    // Read apart, so that a full stdout never waits on stderr.
    let errors = tokio::spawn(async move {
        let mut errors = Vec::new();
        let _ = stderr.read_to_end(&mut errors).await;
        errors
    });
    let work = async {
        let mut out = Vec::new();
        stdout.read_to_end(&mut out).await?;
        if out.len() as u64 > limit {
            child.start_kill()?;
            child.wait().await?;
            return Ok(None);
        }
        let status = child.wait().await?;
        Ok::<_, io::Error>(Some((status, out)))
    };
    let (status, out) = match tokio::time::timeout(TIMEOUT, work).await {
        Err(_) => return Err(Failure::retry("ffmpeg took too long")),
        Ok(Err(error)) => return Err(Failure::retry(format!("could not run ffmpeg: {error}"))),
        Ok(Ok(None)) => return Err(too_big()),
        Ok(Ok(Some(done))) => done,
    };
    let errors = errors.await.unwrap_or_default();
    if !status.success() {
        let stderr = String::from_utf8_lossy(&errors);
        let last = stderr.lines().rev().find(|line| !line.trim().is_empty());
        return Err(Failure::permanent(format!(
            "ffmpeg could not convert the file: {}",
            last.unwrap_or("it gave no reason")
        )));
    }
    if out.is_empty() {
        return Err(Failure::permanent("ffmpeg wrote nothing"));
    }
    Ok(out)
}

/// Encodes a still picture as its conversion says.
fn encode(picture: &Picture, conversion: &Conversion) -> Result<Encoded, Failure> {
    let (width, height) = (picture.image.width(), picture.image.height());
    let (bytes, media_type, extension) = match conversion {
        Conversion::Avif => (avif(picture)?, "image/avif", "avif"),
        _ => (png(picture)?, "image/png", "png"),
    };
    Ok(Encoded {
        body: Body::Bytes(bytes),
        kind: Kind::Image,
        media_type,
        extension,
        width: Some(width),
        height: Some(height),
        duration_ms: None,
    })
}

/// A PNG of up to 16 bits a channel, with the picture's ICC profile.
fn png(picture: &Picture) -> Result<Vec<u8>, Failure> {
    // PNG holds no floats: those alone are converted, the rest written as they are.
    let image = match &picture.image {
        DynamicImage::ImageRgb32F(_) => {
            Cow::Owned(DynamicImage::ImageRgb16(picture.image.to_rgb16()))
        }
        DynamicImage::ImageRgba32F(_) => {
            Cow::Owned(DynamicImage::ImageRgba16(picture.image.to_rgba16()))
        }
        image => Cow::Borrowed(image),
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

/// A profile of `primaries` with sRGB's curve.
fn srgb_curve_with(primaries: CicpColorPrimaries) -> ColorProfile {
    let mut profile = ColorProfile::new_srgb();
    profile.update_rgb_colorimetry_from_cicp(CicpProfile {
        color_primaries: primaries,
        transfer_characteristics: TransferCharacteristics::Srgb,
        matrix_coefficients: MatrixCoefficients::Identity,
        full_range: true,
    });
    profile
}

/// The ICC profile of a picture that carries none but says by its stream that its
/// colours are of a wider gamut than sRGB's: Display P3, DCI-P3's primaries with sRGB's
/// curve, or BT.2020. `None` for any other, and for one of high dynamic range.
fn untagged_profile(report: &Report) -> Option<Vec<u8>> {
    let stream = report.streams().iter().find(|stream| stream.is_picture())?;
    let [primaries, transfer, ..] = stream.colour();
    if matches!(transfer, Some("smpte2084" | "arib-std-b67")) {
        return None;
    }
    let profile = match primaries? {
        "smpte432" => ColorProfile::new_display_p3(),
        "smpte431" => srgb_curve_with(CicpColorPrimaries::Smpte431),
        "bt2020" if transfer == Some("iec61966-2-1") => srgb_curve_with(CicpColorPrimaries::Bt2020),
        "bt2020" => ColorProfile::new_bt2020(),
        _ => return None,
    };
    profile.encode().ok()
}

/// The pixels of `picture` in 8-bit sRGB, its alpha kept: one of more than 8 bits a
/// channel is converted at 16 and cut after.
fn srgb8(picture: &Picture) -> DynamicImage {
    let (width, height) = (picture.image.width(), picture.image.height());
    let color = picture.image.color();
    let alpha = color.has_alpha();
    if color.bytes_per_pixel() / color.channel_count() > 1 && picture.icc.is_some() {
        let mut pixels = if alpha {
            picture.image.to_rgba16().into_raw()
        } else {
            picture.image.to_rgb16().into_raw()
        };
        to_srgb16(picture.icc.as_deref(), alpha, &mut pixels);
        let deep = if alpha {
            image::ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageRgba16)
        } else {
            image::ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageRgb16)
        }
        .expect("the pixels are the picture's size");
        return if alpha {
            DynamicImage::ImageRgba8(deep.to_rgba8())
        } else {
            DynamicImage::ImageRgb8(deep.to_rgb8())
        };
    }
    let mut pixels = if alpha {
        picture.image.to_rgba8().into_raw()
    } else {
        picture.image.to_rgb8().into_raw()
    };
    to_srgb(picture.icc.as_deref(), alpha, &mut pixels);
    if alpha {
        image::RgbaImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgba8)
    } else {
        image::RgbImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8)
    }
    .expect("the pixels are the picture's size")
}

/// The threads each of an AVIF conversion's encodes takes: half the cores, at least 1,
/// shared by the colour and the `alpha`, which ravif encodes side by side.
fn avif_threads(cores: usize, alpha: bool) -> usize {
    (cores / if alpha { 4 } else { 2 }).max(1)
}

/// An 8-bit sRGB AVIF, full chroma, its alpha kept.
fn avif(picture: &Picture) -> Result<Vec<u8>, Failure> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = avif_threads(cores, picture.image.color().has_alpha());
    let mut out = Vec::new();
    let encoder = AvifEncoder::new_with_speed_quality(&mut out, AVIF_SPEED, AVIF_QUALITY)
        .with_num_threads(Some(threads));
    srgb8(picture)
        .write_with_encoder(encoder)
        .map_err(|error| Failure::permanent(format!("could not encode the AVIF: {error}")))?;
    Ok(out)
}

/// [`to_srgb`] at 16 bits a channel.
fn to_srgb16(icc: Option<&[u8]>, alpha: bool, pixels: &mut Vec<u16>) {
    let Some(profile) = icc.and_then(|icc| ColorProfile::new_from_slice(icc).ok()) else {
        return;
    };
    let layout = if alpha { Layout::Rgba } else { Layout::Rgb };
    let Ok(transform) = profile.create_transform_16bit(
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
