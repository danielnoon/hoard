//! The `probe` job: reads each file of a committed item with `ffprobe`, and a photo's
//! EXIF in this process, and writes what they say into the library
//! (docs/design/server.md#derivatives).
//!
//! For a processing item it first judges each page's default version against the set
//! ([`crate::formats`]): a file that is neither in it nor convertible, or that it cannot
//! read, refuses the item, which is deleted with the blobs nothing else names and
//! announced as refused; so does the probe's own failure for good. Otherwise
//! the probe sets a version's kind, media type, width, height and duration, overriding
//! what the commit guessed, and fills the item's content date, title and artist where
//! they are empty, from the first page's default version. It never touches the item's
//! changed date or changed by: a probe is the library's own work, not an edit. It marks
//! each judged default version outside the set as convertible, and the write that ends it enqueues a `convert` for each such page, or
//! the item's `thumbnails` when there is none. It can run again to the same result.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use hoard_api::{ItemId, Kind};
use jiff::tz::{Offset, TimeZone};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::convert;
use crate::events::{ItemsChange, Notice, Refusal};
use crate::formats::{self, Judgement};
use crate::items::refuse::RefusalReason;
use crate::items::{self, Actor};
use crate::jobs::{self, Context, Failure, Job, Outcome};
use crate::purge;
use crate::thumbnails::MakeThumbnails;

/// The program that reads a file's streams, found on the `PATH`.
const FFPROBE: &str = "ffprobe";

/// How long one `ffprobe` may run before it is killed and tried again later.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The job: probe the files of one item. `time_zone` is the IANA name of the zone the
/// uploading client is in, which a zoneless date is read in; UTC without one. `device` is
/// the one that committed the item, which the notice that it is ready names.
#[derive(Debug, Serialize, Deserialize)]
pub struct Probe {
    pub item: ItemId,
    #[serde(default)]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub device: Option<i64>,
}

impl Job for Probe {
    const KIND: &'static str = "probe";
    const CONCURRENCY: usize = 2;

    /// On failing for good, refuses the item if it is still processing: deletes it,
    /// keeps its refusal as not convertible and answers the notice, enqueueing nothing;
    /// its files are left to reconcile. Otherwise, as on success: enqueues a `convert`
    /// for each page whose default version it found convertible, or else the item's
    /// `thumbnails`, when it is still processing and has none queued or running; then
    /// ends the job as one of those that make it ready.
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
        // A page to convert first: the write that ends its last `convert` enqueues the
        // thumbnails, made of the conversion.
        if !convert::enqueue_for(tx, self.item, self.device)?
            && items::ready::awaits_thumbnails(tx, self.item)?
        {
            jobs::enqueue(
                tx,
                &MakeThumbnails {
                    item: self.item,
                    device: self.device,
                },
            )?;
        }
        Ok(items::ready::end_job(tx, self.item, self.device)?.map(Notice::Items))
    }

    async fn run(self, context: Context) -> Result<(), Failure> {
        // The commit checked the name; a zone that is gone since is read as UTC.
        let zone = self
            .time_zone
            .as_deref()
            .and_then(|name| TimeZone::get(name).ok())
            .unwrap_or(TimeZone::UTC);
        let item = self.item;
        let Some(found) = context
            .database()
            .read(move |connection| items::find(connection, item, SEES_ALL))
            .await?
        else {
            // Deleted since: nothing to probe.
            return Ok(());
        };

        let mut updates = Vec::new();
        let mut meta = Meta::default();
        let mut refused = None;
        'pages: for (index, page) in found.pages.iter().enumerate() {
            for version in &page.versions {
                if context.is_stopping() {
                    return Err(Failure::stopped());
                }
                // A new item's default versions are judged against the set; a ready item
                // is never refused.
                let judged = found.processing && version.is_default;
                let Some(path) = context.blobs().local_path(&version.blob) else {
                    if judged {
                        refused = Some(RefusalReason::NotConvertible);
                        break 'pages;
                    }
                    continue;
                };
                let Some(read) = read_file(&path, &zone).await? else {
                    if judged {
                        refused = Some(RefusalReason::NotMedia);
                        break 'pages;
                    }
                    continue;
                };
                if judged && read.judgement == Judgement::Neither {
                    refused = Some(RefusalReason::NotMedia);
                    break 'pages;
                }
                let Some(kind) = read.facts.kind else {
                    continue;
                };
                let (mut width, mut height) = (read.facts.width, read.facts.height);
                if kind == Kind::Image && read.orientation.is_some_and(swaps_axes) {
                    std::mem::swap(&mut width, &mut height);
                }
                updates.push(Update {
                    version: version.id,
                    kind,
                    media_type: read
                        .facts
                        .media_type
                        .map(str::to_owned)
                        .or_else(|| version.media_type.clone()),
                    width,
                    height,
                    duration_ms: read.facts.duration_ms,
                    convertible: judged.then_some(read.judgement == Judgement::Convertible),
                });
                if index == 0 && version.is_default {
                    meta = Meta {
                        title: read.tags.title,
                        artist: read.tags.artist,
                        content_at: read.exif_date.or(read.tags.date),
                    };
                }
            }
        }

        if let Some(reason) = refused {
            // A task of its own, so that a job dropped at the stop deadline still removes
            // the files of the rows it deleted and announces it.
            let task = tokio::spawn(refuse(context, item, reason, self.device));
            return match task.await {
                Ok(result) => result,
                Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
                Err(_) => Err(Failure::stopped()),
            };
        }

        // The write and its notice run in a task of their own, so that a job dropped at
        // the stop deadline still announces a change it has committed.
        let (database, events) = (context.database().clone(), context.events().clone());
        let task = tokio::spawn(async move {
            let changed = database
                .write(move |tx| apply(tx, item, &updates, &meta))
                .await?;
            // A processing item is announced once, when it becomes ready.
            if let Some(state) = changed.filter(|state| !state.processing) {
                events.items_changed(ItemsChange {
                    items: vec![item],
                    places: state.places(),
                    device: None,
                    hidden: state.sensitive,
                });
            }
            Ok(())
        });
        match task.await {
            Ok(result) => result,
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            // Only a runtime that is shutting down cancels the task.
            Err(_) => Err(Failure::stopped()),
        }
    }
}

/// Refuses a processing item whose file is neither in the set nor convertible, or that
/// has no local file: deletes it in one write, with the `blobs` rows nothing else names,
/// keeping its refusal for `reason`, then removes their files and thumbnails, holding the
/// store's `Removal` from before the write until they are gone, and publishes
/// `item_refused` naming `device`. A file that cannot be removed is logged and left to
/// reconcile.
async fn refuse(
    context: Context,
    item: ItemId,
    reason: RefusalReason,
    device: Option<i64>,
) -> Result<(), Failure> {
    // The gate before the database's writer, never after.
    let removal = context.blobs().removal().await;
    let refused = context
        .database()
        .write(move |tx| items::refuse::refuse(tx, item, reason))
        .await?;
    if let Some(refused) = &refused {
        purge::remove_files(
            context.blobs(),
            context.thumbnails(),
            &removal,
            &refused.removed,
        )
        .await;
    }
    drop(removal);
    if let Some(refused) = refused {
        context.events().item_refused(Refusal {
            item,
            reason,
            device,
            hidden: refused.sensitive,
        });
    }
    Ok(())
}

/// The probe sees every item, whoever may see it: it is the library's own work.
pub(crate) const SEES_ALL: Actor = Actor {
    user: 0,
    sees_sensitive: true,
};

/// What one file says.
struct Read {
    facts: Facts,
    judgement: Judgement,
    tags: Tags,
    exif_date: Option<i64>,
    orientation: Option<u32>,
}

/// Reads one file; `None` when `ffprobe` says it is not media.
async fn read_file(path: &Path, zone: &TimeZone) -> Result<Option<Read>, Failure> {
    let Some(report) = ffprobe(path).await? else {
        return Ok(None);
    };
    let mut facts = facts(&report);
    if report.format.format_name.as_deref() == Some("webp_pipe") {
        // ffprobe does not see that a WebP is animated, nor its size.
        if let Some((width, height)) = animated_webp(path).await {
            facts.kind = Some(Kind::Animation);
            (facts.width, facts.height) = (Some(width), Some(height));
        }
    }
    let judgement = formats::judge(&report, &facts);
    let (mut taken, mut orientation) = (None, None);
    if facts.kind == Some(Kind::Image) {
        let (path, zone) = (path.to_owned(), zone.clone());
        // Blocking file work, off the async threads.
        let from_exif = tokio::task::spawn_blocking(move || {
            read_exif(&path).map(|exif| (exif_date(&exif, &zone), exif_orientation(&exif)))
        })
        .await
        .expect("reading EXIF does not panic");
        if let Some((date, turned)) = from_exif {
            (taken, orientation) = (date, turned);
        }
    }
    Ok(Some(Read {
        tags: tags(&report, zone),
        facts,
        judgement,
        exif_date: taken,
        orientation,
    }))
}

/// The canvas of a WebP whose header says it is animated.
async fn animated_webp(path: &Path) -> Option<(u32, u32)> {
    use tokio::io::AsyncReadExt;
    let mut head = [0u8; 30];
    tokio::fs::File::open(path)
        .await
        .ok()?
        .read_exact(&mut head)
        .await
        .ok()?;
    webp_canvas(&head)
}

/// The canvas size of a WebP's first 30 bytes when it is `RIFF....WEBPVP8X` with the
/// animation flag set.
pub fn webp_canvas(head: &[u8]) -> Option<(u32, u32)> {
    if head.len() < 30
        || &head[0..4] != b"RIFF"
        || &head[8..16] != b"WEBPVP8X"
        || head[20] & 0x02 == 0
    {
        return None;
    }
    let size = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], 0]) + 1;
    Some((size(24), size(27)))
}

/// What the probe sets on a version.
#[derive(Debug)]
struct Update {
    version: i64,
    kind: Kind,
    media_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    duration_ms: Option<u64>,
    /// For a default version judged against the set: whether it is to be converted.
    convertible: Option<bool>,
}

/// What fills an item's empty fields.
#[derive(Debug, Default)]
struct Meta {
    title: Option<String>,
    artist: Option<String>,
    content_at: Option<i64>,
}

/// The one write: sets what differs, changes no changed date, and answers the item's
/// state if anything changed.
fn apply(
    tx: &Transaction<'_>,
    item: ItemId,
    updates: &[Update],
    meta: &Meta,
) -> Result<Option<items::State>, Failure> {
    let mut changed = 0;
    for update in updates {
        let kind = items::kind_column(update.kind).map_err(Failure::permanent)?;
        changed += tx.execute(
            "UPDATE versions SET kind = ?2, media_type = ?3, width = ?4, height = ?5, \
                                 duration_ms = ?6 \
             WHERE id = ?1 \
               AND page_id IN (SELECT id FROM pages WHERE item_id = ?7) \
               AND (kind IS NOT ?2 OR media_type IS NOT ?3 OR width IS NOT ?4 \
                                OR height IS NOT ?5 OR duration_ms IS NOT ?6)",
            params![
                update.version,
                kind,
                update.media_type,
                update.width,
                update.height,
                update.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
                item.as_bytes().as_slice(),
            ],
        )?;
        // Read by the write that ends the probe; no notice names a processing item.
        if let Some(convertible) = update.convertible {
            tx.execute(
                "UPDATE versions SET convertible = ?2 \
                 WHERE id = ?1 AND page_id IN (SELECT id FROM pages WHERE item_id = ?3)",
                params![update.version, convertible, item.as_bytes().as_slice()],
            )?;
        }
    }
    changed += tx.execute(
        "UPDATE items SET title = coalesce(title, ?2), artist = coalesce(artist, ?3), \
                          content_at = coalesce(content_at, ?4) \
         WHERE id = ?1 AND ((title IS NULL AND ?2 IS NOT NULL) \
                            OR (artist IS NULL AND ?3 IS NOT NULL) \
                            OR (content_at IS NULL AND ?4 IS NOT NULL))",
        params![
            item.as_bytes().as_slice(),
            meta.title,
            meta.artist,
            meta.content_at
        ],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    Ok(items::state(tx, item, SEES_ALL)?)
}

/// What `ffprobe -print_format json` says, as far as the probe reads it.
#[derive(Debug, Default, Deserialize)]
pub struct Report {
    #[serde(default)]
    streams: Vec<Stream>,
    #[serde(default)]
    format: Format,
}

#[derive(Debug, Default, Deserialize)]
struct Format {
    format_name: Option<String>,
    /// Seconds, as text.
    duration: Option<String>,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Stream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    /// The codec's profile by name, such as `High` or `Main 10`.
    profile: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    /// As text.
    nb_frames: Option<String>,
    pix_fmt: Option<String>,
    /// Whether and how the picture is interlaced: `progressive`, `tt`, `bb`, ...
    field_order: Option<String>,
    /// As text, `num:den`.
    sample_aspect_ratio: Option<String>,
    /// A picture's colour tags, by ffmpeg's names: `bt2020`, `smpte2084`, `tv`, ...
    color_primaries: Option<String>,
    color_transfer: Option<String>,
    color_space: Option<String>,
    color_range: Option<String>,
    /// A sound's channel count.
    channels: Option<u32>,
    #[serde(default)]
    side_data_list: Vec<SideData>,
    #[serde(default)]
    disposition: Disposition,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
struct SideData {
    side_data_type: Option<String>,
    /// Degrees, a whole or a fractional number depending on the ffprobe version.
    rotation: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
struct Disposition {
    #[serde(default)]
    attached_pic: i64,
}

impl Stream {
    fn is(&self, codec_type: &str) -> bool {
        self.codec_type.as_deref() == Some(codec_type)
    }

    /// Whether it is a picture stream: a video stream that is not an attached picture.
    pub(crate) fn is_picture(&self) -> bool {
        self.is("video") && self.disposition.attached_pic == 0
    }

    /// Whether it is a sound stream.
    pub(crate) fn is_sound(&self) -> bool {
        self.is("audio")
    }

    pub(crate) fn codec_name(&self) -> Option<&str> {
        self.codec_name.as_deref()
    }

    pub(crate) fn profile(&self) -> Option<&str> {
        self.profile.as_deref()
    }

    pub(crate) fn pix_fmt(&self) -> Option<&str> {
        self.pix_fmt.as_deref()
    }

    pub(crate) fn field_order(&self) -> Option<&str> {
        self.field_order.as_deref()
    }

    /// Whether it is a subtitle stream.
    pub(crate) fn is_subtitle(&self) -> bool {
        self.is("subtitle")
    }

    /// Its colour primaries, transfer, matrix and range, each `None` when unknown.
    pub(crate) fn colour(&self) -> [Option<&str>; 4] {
        [
            &self.color_primaries,
            &self.color_transfer,
            &self.color_space,
            &self.color_range,
        ]
        .map(|tag| tag.as_deref().filter(|tag| *tag != "unknown"))
    }

    pub(crate) fn channels(&self) -> Option<u32> {
        self.channels
    }

    /// Whether it is a video stream, an attached picture included, as ffmpeg's `v`
    /// stream specifier counts them.
    pub(crate) fn is_video(&self) -> bool {
        self.is("video")
    }

    /// Its width and height, as `ffprobe` reported them.
    pub(crate) fn size(&self) -> (Option<i64>, Option<i64>) {
        (self.width, self.height)
    }

    pub(crate) fn frames(&self) -> Option<u64> {
        self.nb_frames.as_deref()?.parse().ok()
    }

    /// The turn the file asks the player to apply, in degrees: the display matrix, else
    /// the older `rotate` tag.
    fn rotation(&self) -> Option<f64> {
        self.side_data_list
            .iter()
            .filter(|data| data.side_data_type.as_deref() == Some("Display Matrix"))
            .find_map(|data| data.rotation)
            .or_else(|| {
                self.tags
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("rotate"))?
                    .1
                    .trim()
                    .parse()
                    .ok()
            })
            .filter(|degrees| degrees.is_finite())
    }
}

/// The size a picture stream of `width` by `height` is shown in: its width stretched
/// by a pixel shape that is not square, then the sides traded when it is turned a
/// quarter.
fn displayed(stream: &Stream, width: u32, height: u32, stretch: bool) -> (u32, u32) {
    let ratio = stream
        .sample_aspect_ratio
        .as_deref()
        .filter(|_| stretch)
        .and_then(|text| {
            let (num, den) = text.split_once(':')?;
            let (num, den) = (
                num.trim().parse::<u64>().ok()?,
                den.trim().parse::<u64>().ok()?,
            );
            (num > 0 && den > 0 && num != den).then_some((num, den))
        });
    let width = match ratio {
        Some((num, den)) => {
            let stretched = (u64::from(width) * num + den / 2) / den;
            u32::try_from(stretched).unwrap_or(u32::MAX).max(1)
        }
        None => width,
    };
    let quarters = stream
        .rotation()
        .map(|degrees| (degrees / 90.0).round() as i64)
        .unwrap_or(0)
        .rem_euclid(4);
    if quarters % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    }
}

impl Report {
    pub(crate) fn streams(&self) -> &[Stream] {
        &self.streams
    }

    /// The demuxer's names, comma-separated, such as `mov,mp4,m4a,3gp,3g2,mj2`.
    pub(crate) fn format_name(&self) -> Option<&str> {
        self.format.format_name.as_deref()
    }

    /// The `major_brand` tag of a file of the MP4 family, trimmed; `None` for any other
    /// format.
    pub(crate) fn major_brand(&self) -> Option<&str> {
        let format = self.format_name().unwrap_or_default();
        if !format.split(',').any(|part| part == "mov") {
            return None;
        }
        Some(
            self.format
                .tags
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("major_brand"))?
                .1
                .trim(),
        )
    }

    /// Whether the file's picture has its alpha plane as a second video stream: a
    /// picture stream, not a cover, in a gray pixel format and the first one's size.
    pub fn has_alpha_stream(&self) -> bool {
        let mut pictures = self
            .streams
            .iter()
            .filter(|stream| stream.is("video") && stream.disposition.attached_pic == 0);
        let (Some(colour), Some(alpha)) = (pictures.next(), pictures.next()) else {
            return false;
        };
        alpha
            .pix_fmt
            .as_deref()
            .is_some_and(|format| format.starts_with("gray"))
            && alpha.width == colour.width
            && alpha.height == colour.height
    }
}

/// Runs `ffprobe` on the file at `path`. `None` when it is not a file `ffprobe` reads: it
/// exits with 1, its error exit, or exits with 0 and prints no report. A missing program
/// is a permanent failure; one that takes over a minute, is killed by a signal or exits
/// with any other code, a retry.
pub async fn ffprobe(path: &Path) -> Result<Option<Report>, Failure> {
    ffprobe_with(FFPROBE, path).await
}

async fn ffprobe_with(program: &str, path: &Path) -> Result<Option<Report>, Failure> {
    let mut command = Command::new(program);
    command
        .args(["-v", "error", "-print_format", "json", "-show_format"])
        .args(["-show_streams", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = match tokio::time::timeout(TIMEOUT, command.output()).await {
        Err(_) => return Err(Failure::retry(format!("{program} ran over {TIMEOUT:?}"))),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(Failure::permanent(format!(
                "{program} is not installed, or not on the PATH"
            )));
        }
        Ok(Err(error)) => return Err(Failure::retry(format!("{program} did not run: {error}"))),
        Ok(Ok(output)) => output,
    };
    match output.status.code() {
        Some(0) => Ok(serde_json::from_slice(&output.stdout).ok()),
        // ffprobe's error exit: it could not read the file.
        Some(1) => Ok(None),
        // Killed by a signal, or a broken install: no judgement of the file.
        _ => Err(Failure::retry(format!(
            "{program} ended with {}",
            output.status
        ))),
    }
}

/// What a file's streams say of what it is: with the report, what
/// [`formats::judge`] reads, after the probe's correction of an
/// animated WebP.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// `None` when the file has no video or audio stream: such a file is neither in the
    /// set nor convertible, and a version that is not judged keeps the commit's guess.
    pub kind: Option<Kind>,
    /// `None` when the format is not one the probe knows: the committed one stays.
    pub media_type: Option<&'static str>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
}

/// Reads the kind, media type, size and duration from `report`.
pub fn facts(report: &Report) -> Facts {
    let video = report
        .streams
        .iter()
        .find(|stream| stream.is("video") && stream.disposition.attached_pic == 0);
    let has_audio = report.streams.iter().any(|stream| stream.is("audio"));
    let kind = match video {
        Some(stream) => video_kind(report, stream),
        None if has_audio => Kind::Audio,
        None => return Facts::default(),
    };
    let positive = |size: Option<i64>| {
        size.and_then(|size| u32::try_from(size).ok())
            .filter(|&n| n > 0)
    };
    let duration_ms = report
        .format
        .duration
        .as_deref()
        .and_then(|seconds| seconds.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .map(|seconds| (seconds * 1000.0).round() as u64);
    let mut width = video.and_then(|stream| positive(stream.width));
    let mut height = video.and_then(|stream| positive(stream.height));
    if let (Some(stream), Some(w), Some(h)) = (video, width, height)
        && matches!(kind, Kind::Video | Kind::Animation)
    {
        // Only a video's pixel shape is shown: players and `image` ignore a GIF's.
        let shown = displayed(stream, w, h, kind == Kind::Video);
        (width, height) = (Some(shown.0), Some(shown.1));
    }
    Facts {
        kind: Some(kind),
        media_type: media_type(report, kind),
        width,
        height,
        duration_ms: if kind == Kind::Image {
            None
        } else {
            duration_ms
        },
    }
}

/// The kind of a file whose first picture stream is `stream`.
fn video_kind(report: &Report, stream: &Stream) -> Kind {
    let format = report.format.format_name.as_deref().unwrap_or_default();
    if let Some((kind, _)) = by_brand(report) {
        return kind;
    }
    if format == "ico" {
        return Kind::Image;
    }
    let codec = stream.codec_name.as_deref().unwrap_or_default();
    let frames = stream.frames();
    let more_than_one = frames.is_some_and(|frames| frames > 1);
    if (format == "gif" && more_than_one)
        || (codec == "webp" && more_than_one)
        // ffprobe's apng demuxer is used only for an animated PNG, and gives no count;
        // its jpegxl_anim demuxer only for an animated JPEG XL.
        || codec == "apng"
        || format == "jpegxl_anim"
    {
        Kind::Animation
    } else if format == "image2"
        || format.ends_with("_pipe")
        || matches!(format, "gif" | "apng" | "webp")
    {
        Kind::Image
    } else {
        Kind::Video
    }
}

/// What an ISO base media file's `major_brand` says it is, for the images and image
/// sequences that share the MP4 demuxer.
pub(crate) fn by_brand(report: &Report) -> Option<(Kind, &'static str)> {
    Some(match report.major_brand()? {
        "avif" => (Kind::Image, "image/avif"),
        "avis" => (Kind::Animation, "image/avif"),
        "heic" | "heix" | "heim" | "heis" => (Kind::Image, "image/heic"),
        "mif1" => (Kind::Image, "image/heif"),
        "msf1" | "hevc" => (Kind::Animation, "image/heif-sequence"),
        _ => return None,
    })
}

fn media_type(report: &Report, kind: Kind) -> Option<&'static str> {
    let format = report.format.format_name.as_deref().unwrap_or_default();
    let has = |name: &str| format.split(',').any(|part| part == name);
    if let Some((_, media_type)) = by_brand(report) {
        return Some(media_type);
    }
    if format == "ico" {
        return Some("image/vnd.microsoft.icon");
    }
    if has("mov") || has("mp4") {
        return Some(if kind == Kind::Audio {
            "audio/mp4"
        } else {
            "video/mp4"
        });
    }
    if has("matroska") || has("webm") {
        let web = report
            .streams
            .iter()
            .filter(|stream| stream.is("video") || stream.is("audio"))
            .all(|stream| {
                matches!(
                    stream.codec_name.as_deref(),
                    Some("vp8" | "vp9" | "av1" | "opus" | "vorbis")
                )
            });
        return Some(if web {
            "video/webm"
        } else {
            "video/x-matroska"
        });
    }
    Some(match format {
        "png_pipe" => "image/png",
        "jpeg_pipe" => "image/jpeg",
        "webp_pipe" | "webp" => "image/webp",
        "gif" => "image/gif",
        "apng" => "image/apng",
        "bmp_pipe" => "image/bmp",
        "tiff_pipe" => "image/tiff",
        "ogg" if kind == Kind::Video => "video/ogg",
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        _ => return None,
    })
}

/// What a file's tags say of its title, artist and date.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub date: Option<i64>,
}

/// Reads the title, artist and date from the format's tags, then the first audio
/// stream's. A date without a time is midnight in `zone`.
pub fn tags<'a>(report: &'a Report, zone: &TimeZone) -> Tags {
    let audio = report.streams.iter().find(|stream| stream.is("audio"));
    let find = |key: &str| {
        let in_tags = |tags: &'a HashMap<String, String>| -> Option<&'a str> {
            tags.iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .map(|(_, value)| value.trim())
                .filter(|value| !value.is_empty())
        };
        in_tags(&report.format.tags).or_else(|| audio.and_then(|stream| in_tags(&stream.tags)))
    };
    Tags {
        title: find("title").map(str::to_owned),
        artist: find("artist").map(str::to_owned),
        date: content_date(&find, zone),
    }
}

/// The time the content was made: QuickTime's creation date, then a `date` that holds
/// a moment, then `creation_time` (when the file was muxed), then a `date` that is a
/// year or a day.
fn content_date<'a>(find: &impl Fn(&str) -> Option<&'a str>, zone: &TimeZone) -> Option<i64> {
    let moment = |key: &str| find(key).and_then(parse_moment);
    moment("com.apple.quicktime.creationdate")
        .or_else(|| moment("date"))
        .or_else(|| moment("creation_time"))
        .or_else(|| find("date").and_then(|text| parse_date(text, zone)))
}

/// An RFC 3339 moment, or ISO 8601 with a `+hhmm` offset as Apple writes it, as
/// milliseconds since the epoch.
fn parse_moment(text: &str) -> Option<i64> {
    if let Ok(moment) = text.parse::<jiff::Timestamp>() {
        return Some(moment.as_millisecond());
    }
    jiff::fmt::strtime::parse("%Y-%m-%dT%H:%M:%S%z", text)
        .ok()?
        .to_timestamp()
        .ok()
        .map(|moment| moment.as_millisecond())
}

/// `YYYY`, `YYYY-MM-DD` or an RFC 3339 moment, as milliseconds since the epoch; a date
/// without a time is midnight in `zone`.
fn parse_date(text: &str, zone: &TimeZone) -> Option<i64> {
    let day = if text.len() == 4 && text.bytes().all(|byte| byte.is_ascii_digit()) {
        jiff::civil::Date::new(text.parse().ok()?, 1, 1).ok()
    } else if text.len() == 10 {
        // Not for a longer text: the parser would take the day of a whole moment.
        text.parse::<jiff::civil::Date>().ok()
    } else {
        None
    };
    match day {
        Some(day) => Some(zone.to_timestamp(day.at(0, 0, 0, 0)).ok()?.as_millisecond()),
        None => parse_moment(text),
    }
}

/// The file's EXIF, if it has any.
pub fn read_exif(path: &Path) -> Option<exif::Exif> {
    let file = File::open(path).ok()?;
    exif::Reader::new()
        .read_from_container(&mut BufReader::new(file))
        .ok()
}

/// When the photo was taken: `DateTimeOriginal`, else `DateTimeDigitized`, with the
/// offset the file gives when it gives one, else read in `zone`.
pub fn exif_date(exif: &exif::Exif, zone: &TimeZone) -> Option<i64> {
    let ascii = |tag| match &exif.get_field(tag, exif::In::PRIMARY)?.value {
        exif::Value::Ascii(values) => values.first().cloned(),
        _ => None,
    };
    // The first that is there and parses.
    let (mut parsed, offset) = [
        (exif::Tag::DateTimeOriginal, exif::Tag::OffsetTimeOriginal),
        (exif::Tag::DateTimeDigitized, exif::Tag::OffsetTimeDigitized),
    ]
    .into_iter()
    .find_map(|(taken, offset)| {
        let parsed = exif::DateTime::from_ascii(&ascii(taken)?).ok()?;
        Some((parsed, ascii(offset)))
    })?;
    if let Some(offset) = offset {
        // A bad offset is as good as none.
        let _ = parsed.parse_offset(&offset);
    }
    let clock = jiff::civil::DateTime::new(
        i16::try_from(parsed.year).ok()?,
        i8::try_from(parsed.month).ok()?,
        i8::try_from(parsed.day).ok()?,
        i8::try_from(parsed.hour).ok()?,
        i8::try_from(parsed.minute).ok()?,
        i8::try_from(parsed.second).ok()?,
        0,
    )
    .ok()?;
    let moment = match parsed.offset {
        Some(minutes) => Offset::from_seconds(i32::from(minutes) * 60)
            .ok()?
            .to_timestamp(clock)
            .ok()?,
        None => zone.to_timestamp(clock).ok()?,
    };
    Some(moment.as_millisecond())
}

/// The photo's orientation, 1 to 8.
pub fn exif_orientation(exif: &exif::Exif) -> Option<u32> {
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
        .value
        .get_uint(0)
}

/// Whether the photo is shown turned a quarter, so its width and height trade places.
pub fn swaps_axes(orientation: u32) -> bool {
    (5..=8).contains(&orientation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(value: serde_json::Value) -> Report {
        serde_json::from_value(value).unwrap()
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    fn picture(codec: &str, frames: Option<&str>) -> serde_json::Value {
        json!({"codec_type": "video", "codec_name": codec, "width": 64, "height": 48,
               "nb_frames": frames, "disposition": {"attached_pic": 0}})
    }

    #[test]
    fn a_still_picture_is_an_image_with_a_size_and_no_duration() {
        let png = facts(&report(json!({
            "streams": [picture("png", None)],
            "format": {"format_name": "png_pipe"},
        })));
        assert_eq!(
            png,
            Facts {
                kind: Some(Kind::Image),
                media_type: Some("image/png"),
                width: Some(64),
                height: Some(48),
                duration_ms: None,
            }
        );
        let one_frame_gif = facts(&report(json!({
            "streams": [picture("gif", Some("1"))],
            "format": {"format_name": "gif", "duration": "0.040000"},
        })));
        assert_eq!(one_frame_gif.kind, Some(Kind::Image));
        assert_eq!(one_frame_gif.media_type, Some("image/gif"));
        assert_eq!(one_frame_gif.duration_ms, None);
    }

    #[test]
    fn a_gif_with_frames_and_an_apng_are_animations() {
        let gif = facts(&report(json!({
            "streams": [picture("gif", Some("3"))],
            "format": {"format_name": "gif", "duration": "0.600000"},
        })));
        assert_eq!(gif.kind, Some(Kind::Animation));
        assert_eq!(gif.media_type, Some("image/gif"));
        assert_eq!(gif.duration_ms, Some(600));
        // ffprobe gives an animated PNG no frame count and no duration.
        let apng = facts(&report(json!({
            "streams": [picture("apng", None)],
            "format": {"format_name": "apng"},
        })));
        assert_eq!(apng.kind, Some(Kind::Animation));
        assert_eq!(apng.media_type, Some("image/apng"));
        assert_eq!(apng.duration_ms, None);
        let webp = facts(&report(json!({
            "streams": [picture("webp", Some("4"))],
            "format": {"format_name": "webp_pipe"},
        })));
        assert_eq!(webp.kind, Some(Kind::Animation));
    }

    #[test]
    fn an_animated_jpeg_xl_is_an_animation_and_judged_convertible() {
        let report = report(json!({
            "streams": [picture("jpegxl_anim", None)],
            "format": {"format_name": "jpegxl_anim", "duration": "0.300000"},
        }));
        let facts = facts(&report);
        assert_eq!(facts.kind, Some(Kind::Animation));
        assert_eq!(
            formats::judge(&report, &facts),
            formats::Judgement::Convertible
        );
        let still = facts_of(json!({
            "streams": [picture("jpegxl", None)],
            "format": {"format_name": "jpegxl_pipe"},
        }));
        assert_eq!(still.kind, Some(Kind::Image));
    }

    fn facts_of(value: serde_json::Value) -> Facts {
        facts(&report(value))
    }

    #[test]
    fn a_video_has_a_size_and_a_duration_and_a_cover_is_not_a_video() {
        let mp4 = facts(&report(json!({
            "streams": [picture("h264", Some("5")), {"codec_type": "audio", "codec_name": "aac"}],
            "format": {"format_name": "mov,mp4,m4a,3gp,3g2,mj2", "duration": "1.0005"},
        })));
        assert_eq!(
            mp4,
            Facts {
                kind: Some(Kind::Video),
                media_type: Some("video/mp4"),
                width: Some(64),
                height: Some(48),
                duration_ms: Some(1001),
            }
        );
        let mut cover = picture("mjpeg", None);
        cover["disposition"]["attached_pic"] = json!(1);
        let mp3 = facts(&report(json!({
            "streams": [{"codec_type": "audio", "codec_name": "mp3"}, cover],
            "format": {"format_name": "mp3", "duration": "2.5"},
        })));
        assert_eq!(
            mp3,
            Facts {
                kind: Some(Kind::Audio),
                media_type: Some("audio/mpeg"),
                width: None,
                height: None,
                duration_ms: Some(2500),
            }
        );
    }

    #[test]
    fn the_media_type_follows_the_format_and_the_codecs() {
        let of = |format: &str, codecs: &[&str]| {
            let streams: Vec<_> = codecs
                .iter()
                .map(|codec| {
                    let kind = if matches!(*codec, "opus" | "vorbis" | "aac") {
                        "audio"
                    } else {
                        "video"
                    };
                    json!({"codec_type": kind, "codec_name": codec})
                })
                .collect();
            let report = report(json!({"streams": streams, "format": {"format_name": format}}));
            facts(&report).media_type
        };
        assert_eq!(of("matroska,webm", &["vp9", "opus"]), Some("video/webm"));
        assert_eq!(
            of("matroska,webm", &["h264", "aac"]),
            Some("video/x-matroska")
        );
        assert_eq!(of("ogg", &["vorbis"]), Some("audio/ogg"));
        assert_eq!(of("mov,mp4,m4a,3gp,3g2,mj2", &["aac"]), Some("audio/mp4"));
        assert_eq!(of("avi", &["mpeg4"]), None);
    }

    #[test]
    fn images_in_the_mp4_container_and_icons_are_images_by_their_brand() {
        let of = |brand: &str, codec: &str| {
            facts(&report(json!({
                "streams": [picture(codec, Some("1"))],
                "format": {"format_name": "mov,mp4,m4a,3gp,3g2,mj2",
                           "tags": {"major_brand": brand}},
            })))
        };
        let avif = of("avif", "av1");
        assert_eq!(
            (avif.kind, avif.media_type, avif.duration_ms),
            (Some(Kind::Image), Some("image/avif"), None)
        );
        let avis = of("avis", "av1");
        assert_eq!(
            (avis.kind, avis.media_type),
            (Some(Kind::Animation), Some("image/avif"))
        );
        for brand in ["heic", "heix", "heim", "heis"] {
            let heic = of(brand, "hevc");
            assert_eq!(
                (heic.kind, heic.media_type),
                (Some(Kind::Image), Some("image/heic"))
            );
        }
        let mif1 = of("mif1", "hevc");
        assert_eq!(
            (mif1.kind, mif1.media_type),
            (Some(Kind::Image), Some("image/heif"))
        );
        for brand in ["msf1", "hevc"] {
            let sequence = of(brand, "hevc");
            assert_eq!(
                (sequence.kind, sequence.media_type),
                (Some(Kind::Animation), Some("image/heif-sequence"))
            );
        }
        // An ordinary MP4 is still a video.
        let mp4 = of("isom", "h264");
        assert_eq!(
            (mp4.kind, mp4.media_type),
            (Some(Kind::Video), Some("video/mp4"))
        );
        let ico = facts(&report(json!({
            "streams": [picture("bmp", None)],
            "format": {"format_name": "ico"},
        })));
        assert_eq!(
            (ico.kind, ico.media_type, ico.duration_ms),
            (Some(Kind::Image), Some("image/vnd.microsoft.icon"), None)
        );
    }

    #[test]
    fn an_ogg_with_a_picture_is_a_video_ogg() {
        let theora = facts(&report(json!({
            "streams": [picture("theora", None)],
            "format": {"format_name": "ogg", "duration": "1"},
        })));
        assert_eq!(
            (theora.kind, theora.media_type),
            (Some(Kind::Video), Some("video/ogg"))
        );
    }

    #[test]
    fn a_webp_is_animated_when_its_header_says_so_and_its_canvas_is_the_size() {
        let mut head = b"RIFF\x00\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00".to_vec();
        head.extend([0x12, 0, 0, 0, 0x3f, 0, 0, 0x2f, 0, 0]);
        assert_eq!(head.len(), 30);
        assert_eq!(webp_canvas(&head), Some((64, 48)));
        // Without the animation flag, or not VP8X, or too short: not animated.
        head[20] = 0x10;
        assert_eq!(webp_canvas(&head), None);
        head[20] = 0x12;
        head[15] = b'L';
        assert_eq!(webp_canvas(&head), None);
        assert_eq!(webp_canvas(b"RIFF"), None);
    }

    #[test]
    fn a_file_with_no_picture_or_sound_tells_nothing() {
        assert_eq!(
            facts(&report(json!({
                "streams": [{"codec_type": "subtitle"}],
                "format": {"format_name": "srt"},
            }))),
            Facts::default()
        );
        assert_eq!(facts(&report(json!({}))), Facts::default());
    }

    #[test]
    fn tags_are_read_from_the_format_then_the_audio_stream_ignoring_case() {
        let ogg = report(json!({
            "streams": [{"codec_type": "audio", "codec_name": "vorbis",
                         "tags": {"TITLE": " Song ", "artist": "Band", "DATE": "2019"}}],
            "format": {"format_name": "ogg", "tags": {"Title": "Format title"}},
        }));
        // 2019-01-01 00:00 in Berlin is the evening before in UTC.
        assert_eq!(
            tags(&ogg, &zone("Europe/Berlin")),
            Tags {
                title: Some("Format title".into()),
                artist: Some("Band".into()),
                date: Some(1_546_297_200_000),
            }
        );
        assert_eq!(tags(&ogg, &TimeZone::UTC).date, Some(1_546_300_800_000));
    }

    #[test]
    fn blank_tags_are_no_title_or_artist() {
        let blank = report(json!({
            "streams": [{"codec_type": "audio", "tags": {"title": "\u{2003}", "artist": " "}}],
            "format": {"format_name": "ogg", "tags": {"title": "   ", "artist": ""}},
        }));
        assert_eq!(tags(&blank, &TimeZone::UTC), Tags::default());
    }

    fn turned(kind_format: (&str, &str), extra: serde_json::Value) -> Facts {
        let mut stream = picture(kind_format.0, Some("5"));
        for (key, value) in extra.as_object().unwrap() {
            stream[key] = value.clone();
        }
        facts(&report(json!({
            "streams": [stream],
            "format": {"format_name": kind_format.1},
        })))
    }

    fn matrix(rotation: f64) -> serde_json::Value {
        json!({"side_data_list": [{"side_data_type": "Display Matrix", "rotation": rotation}]})
    }

    #[test]
    fn a_video_turned_a_quarter_trades_its_width_and_height() {
        let mp4 = ("h264", "mov,mp4,m4a,3gp,3g2,mj2");
        for (degrees, swapped) in [
            (90.0, true),
            (-90.0, true),
            (270.0, true),
            (-270.0, true),
            (89.6, true),
            (180.0, false),
            (0.0, false),
        ] {
            let found = turned(mp4, matrix(degrees));
            let size = (found.width, found.height);
            assert_eq!(
                size,
                if swapped {
                    (Some(48), Some(64))
                } else {
                    (Some(64), Some(48))
                },
                "{degrees}"
            );
        }
        // The older tag, when there is no display matrix.
        let found = turned(mp4, json!({"tags": {"rotate": "90"}}));
        assert_eq!((found.width, found.height), (Some(48), Some(64)));
        // An animation is turned too.
        let found = turned(("gif", "gif"), matrix(90.0));
        assert_eq!(found.kind, Some(Kind::Animation));
        assert_eq!((found.width, found.height), (Some(48), Some(64)));
    }

    #[test]
    fn a_pixel_shape_stretches_the_width_before_any_turn() {
        let mp4 = ("h264", "mov,mp4,m4a,3gp,3g2,mj2");
        let shown = |ratio: &str, turn: serde_json::Value| {
            let mut stream = json!({"width": 720, "height": 480, "sample_aspect_ratio": ratio});
            for (key, value) in turn.as_object().unwrap() {
                stream[key] = value.clone();
            }
            let found = turned(mp4, stream);
            (found.width, found.height)
        };
        assert_eq!(shown("32:27", json!({})), (Some(853), Some(480)));
        assert_eq!(shown("32:27", matrix(90.0)), (Some(480), Some(853)));
        for square in ["1:1", "0:1", "0:0", "nonsense", "16:0"] {
            assert_eq!(shown(square, json!({})), (Some(720), Some(480)), "{square}");
        }
    }

    #[test]
    fn an_animation_is_turned_but_not_stretched() {
        let found = turned(
            ("gif", "gif"),
            json!({"sample_aspect_ratio": "2:1", "side_data_list": [
                {"side_data_type": "Display Matrix", "rotation": 90}]}),
        );
        assert_eq!(found.kind, Some(Kind::Animation));
        assert_eq!((found.width, found.height), (Some(48), Some(64)));
        let found = turned(("gif", "gif"), json!({"sample_aspect_ratio": "2:1"}));
        assert_eq!((found.width, found.height), (Some(64), Some(48)));
    }

    #[test]
    fn the_alpha_plane_is_a_second_gray_picture_stream_of_the_first_ones_size() {
        let alpha = |extra: serde_json::Value| {
            let mut stream = json!({"codec_type": "video", "codec_name": "av1", "width": 64,
                                    "height": 48, "pix_fmt": "gray"});
            for (key, value) in extra.as_object().unwrap() {
                stream[key] = value.clone();
            }
            let colour = json!({"codec_type": "video", "codec_name": "av1", "width": 64,
                                "height": 48, "pix_fmt": "yuv420p"});
            report(json!({"streams": [colour, stream]})).has_alpha_stream()
        };
        assert!(alpha(json!({})));
        assert!(alpha(json!({"pix_fmt": "gray10le"})));
        assert!(!alpha(json!({"disposition": {"attached_pic": 1}})));
        assert!(!alpha(json!({"pix_fmt": "yuv420p"})));
        assert!(!alpha(json!({"width": 32})));
        assert!(!alpha(json!({"height": 24})));
        let single = report(json!({"streams": [picture("av1", None)]}));
        assert!(!single.has_alpha_stream());
    }

    #[test]
    fn an_image_keeps_its_size_whatever_the_report_says() {
        let found = turned(("mjpeg", "jpeg_pipe"), {
            let mut extra = matrix(90.0);
            extra["sample_aspect_ratio"] = json!("2:1");
            extra
        });
        assert_eq!(found.kind, Some(Kind::Image));
        assert_eq!((found.width, found.height), (Some(64), Some(48)));
    }

    fn dated(tags: serde_json::Value) -> Option<i64> {
        tags_of(tags).date
    }

    fn tags_of(tags: serde_json::Value) -> Tags {
        super::tags(
            &report(json!({"format": {"tags": tags}, "streams": []})),
            &TimeZone::UTC,
        )
    }

    #[test]
    fn a_content_date_prefers_the_time_it_was_shot_over_the_time_it_was_muxed() {
        let shot = 1_685_606_400_000; // 2023-06-01T08:00:00Z
        let muxed = "2024-01-01T00:00:00Z";
        let apple = "2023-06-01T10:00:00+0200";
        let keys = [
            ("com.apple.quicktime.creationdate", apple),
            ("date", "2022-03-04T05:06:07Z"),
            ("creation_time", muxed),
        ];
        // Apple's key beats each of the others.
        assert_eq!(
            dated(json!({keys[0].0: apple, keys[1].0: keys[1].1})),
            Some(shot)
        );
        // A negative offset: 02:00 at -0600 is 08:00 UTC.
        assert_eq!(
            dated(json!({keys[0].0: "2023-06-01T02:00:00-0600", "date": keys[1].1})),
            Some(shot)
        );
        assert_eq!(
            dated(json!({keys[0].0: apple, keys[2].0: muxed})),
            Some(shot)
        );
        // A `date` with a time beats creation_time.
        assert_eq!(
            dated(json!({keys[1].0: keys[1].1, keys[2].0: muxed})),
            Some(1_646_370_367_000)
        );
        // creation_time beats a `date` that is a year or a day.
        assert_eq!(
            dated(json!({"creation_time": muxed, "date": "2023-06-01"})),
            Some(1_704_067_200_000)
        );
        assert_eq!(
            dated(json!({"date": "2023-06-01"})),
            Some(1_685_577_600_000)
        );
        assert_eq!(
            dated(json!({apple_key(): "garbage", "creation_time": muxed})),
            Some(1_704_067_200_000)
        );
    }

    fn apple_key() -> &'static str {
        "com.apple.quicktime.creationdate"
    }

    #[test]
    fn a_date_is_a_year_a_day_or_a_moment() {
        let utc = TimeZone::UTC;
        assert_eq!(parse_date("2019", &utc), Some(1_546_300_800_000));
        assert_eq!(parse_date("2019-01-01", &utc), Some(1_546_300_800_000));
        assert_eq!(
            parse_date("2020-05-01T10:00:00.000000Z", &utc),
            Some(1_588_327_200_000)
        );
        // A moment with an offset ignores the zone.
        assert_eq!(
            parse_date("2020-05-01T12:00:00+02:00", &zone("Asia/Tokyo")),
            Some(1_588_327_200_000)
        );
        for bad in ["", "soon", "19", "2019-13-01", "20190"] {
            assert_eq!(parse_date(bad, &utc), None, "{bad:?}");
        }
        let creation = report(json!({
            "format": {"tags": {"creation_time": "2020-05-01T10:00:00Z", "date": "2019"}},
            "streams": [],
        }));
        assert_eq!(tags(&creation, &utc).date, Some(1_588_327_200_000));
    }

    /// An EXIF block, as a Reader reads it from a bare TIFF.
    fn exif_with(fields: Vec<(exif::Tag, exif::Value)>) -> exif::Exif {
        let fields: Vec<_> = fields
            .into_iter()
            .map(|(tag, value)| exif::Field {
                tag,
                ifd_num: exif::In::PRIMARY,
                value,
            })
            .collect();
        let mut writer = exif::experimental::Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut tiff = std::io::Cursor::new(Vec::new());
        writer.write(&mut tiff, false).unwrap();
        exif::Reader::new().read_raw(tiff.into_inner()).unwrap()
    }

    fn ascii(text: &str) -> exif::Value {
        exif::Value::Ascii(vec![text.as_bytes().to_vec()])
    }

    #[test]
    fn a_zoneless_exif_date_is_read_in_the_zone_and_an_offset_wins() {
        let zoneless = exif_with(vec![(
            exif::Tag::DateTimeOriginal,
            ascii("2021:06:15 12:00:00"),
        )]);
        // Summer time in Berlin is two hours ahead.
        assert_eq!(
            exif_date(&zoneless, &zone("Europe/Berlin")),
            Some(1_623_751_200_000)
        );
        assert_eq!(
            exif_date(&zoneless, &TimeZone::UTC),
            Some(1_623_758_400_000)
        );
        let offset = exif_with(vec![
            (exif::Tag::DateTimeOriginal, ascii("2021:06:15 12:00:00")),
            (exif::Tag::OffsetTimeOriginal, ascii("-05:00")),
        ]);
        assert_eq!(
            exif_date(&offset, &zone("Europe/Berlin")),
            Some(1_623_776_400_000)
        );
        let digitized = exif_with(vec![(
            exif::Tag::DateTimeDigitized,
            ascii("2021:06:15 12:00:00"),
        )]);
        assert_eq!(
            exif_date(&digitized, &TimeZone::UTC),
            Some(1_623_758_400_000)
        );
        // A date that does not parse is passed over for the next.
        let fallback = exif_with(vec![
            (exif::Tag::DateTimeOriginal, ascii("garbage, not a date!")),
            (exif::Tag::DateTimeDigitized, ascii("2021:06:15 12:00:00")),
        ]);
        assert_eq!(
            exif_date(&fallback, &TimeZone::UTC),
            Some(1_623_758_400_000)
        );
        let blank = exif_with(vec![(
            exif::Tag::DateTimeOriginal,
            ascii("    :  :     :  :  "),
        )]);
        assert_eq!(exif_date(&blank, &TimeZone::UTC), None);
    }

    #[test]
    fn orientations_five_to_eight_swap_the_width_and_height() {
        for orientation in 1..=8 {
            assert_eq!(swaps_axes(orientation), orientation >= 5, "{orientation}");
        }
        assert!(!swaps_axes(0));
        assert!(!swaps_axes(9));
        let turned = exif_with(vec![(exif::Tag::Orientation, exif::Value::Short(vec![6]))]);
        assert_eq!(exif_orientation(&turned), Some(6));
        let undated = exif_with(vec![(
            exif::Tag::DateTimeOriginal,
            ascii("2021:06:15 12:00:00"),
        )]);
        assert_eq!(exif_orientation(&undated), None);
    }

    /// A program at a path in `scratch` that runs `script` with `sh`.
    fn scripted(scratch: &crate::scratch::Scratch, name: &str, script: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = scratch.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn only_ffprobes_error_exit_says_a_file_is_not_media() {
        let scratch = crate::scratch::Scratch::new();
        let refuses = scripted(&scratch, "refuses", "exit 1");
        assert!(
            ffprobe_with(&refuses, Path::new("/dev/null"))
                .await
                .unwrap()
                .is_none()
        );
        let garbled = scripted(&scratch, "garbled", "echo not json");
        assert!(
            ffprobe_with(&garbled, Path::new("/dev/null"))
                .await
                .unwrap()
                .is_none()
        );
        for (name, script, says) in [
            ("broken", "exit 127", "127"),
            ("killed", "kill -9 $$", "signal"),
        ] {
            let program = scripted(&scratch, name, script);
            let failure = ffprobe_with(&program, Path::new("/dev/null"))
                .await
                .unwrap_err();
            assert!(!failure.is_permanent(), "{name}: {failure}");
            assert!(failure.to_string().contains(says), "{name}: {failure}");
        }
    }

    #[tokio::test]
    async fn a_missing_ffprobe_fails_the_job_for_good_and_says_so() {
        let failure = ffprobe_with("hoard-no-such-program", Path::new("/dev/null"))
            .await
            .unwrap_err();
        assert!(failure.is_permanent(), "{failure}");
        assert!(failure.to_string().contains("not installed"), "{failure}");
    }

    #[tokio::test]
    async fn a_file_ffprobe_cannot_read_is_not_media() {
        let scratch = crate::scratch::Scratch::new();
        let path = scratch.path().join("noise");
        std::fs::write(
            &path,
            (0..4000u32)
                .map(|n| (n * 7919 % 251) as u8)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(ffprobe(&path).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_version_with_no_local_file_refuses_its_item_as_not_convertible_and_says_so() {
        use crate::blobs::{BlobId, BlobStore, Stored};
        use crate::db::{self, Database};
        use crate::events::{Events, Next};
        use crate::items::{NewItem, NewVersion};
        use crate::thumbnails::Thumbnails;
        use hoard_api::ServerEvent;

        let scratch = crate::scratch::Scratch::new();
        let database = Database::open(&scratch.path().join(db::FILE)).unwrap();
        let hub = Events::new();
        // Its blob has a row but no file in the store.
        let item = database
            .write(|tx| {
                let item = items::create(
                    tx,
                    &NewItem {
                        pages: vec![NewVersion {
                            blob: Stored {
                                id: BlobId::of(b"never stored"),
                                size: 12,
                            },
                            file_name: None,
                            media_type: None,
                            kind: Kind::Image,
                        }],
                        attachments: vec![],
                    },
                    1,
                )
                .unwrap();
                tx.execute(
                    "UPDATE items SET sensitive = 1 WHERE id = ?1",
                    [item.as_bytes().as_slice()],
                )?;
                Ok::<_, db::Error>(item)
            })
            .await
            .unwrap();
        let mut subscription = hub.subscribe(None);
        let (context, _events, _stop) = jobs::Context::for_test(
            database.clone(),
            BlobStore::open(scratch.path()).unwrap(),
            Thumbnails::open(scratch.path()).unwrap(),
            hub.clone(),
        );
        Probe {
            item,
            time_zone: None,
            device: Some(4),
        }
        .run(context)
        .await
        .unwrap();

        let (left, reason): (i64, Option<String>) = database
            .read(move |connection| {
                let left =
                    connection.query_row("SELECT count(*) FROM items", [], |row| row.get(0))?;
                let reason = connection
                    .query_row(
                        "SELECT reason FROM refused_items WHERE item_id = ?1",
                        [item.as_bytes().as_slice()],
                        |row| row.get(0),
                    )
                    .ok();
                Ok::<_, db::Error>((left, reason))
            })
            .await
            .unwrap();
        assert_eq!((left, reason.as_deref()), (0, Some("not_convertible")));
        let Some(Next::Event(published)) = subscription.next().await else {
            panic!("no event");
        };
        assert!(published.hidden);
        assert_eq!(
            published.event,
            ServerEvent::ItemRefused {
                item,
                reason: RefusalReason::NotConvertible,
                device: Some(4),
            }
        );
    }
}
