//! The `probe` job: reads each file of a committed item with `ffprobe`, and a photo's
//! EXIF in this process, and writes what they say into the library
//! (docs/design/server.md#derivatives).
//!
//! For a processing item it first judges each page's default version against the set
//! ([`crate::formats`]): a page whose file is neither in it nor convertible, or that it
//! cannot read, is refused by itself, deleted with the blobs nothing else names and
//! announced; the item is refused when no page is left, and when the probe itself fails for
//! good and no page is pending. For the pages left the probe sets a version's kind, media
//! type, width, height and duration, overriding what the commit guessed, and fills the item's content date, title, description, artist
//! and rating where they are empty, from the first of those pages' default version: a picture's,
//! an animation's or a video's from what [`crate::embedded`] reads, else from ffprobe's tags. A sound's album tag
//! fills its album too. A new sound's embedded cover becomes the item's `cover`
//! attachment, and a new file's keywords tag it with the tags the library has. It
//! never touches the item's changed date or changed by: a probe is the library's own
//! work, not an edit. It marks each judged default version outside the set as
//! convertible, and the write that ends it enqueues a `convert` for each such page, or
//! the item's `thumbnails` when there is none. A page added to an item that exists has a
//! probe of its own, which judges it the same way and fills nothing of the item. It can run
//! again to the same result.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Output, Stdio};
use std::time::Duration;

use hoard_api::{AttachmentRole, ItemId, Kind};
use jiff::tz::{Offset, TimeZone};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::accounts::now;
use crate::blobs::{Pin, Stored};
use crate::convert;
use crate::embedded::{self, Embedded};
use crate::events::{ItemsChange, Notice};
use crate::fields;
use crate::formats::{self, Judgement};
use crate::items::refuse::{RefusalReason, refuse_chain};
use crate::items::{self, Actor};
use crate::jobs::{self, Context, Failure, Job, Outcome};
use crate::purge;
use crate::tags;
use crate::thumbnails::MakeThumbnails;

/// The program that reads a file's streams, found on the `PATH`.
const FFPROBE: &str = "ffprobe";

/// How long one `ffprobe` may run before it is killed and tried again later.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The program that takes a sound's cover out, found on the `PATH`, how long it may run,
/// and the most bytes a cover may have.
const FFMPEG: &str = "ffmpeg";
const COVER_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_COVER_BYTES: u64 = 64 << 20;

/// The names of the programs a probe runs, which its job gets from its context. The
/// default is what the `PATH` has; a test names others.
#[derive(Clone, Copy, Debug)]
pub struct Programs {
    pub ffprobe: &'static str,
    pub ffmpeg: &'static str,
}

impl Default for Programs {
    fn default() -> Programs {
        Programs {
            ffprobe: FFPROBE,
            ffmpeg: FFMPEG,
        }
    }
}

/// The job: probe the files of one item. `time_zone` is the IANA name of the zone the
/// uploading client is in, which a zoneless date is read in; UTC without one. `device` is
/// the one that committed the item or added the page, which the notices name.
#[derive(Debug, Serialize, Deserialize)]
pub struct Probe {
    pub item: ItemId,
    #[serde(default)]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub device: Option<i64>,
    /// The page added to an item that exists, pending, which alone it reads and judges,
    /// filling nothing of the item; `None` for the item's own pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<i64>,
}

impl Job for Probe {
    const KIND: &'static str = "probe";
    const CONCURRENCY: usize = 2;

    /// On failing for good, refuses the page `added`, or the pages of its own of an item
    /// still processing, the item too when it has no other: deletes them, keeps their
    /// refusals as not convertible and answers the notices; their files are left to
    /// reconcile. For the pages left: enqueues a `convert` for each whose default version it
    /// found convertible, or else the `thumbnails`, when none is queued or running; then
    /// settles the item.
    fn ended(
        &self,
        tx: &Transaction<'_>,
        outcome: Outcome,
    ) -> Result<Vec<Notice>, crate::db::Error> {
        let mut notices = Vec::new();
        if outcome == Outcome::Failed
            && let Some(refused) =
                refuse_chain(tx, self.item, self.added, RefusalReason::NotConvertible)?
        {
            notices = refused.notices(self.item, self.device);
        }
        // A page to convert first: the write that ends its last `convert` enqueues the
        // thumbnails, made of the conversion.
        if !convert::enqueue_for(tx, self.item, self.device, self.added)?
            && items::ready::awaits_thumbnails(tx, self.item, self.added)?
        {
            jobs::enqueue(
                tx,
                &MakeThumbnails {
                    item: self.item,
                    device: self.device,
                    added: self.added,
                },
            )?;
        }
        notices.extend(items::ready::settle(tx, self.item, self.device)?);
        Ok(notices)
    }

    async fn run(self, context: Context) -> Result<(), Failure> {
        // The commit checked the name; a zone that is gone since is read as UTC.
        let zone = self
            .time_zone
            .as_deref()
            .and_then(|name| TimeZone::get(name).ok())
            .unwrap_or(TimeZone::UTC);
        let (item, added) = (self.item, self.added);
        let Some((found, pages)) = context
            .database()
            .read(move |connection| {
                let Some(mut found) = items::find(connection, item, SEES_ALL)? else {
                    return Ok(None);
                };
                let pages = match added {
                    None => std::mem::take(&mut found.pages),
                    Some(page) => match items::find_page(connection, item, page)? {
                        Some(page) => vec![page],
                        None => return Ok(None),
                    },
                };
                Ok::<_, crate::db::Error>(Some((found, pages)))
            })
            .await?
        else {
            // Deleted since: nothing to probe.
            return Ok(());
        };

        let mut updates = Vec::new();
        let mut meta = Meta::default();
        let mut refused: Vec<(i64, RefusalReason)> = Vec::new();
        // The first failure worth retrying, of a page refused since this is the last attempt.
        let mut failure = None;
        // The sound whose embedded cover is to be the item's, and the cover's stream.
        let mut covered: Option<(PathBuf, usize)> = None;
        let has_cover = found
            .attachments
            .iter()
            .any(|attachment| attachment.role == AttachmentRole::Cover);
        'pages: for (index, page) in pages.iter().enumerate() {
            // The first page not refused, whose file the item's fields and cover come from;
            // an added page gives none.
            let first = index == refused.len() && added.is_none();
            for version in &page.versions {
                if context.is_stopping() {
                    return Err(Failure::stopped());
                }
                // The default versions of a new item and of an added page are judged against
                // the set; a ready item's own pages are never refused.
                let judged = (found.processing || added.is_some()) && version.is_default;
                let Some(path) = context.blobs().local_path(&version.blob) else {
                    if judged {
                        refused.push((page.id, RefusalReason::NotConvertible));
                        continue 'pages;
                    }
                    continue;
                };
                let read = match read_file(context.programs().ffprobe, &path, &zone).await {
                    // Before the last attempt it ends the run: nothing is refused while a
                    // page may yet be read. An added page is alone in its job, whose
                    // failing refuses it.
                    Err(error)
                        if judged
                            && added.is_none()
                            && context.attempt() >= Self::MAX_ATTEMPTS
                            && !error.is_permanent()
                            && !error.is_stopped() =>
                    {
                        tracing::warn!("page {} of item {item} was not read: {error}", page.id);
                        failure.get_or_insert(error);
                        refused.push((page.id, RefusalReason::NotConvertible));
                        continue 'pages;
                    }
                    read => read?,
                };
                let Some(read) = read else {
                    if judged {
                        refused.push((page.id, RefusalReason::NotMedia));
                        continue 'pages;
                    }
                    continue;
                };
                if judged && read.judgement == Judgement::Neither {
                    refused.push((page.id, RefusalReason::NotMedia));
                    continue 'pages;
                }
                let Some(kind) = read.facts.kind else {
                    continue;
                };
                let (mut width, mut height) = (read.facts.width, read.facts.height);
                if kind == Kind::Image && read.turned {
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
                if first && version.is_default {
                    if judged && kind == Kind::Audio && !has_cover {
                        covered = read.cover.map(|stream| (path, stream));
                    }
                    let line = |text| cut(text, fields::MAX_LINE_CHARS);
                    meta = Meta {
                        title: line(read.embedded.title.or(read.tags.title)),
                        description: cut(
                            read.embedded.description.or(read.tags.description),
                            fields::MAX_TEXT_CHARS,
                        ),
                        artist: line(read.embedded.artist.or(read.tags.artist)),
                        album: line(read.tags.album.filter(|_| kind == Kind::Audio)),
                        rating: read.embedded.rating,
                        // A video's container dates it better than its XMP does.
                        content_at: if kind == Kind::Video {
                            read.tags.date.or(read.embedded.date)
                        } else {
                            read.embedded.date.or(read.tags.date)
                        },
                        // Only a new item's file tags it.
                        keywords: if judged {
                            read.embedded.keywords
                        } else {
                            Vec::new()
                        },
                    };
                }
            }
        }

        // The stop may be what ended `ffprobe`.
        if failure.is_some() && context.is_stopping() {
            return Err(Failure::stopped());
        }
        if !refused.is_empty() {
            let none_fine = refused.len() == pages.len();
            // A step, so that a job dropped at the stop deadline still removes the files
            // of the rows it deleted and announces it. It has let go of the store's
            // `Removal` before the cover's `Pin` is taken.
            context
                .step(refuse(context.clone(), item, refused, self.device))
                .await?;
            if none_fine {
                return failure.map_or(Ok(()), Err);
            }
        }

        let cover = match covered {
            Some((path, stream)) => match save_cover(&context, &path, stream).await {
                Ok(cover) => Some(cover),
                Err(error) => {
                    // A cover never refuses its sound, nor is it tried for again.
                    tracing::warn!("item {item} gets no cover: {error}");
                    None
                }
            },
            None => None,
        };

        // The write and its notice are one step, so that a job dropped at the stop
        // deadline still announces a change it has committed. The cover's pin goes with
        // them: it is held until its row is written.
        let (database, events) = (context.database().clone(), context.events().clone());
        let step = async move {
            let (cover, pin) = cover.map_or((None, None), |(cover, pin)| (Some(cover), Some(pin)));
            let changed = database
                .write(move |tx| apply(tx, item, &updates, &meta, cover.as_ref()))
                .await?;
            drop(pin);
            // A processing item is announced once, when it becomes ready, and an added page
            // when it joins.
            if let Some(state) = changed.filter(|state| !state.processing && added.is_none()) {
                events.items_changed(ItemsChange {
                    items: vec![item],
                    many: false,
                    places: state.places(),
                    device: None,
                    hidden: state.sensitive,
                });
            }
            Ok(())
        };
        context.step(step).await
    }
}

/// Refuses `pages` of a processing item, or a pending page of any, each for its reason:
/// deletes them in one write,
/// and the item when none is left, with the `blobs` rows nothing else names, keeping their
/// refusals, then removes those blobs' files and thumbnails, holding the store's `Removal`
/// from before the write until they are gone, and publishes a `page_refused` a page, or
/// `item_refused` alone when the item went, naming `device`. A file that cannot be removed is logged and left to
/// reconcile.
async fn refuse(
    context: Context,
    item: ItemId,
    pages: Vec<(i64, RefusalReason)>,
    device: Option<i64>,
) -> Result<(), Failure> {
    // The gate before the database's writer, never after.
    let removal = context.blobs().removal().await;
    let refused = context
        .database()
        .write(move |tx| items::refuse::refuse_pages(tx, item, &pages))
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
        for notice in refused.notices(item, device) {
            context.events().notice(notice);
        }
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
    /// What a picture, an animation or a video says of itself; nothing for a sound.
    embedded: Embedded,
    /// Whether a picture is shown turned a quarter from the size read.
    turned: bool,
    /// The stream that is a sound's cover.
    cover: Option<usize>,
}

/// The first `max` characters of `text`, trimmed; `None` when nothing is left.
fn cut(text: Option<String>, max: usize) -> Option<String> {
    let text = text?;
    let end = text
        .char_indices()
        .nth(max)
        .map_or(text.len(), |(at, _)| at);
    let left = text[..end].trim();
    (!left.is_empty()).then(|| left.to_owned())
}

/// Reads one file; `None` when `ffprobe` says it is not media.
async fn read_file(program: &str, path: &Path, zone: &TimeZone) -> Result<Option<Read>, Failure> {
    let Some(report) = ffprobe_with(program, path).await? else {
        return Ok(None);
    };
    let mut facts = facts(&report);
    if report.format.format_name.as_deref() == Some("webp_pipe") {
        // ffprobe before 9.0 does not see that a WebP is animated, nor its size.
        if let Some((width, height)) = animated_webp(path).await {
            facts.kind = Some(Kind::Animation);
            (facts.width, facts.height) = (Some(width), Some(height));
        }
    }
    if by_brand(&report).is_some_and(|(kind, _)| kind == Kind::Image)
        && let Some((width, height)) = tile_grid(program, path).await
    {
        // The streams of a HEIF or AVIF made of tiles are its tiles.
        (facts.width, facts.height) = (Some(width), Some(height));
    }
    let judgement = formats::judge(&report, &facts);
    let (mut embedded, mut turned) = (Embedded::default(), false);
    let video = facts.kind == Some(Kind::Video) && report.is_mp4_family();
    if video || matches!(facts.kind, Some(Kind::Image | Kind::Animation)) {
        let (path, zone) = (path.to_owned(), zone.clone());
        // A HEIF says how it is turned itself; its EXIF's orientation only informs.
        let heif = by_brand(&report).is_some_and(|(kind, _)| kind == Kind::Image);
        // Blocking file work, off the async threads.
        (embedded, turned) = tokio::task::spawn_blocking(move || {
            let exif = if video { None } else { read_exif(&path) };
            let turned = if heif {
                embedded::quarter_turned(&path).unwrap_or(false)
            } else {
                exif.as_ref()
                    .and_then(exif_orientation)
                    .is_some_and(swaps_axes)
            };
            (
                embedded::of_file(&path, video, exif.as_ref(), &zone),
                turned,
            )
        })
        .await
        .expect("reading a file's metadata does not panic");
    }
    let mut tags = tags(&report, zone);
    if tags.description.is_none() && matches!(report.format_name(), Some("flac" | "ogg")) {
        let path = path.to_owned();
        // Blocking file work, off the async threads.
        tags.description =
            tokio::task::spawn_blocking(move || embedded::vorbis::description(&path))
                .await
                .expect("reading a sound's comments does not panic");
    }
    Ok(Some(Read {
        tags,
        cover: report.cover(),
        facts,
        judgement,
        embedded,
        turned,
    }))
}

/// Takes the picture that is the stream `stream` out of the sound at `path` and stores
/// it. The pin is held from before it is stored, and is to be until its row is written.
async fn save_cover(context: &Context, path: &Path, stream: usize) -> Result<(Cover, Pin), String> {
    let bytes = take_cover(context.programs().ffmpeg, path, stream).await?;
    let media_type = cover_type(&bytes).ok_or("it is neither a JPEG nor a PNG")?;
    let not_stored = |error: crate::blobs::Error| format!("it could not be stored: {error}");
    let pin = context.blobs().pin().await;
    let mut writer = context.blobs().writer().await.map_err(not_stored)?;
    writer
        .write_all(&bytes)
        .await
        .map_err(|error| not_stored(error.into()))?;
    let stored = writer.finish().await.map_err(not_stored)?;
    Ok((Cover { stored, media_type }, pin))
}

/// The bytes of the stream `stream` of the file at `path`, as they are in it.
async fn take_cover(program: &str, path: &Path, stream: usize) -> Result<Vec<u8>, String> {
    let mut child = Command::new(program)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", &format!("0:{stream}"), "-c", "copy"])
        .args(["-frames:v", "1", "-f", "image2pipe", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("{program} did not run: {error}"))?;
    let mut stdout = child
        .stdout
        .take()
        .expect("stdout was piped")
        .take(MAX_COVER_BYTES + 1);
    let run = async {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await?;
        if bytes.len() as u64 > MAX_COVER_BYTES {
            return Ok(Err("it is too large".to_owned()));
        }
        let status = child.wait().await?;
        Ok::<_, std::io::Error>(if status.success() {
            Ok(bytes)
        } else {
            Err(format!("{program} ended with {status}"))
        })
    };
    match tokio::time::timeout(COVER_TIMEOUT, run).await {
        Err(_) => Err(format!("{program} ran over {COVER_TIMEOUT:?}")),
        Ok(Err(error)) => Err(format!("{program} did not run: {error}")),
        Ok(Ok(taken)) => taken,
    }
}

/// The media type of a cover by its first bytes, which a sound's tags may have wrong.
fn cover_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else {
        None
    }
}

/// The size of the picture that the file at `path` holds as tiles; `None` when it is not
/// in tiles, or `ffprobe` does not say (one before 7.0 cannot).
async fn tile_grid(program: &str, path: &Path) -> Option<(u32, u32)> {
    let output = run_ffprobe(program, &["-show_stream_groups"], path)
        .await
        .ok()?;
    main_tile_grid(&output.stdout)
}

/// The size of the default tile grid, the file's main picture, else of the first.
fn main_tile_grid(json: &[u8]) -> Option<(u32, u32)> {
    #[derive(Deserialize)]
    struct Groups {
        #[serde(default)]
        stream_groups: Vec<Group>,
    }
    #[derive(Deserialize)]
    struct Group {
        r#type: Option<String>,
        #[serde(default)]
        components: Vec<Component>,
        #[serde(default)]
        disposition: GroupDisposition,
    }
    #[derive(Default, Deserialize)]
    struct GroupDisposition {
        #[serde(default)]
        default: i64,
    }
    #[derive(Deserialize)]
    struct Component {
        width: Option<u32>,
        height: Option<u32>,
    }
    let groups: Groups = serde_json::from_slice(json).ok()?;
    let grids = || {
        groups
            .stream_groups
            .iter()
            .filter(|group| group.r#type.as_deref() == Some("Tile Grid"))
    };
    let grid = grids()
        .find(|group| group.disposition.default == 1)
        .or_else(|| grids().next())?
        .components
        .first()?;
    let positive = |size: Option<u32>| size.filter(|size| *size > 0);
    Some((positive(grid.width)?, positive(grid.height)?))
}

/// The canvas of a WebP whose header says it is animated.
async fn animated_webp(path: &Path) -> Option<(u32, u32)> {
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
    description: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    rating: Option<u8>,
    content_at: Option<i64>,
    /// A new picture's, animation's or video's, which tag it with the tags the library has.
    keywords: Vec<String>,
}

/// A sound's embedded cover, stored.
#[derive(Debug)]
struct Cover {
    stored: Stored,
    media_type: &'static str,
}

/// The one write: sets what differs, adds `cover` to an item that is there and has none,
/// tags one still processing by its keywords, changes no changed date, and answers the item's state if anything changed.
fn apply(
    tx: &Transaction<'_>,
    item: ItemId,
    updates: &[Update],
    meta: &Meta,
    cover: Option<&Cover>,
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
                          content_at = coalesce(content_at, ?4), \
                          description = coalesce(description, ?5), \
                          rating = coalesce(rating, ?6), album = coalesce(album, ?7) \
         WHERE id = ?1 AND ((title IS NULL AND ?2 IS NOT NULL) \
                            OR (artist IS NULL AND ?3 IS NOT NULL) \
                            OR (content_at IS NULL AND ?4 IS NOT NULL) \
                            OR (description IS NULL AND ?5 IS NOT NULL) \
                            OR (rating IS NULL AND ?6 IS NOT NULL) \
                            OR (album IS NULL AND ?7 IS NOT NULL))",
        params![
            item.as_bytes().as_slice(),
            meta.title,
            meta.artist,
            meta.content_at,
            meta.description,
            meta.rating,
            meta.album
        ],
    )?;
    if let Some(cover) = cover {
        changed += add_cover(tx, item, cover)?;
    }
    if !meta.keywords.is_empty()
        && items::state(tx, item, SEES_ALL)?.is_some_and(|state| state.processing)
    {
        changed += tags::add_named(tx, item, &meta.keywords)?;
    }
    if changed == 0 {
        return Ok(None);
    }
    Ok(items::state(tx, item, SEES_ALL)?)
}

/// Adds `cover` as the item's cover attachment, unless the item is gone or has one;
/// answers how many it added.
fn add_cover(tx: &Transaction<'_>, item: ItemId, cover: &Cover) -> Result<usize, Failure> {
    let wanted = tx
        .prepare_cached(
            "SELECT 1 FROM items WHERE id = ?1 AND NOT EXISTS \
             (SELECT 1 FROM attachments WHERE item_id = ?1 AND role = 'cover')",
        )?
        .exists([item.as_bytes().as_slice()])?;
    if !wanted {
        return Ok(0);
    }
    items::record_blob(tx, &cover.stored).map_err(|error| Failure::retry(error.to_string()))?;
    let file_name = match cover.media_type {
        "image/png" => "cover.png",
        _ => "cover.jpg",
    };
    Ok(tx.execute(
        "INSERT INTO attachments (item_id, role, blob_id, file_name, media_type, added_at) \
         VALUES (?1, 'cover', ?2, ?3, ?4, ?5)",
        params![
            item.as_bytes().as_slice(),
            cover.stored.id.to_string(),
            file_name,
            cover.media_type,
            now()
        ],
    )?)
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
    /// How many frames its decoder holds back to put them in order: 0 without B-frames.
    has_b_frames: Option<u32>,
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

    /// Whether its frames are decoded out of the order they are shown in.
    pub(crate) fn has_b_frames(&self) -> bool {
        self.has_b_frames.is_some_and(|held| held > 0)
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

    /// Whether the file is of the MP4 family, MOV and 3GP included.
    fn is_mp4_family(&self) -> bool {
        let format = self.format_name().unwrap_or_default();
        format.split(',').any(|part| part == "mov")
    }

    /// The `major_brand` tag of a file of the MP4 family, trimmed; `None` for any other
    /// format.
    pub(crate) fn major_brand(&self) -> Option<&str> {
        if !self.is_mp4_family() {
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

    /// The first attached picture that is a JPEG or a PNG, by its index in the file.
    fn cover(&self) -> Option<usize> {
        self.streams.iter().position(|stream| {
            stream.is_video()
                && !stream.is_picture()
                && matches!(stream.codec_name(), Some("mjpeg" | "png"))
        })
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
    let output = run_ffprobe(program, &["-show_format", "-show_streams"], path).await?;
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

/// Whether the system ended the program, not the program itself: it says nothing then of the
/// file it read.
pub(crate) fn ended_by_system(status: ExitStatus) -> bool {
    match status.code() {
        // A signal.
        None => true,
        // On Windows a crash is an exit code too, with the two highest bits set, as in
        // 0xC0000005 for an access violation.
        Some(code) => cfg!(windows) && code.cast_unsigned() >= 0xC000_0000,
    }
}

/// Runs `ffprobe` on the file at `path` for the sections `show` asks for, in JSON,
/// however it ends.
async fn run_ffprobe(program: &str, show: &[&str], path: &Path) -> Result<Output, Failure> {
    let mut command = Command::new(program);
    command
        .args(["-v", "error", "-print_format", "json"])
        .args(show)
        .arg("-i")
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(TIMEOUT, command.output()).await {
        Err(_) => Err(Failure::retry(format!("{program} ran over {TIMEOUT:?}"))),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => Err(Failure::permanent(
            format!("{program} is not installed, or not on the PATH"),
        )),
        Ok(Err(error)) => Err(Failure::retry(format!("{program} did not run: {error}"))),
        Ok(Ok(output)) => Ok(output),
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
        // its jpegxl_anim and webp_anim demuxers only for an animated JPEG XL and WebP.
        || codec == "apng"
        || matches!(format, "jpegxl_anim" | "webp_anim")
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
        // The last three hold H.264, VVC and JPEG.
        "mif1" | "avci" | "vvic" | "jpeg" => (Kind::Image, "image/heif"),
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
        let brand = report.major_brand().unwrap_or_default();
        return Some(if kind == Kind::Audio {
            "audio/mp4"
        } else if brand == "qt" {
            "video/quicktime"
        } else if brand.starts_with("3g2") {
            "video/3gpp2"
        } else if brand.starts_with("3g") {
            "video/3gpp"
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
        "webp_pipe" | "webp" | "webp_anim" => "image/webp",
        "gif" => "image/gif",
        "apng" => "image/apng",
        "bmp_pipe" => "image/bmp",
        "tiff_pipe" => "image/tiff",
        "ogg" if kind == Kind::Video => "video/ogg",
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        // The rest are outside the set.
        "jpegxl_pipe" | "jpegxl_anim" => "image/jxl",
        "j2k_pipe" => "image/jp2",
        "psd_pipe" => "image/vnd.adobe.photoshop",
        "qoi_pipe" => "image/qoi",
        "exr_pipe" => "image/x-exr",
        "pbm_pipe" => "image/x-portable-bitmap",
        "pgm_pipe" => "image/x-portable-graymap",
        "ppm_pipe" => "image/x-portable-pixmap",
        "pam_pipe" => "image/x-portable-arbitrarymap",
        "avi" => "video/x-msvideo",
        "flv" => "video/x-flv",
        "mpegts" => "video/mp2t",
        "mpeg" | "mpegvideo" => "video/mpeg",
        "asf" if kind == Kind::Audio => "audio/x-ms-wma",
        "asf" => "video/x-ms-wmv",
        "aiff" => "audio/aiff",
        "aac" => "audio/aac",
        "ac3" => "audio/ac3",
        "eac3" => "audio/eac3",
        "dts" | "dtshd" => "audio/vnd.dts",
        "wv" => "audio/x-wavpack",
        "ape" => "audio/x-ape",
        "tak" => "audio/x-tak",
        "tta" => "audio/x-tta",
        "caf" => "audio/x-caf",
        _ => return None,
    })
}

/// What a file's tags say of its title, description, artist, album and date.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub description: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub date: Option<i64>,
}

/// Reads the title, description, artist, album and date from the format's tags, then the first audio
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
        description: find("description")
            .or_else(|| find("com.apple.quicktime.description"))
            .map(str::to_owned),
        artist: find("artist").map(str::to_owned),
        album: find("album").map(str::to_owned),
        date: content_date(&find, zone),
    }
}

/// The time the content was made: QuickTime's creation date, then a `date` that holds
/// a moment, then `creation_time` (when the file was muxed), then a `date` that is a
/// year or a day. One outside [`fields::DATES`] is passed over.
fn content_date<'a>(find: &impl Fn(&str) -> Option<&'a str>, zone: &TimeZone) -> Option<i64> {
    let in_range = |at: &i64| fields::DATES.contains(at);
    let moment = |key: &str| find(key).and_then(parse_moment).filter(in_range);
    moment("com.apple.quicktime.creationdate")
        .or_else(|| moment("date"))
        .or_else(|| moment("creation_time"))
        .or_else(|| {
            find("date")
                .and_then(|text| parse_date(text, zone))
                .filter(in_range)
        })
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
/// offset the file gives when it gives one, else read in `zone`. One that is no moment
/// within [`fields::DATES`] is passed over.
pub fn exif_date(exif: &exif::Exif, zone: &TimeZone) -> Option<i64> {
    let ascii = |tag| match &exif.get_field(tag, exif::In::PRIMARY)?.value {
        exif::Value::Ascii(values) => values.first().cloned(),
        _ => None,
    };
    [
        (exif::Tag::DateTimeOriginal, exif::Tag::OffsetTimeOriginal),
        (exif::Tag::DateTimeDigitized, exif::Tag::OffsetTimeDigitized),
    ]
    .into_iter()
    .find_map(|(taken, offset)| {
        exif_moment(&ascii(taken)?, ascii(offset), zone).filter(|at| fields::DATES.contains(at))
    })
}

/// An EXIF date and time with its offset, as milliseconds since the epoch.
fn exif_moment(taken: &[u8], offset: Option<Vec<u8>>, zone: &TimeZone) -> Option<i64> {
    let mut parsed = exif::DateTime::from_ascii(taken).ok()?;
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
    use crate::blobs::BlobId;
    use crate::items::{NewItem, NewVersion};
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
    fn a_heif_of_h264_vvc_or_jpeg_is_a_still_by_its_brand() {
        for brand in ["avci", "vvic", "jpeg"] {
            let report = report(json!({
                "streams": [picture("h264", None)],
                "format": {"format_name": "mov,mp4,m4a,3gp,3g2,mj2",
                           "tags": {"major_brand": brand}},
            }));
            let found = facts(&report);
            assert_eq!(found.kind, Some(Kind::Image), "{brand}");
            assert_eq!(found.media_type, Some("image/heif"), "{brand}");
        }
    }

    #[test]
    fn keywords_tag_an_item_only_while_it_is_processing() {
        let mut db = crate::accounts::new_database();
        let tx = db.transaction().unwrap();
        tags::create(&tx, "Cats", None, 1).unwrap();
        let picture = NewVersion {
            blob: Stored {
                id: BlobId::of(b"picture"),
                size: 1,
            },
            file_name: None,
            media_type: None,
            kind: Kind::Image,
        };
        let new = NewItem {
            pages: vec![picture],
            attachments: vec![],
        };
        let item = items::create(&tx, &new, 1).unwrap();
        items::make_ready(&tx, item).unwrap();
        let meta = Meta {
            keywords: vec!["Cats".into()],
            ..Meta::default()
        };
        let pairs = || -> i64 {
            tx.query_row("SELECT count(*) FROM item_tags", [], |row| row.get(0))
                .unwrap()
        };
        assert!(apply(&tx, item, &[], &meta, None).unwrap().is_none());
        assert_eq!(pairs(), 0);
        let gone = ItemId::new_v7(0, [0; 10]);
        assert!(apply(&tx, gone, &[], &meta, None).unwrap().is_none());
        assert_eq!(pairs(), 0);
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
        // From ffmpeg 9.0 an animated WebP has a demuxer of its own, which gives no count.
        let webp = facts(&report(json!({
            "streams": [picture("webp_anim", None)],
            "format": {"format_name": "webp_anim"},
        })));
        assert_eq!(webp.kind, Some(Kind::Animation));
        assert_eq!(webp.media_type, Some("image/webp"));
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
                    let kind = if matches!(*codec, "opus" | "vorbis" | "aac" | "wmav2") {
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
        for (format, codec, media_type) in [
            ("jpegxl_pipe", "jpegxl", "image/jxl"),
            ("jpegxl_anim", "jpegxl_anim", "image/jxl"),
            ("j2k_pipe", "jpeg2000", "image/jp2"),
            ("tiff_pipe", "tiff", "image/tiff"),
            ("bmp_pipe", "bmp", "image/bmp"),
            ("psd_pipe", "psd", "image/vnd.adobe.photoshop"),
            ("qoi_pipe", "qoi", "image/qoi"),
            ("exr_pipe", "exr", "image/x-exr"),
            ("pbm_pipe", "pbm", "image/x-portable-bitmap"),
            ("pgm_pipe", "pgm", "image/x-portable-graymap"),
            ("ppm_pipe", "ppm", "image/x-portable-pixmap"),
            ("pam_pipe", "pam", "image/x-portable-arbitrarymap"),
            ("avi", "mpeg4", "video/x-msvideo"),
            ("flv", "flv1", "video/x-flv"),
            ("mpegts", "h264", "video/mp2t"),
            ("mpeg", "mpeg2video", "video/mpeg"),
            ("mpegvideo", "mpeg2video", "video/mpeg"),
            ("asf", "wmv2", "video/x-ms-wmv"),
            ("asf", "wmav2", "audio/x-ms-wma"),
            ("aiff", "pcm_s16be", "audio/aiff"),
            ("aac", "aac", "audio/aac"),
            ("ac3", "ac3", "audio/ac3"),
            ("eac3", "eac3", "audio/eac3"),
            ("dts", "dts", "audio/vnd.dts"),
            ("dtshd", "dts", "audio/vnd.dts"),
            ("wv", "wavpack", "audio/x-wavpack"),
            ("ape", "ape", "audio/x-ape"),
            ("tak", "tak", "audio/x-tak"),
            ("tta", "tta", "audio/x-tta"),
            ("caf", "alac", "audio/x-caf"),
        ] {
            assert_eq!(of(format, &[codec]), Some(media_type), "{format}");
        }
        assert_eq!(of("nut", &["mpeg4"]), None);
    }

    #[test]
    fn the_default_tile_grid_gives_its_size_else_the_first() {
        let read = |groups: serde_json::Value| {
            main_tile_grid(json!({"stream_groups": groups}).to_string().as_bytes())
        };
        let grid = |width: i64, height: i64| {
            json!({"type": "Tile Grid", "components": [
                {"nb_tiles": 48, "coded_width": 3072, "coded_height": 4096,
                 "width": width, "height": height, "subcomponents": [{"stream_index": 0}]}]})
        };
        let other = json!({"type": "IAMF Audio Element", "components": [{}]});
        assert_eq!(
            read(json!([other, grid(3024, 4032), grid(320, 240)])),
            Some((3024, 4032))
        );
        let marked = |mut group: serde_json::Value, default: i64| {
            group["disposition"] = json!({"default": default});
            group
        };
        assert_eq!(
            read(json!([
                marked(grid(320, 240), 0),
                marked(grid(3024, 4032), 1)
            ])),
            Some((3024, 4032))
        );
        assert_eq!(
            read(json!([
                marked(grid(3024, 4032), 0),
                marked(grid(320, 240), 0)
            ])),
            Some((3024, 4032))
        );
        for none in [
            json!([]),
            json!([other]),
            json!([grid(0, 4032)]),
            json!([grid(-1, 4032)]),
            json!([{"type": "Tile Grid"}]),
        ] {
            assert_eq!(read(none), None);
        }
        // What an ffprobe that does not know the option prints.
        assert_eq!(main_tile_grid(b""), None);
        assert_eq!(main_tile_grid(b"{}"), None);
    }

    #[test]
    fn a_description_is_read_from_the_tags() {
        let of = |tags: serde_json::Value| tags_of(tags).description;
        let apple = "com.apple.quicktime.description";
        assert_eq!(
            of(json!({"DESCRIPTION": " By the sea ", apple: "Other"})).as_deref(),
            Some("By the sea")
        );
        assert_eq!(
            of(json!({"description": " ", apple: "Apple's"})).as_deref(),
            Some("Apple's")
        );
        assert_eq!(of(json!({"comment": "Not one"})), None);
    }

    #[test]
    fn a_cover_is_the_first_attached_jpeg_or_png() {
        let attached = |codec: &str| {
            let mut stream = picture(codec, None);
            stream["disposition"]["attached_pic"] = json!(1);
            stream
        };
        let of = |streams: serde_json::Value| report(json!({"streams": streams})).cover();
        let sound = json!({"codec_type": "audio", "codec_name": "mp3"});
        assert_eq!(
            of(json!([
                sound,
                attached("bmp"),
                attached("png"),
                attached("mjpeg")
            ])),
            Some(2)
        );
        assert_eq!(of(json!([sound, picture("mjpeg", None)])), None);
        assert_eq!(of(json!([sound])), None);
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
    fn a_mov_and_a_3gp_have_types_of_their_own_and_sound_in_them_is_audio_mp4() {
        let of = |brand: &str, codec_type: &str| {
            facts(&report(json!({
                "streams": [{"codec_type": codec_type, "codec_name": "h264",
                             "width": 64, "height": 48}],
                "format": {"format_name": "mov,mp4,m4a,3gp,3g2,mj2",
                           "tags": {"major_brand": brand}},
            })))
            .media_type
        };
        for (brand, media_type) in [
            ("qt  ", "video/quicktime"),
            ("3gp4", "video/3gpp"),
            ("3gp5", "video/3gpp"),
            ("3g2a", "video/3gpp2"),
            ("isom", "video/mp4"),
        ] {
            assert_eq!(of(brand, "video"), Some(media_type), "{brand}");
            assert_eq!(of(brand, "audio"), Some("audio/mp4"), "{brand}");
        }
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
                description: None,
                artist: Some("Band".into()),
                album: None,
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
    fn a_tags_date_outside_the_years_1_to_9999_is_no_date() {
        let muxed = "2024-01-01T00:00:00Z";
        // The next source is taken.
        for text in ["0000-06-01T00:00:00Z", "0001-01-01T23:59:59.999Z"] {
            assert_eq!(
                dated(json!({apple_key(): text, "creation_time": muxed})),
                Some(1_704_067_200_000),
                "{text}"
            );
        }
        for text in ["0000", "0001", "0001-01-01", "9999-12-31"] {
            assert_eq!(dated(json!({"date": text})), None, "{text}");
        }
        assert_eq!(
            dated(json!({"date": "0001-01-02"})),
            Some(-62_135_510_400_000)
        );
        // The last moment jiff reads, two hours short of the range's end.
        assert_eq!(
            dated(json!({"date": "9999-12-30T22:00:00Z"})),
            Some(253_402_207_200_000)
        );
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

    /// A program at a path in `scratch` that runs `script` with `sh`, which only Unix has.
    #[cfg(unix)]
    fn scripted(scratch: &crate::scratch::Scratch, name: &str, script: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = scratch.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[tokio::test]
    async fn a_cover_that_cannot_be_taken_out_is_an_error_that_says_why() {
        let scratch = crate::scratch::Scratch::new();
        let endless = format!("head -c {} /dev/zero", MAX_COVER_BYTES + 2);
        for (name, script, says) in [
            ("fails", "echo part; exit 1", "ended with"),
            ("killed", "kill -9 $$", "signal"),
            ("endless", endless.as_str(), "too large"),
        ] {
            let program = scripted(&scratch, name, script);
            let error = take_cover(&program, Path::new("/dev/null"), 1)
                .await
                .unwrap_err();
            assert!(error.contains(says), "{name}: {error}");
        }
        let missing = take_cover("hoard-no-such-program", Path::new("/dev/null"), 1).await;
        assert!(missing.unwrap_err().contains("did not run"));
        let works = scripted(&scratch, "works", "printf cover");
        assert_eq!(
            take_cover(&works, Path::new("/dev/null"), 1).await.unwrap(),
            b"cover"
        );
    }

    #[test]
    fn a_program_the_system_ended_is_told_from_one_that_failed() {
        #[cfg(unix)]
        let status = {
            use std::os::unix::process::ExitStatusExt;
            ExitStatus::from_raw
        };
        #[cfg(windows)]
        let status = {
            use std::os::windows::process::ExitStatusExt;
            ExitStatus::from_raw
        };
        // Unix keeps an exit code in the second byte and a signal in the first.
        #[cfg(unix)]
        let (own, by_system) = ([0, 1 << 8, 183 << 8], [9, 11]);
        // An access violation, and a DLL that is not there.
        #[cfg(windows)]
        let (own, by_system) = ([0, 1, 0xBFFF_FFFF], [0xC000_0005, 0xC000_0135]);
        for raw in own {
            assert!(!ended_by_system(status(raw)), "{raw:#x}");
        }
        for raw in by_system {
            assert!(ended_by_system(status(raw)), "{raw:#x}");
        }
    }

    #[test]
    fn a_covers_type_is_told_by_its_bytes() {
        assert_eq!(cover_type(b"\xFF\xD8\xFF\xE0"), Some("image/jpeg"));
        assert_eq!(cover_type(b"\x89PNG\r\n\x1a\n\0"), Some("image/png"));
        for other in [&b""[..], b"GIF89a", b"\xFF\xD8", b"<svg"] {
            assert_eq!(cover_type(other), None);
        }
    }

    #[tokio::test]
    async fn a_missing_ffprobe_fails_the_job_for_good_and_says_so() {
        let failure = ffprobe_with("hoard-no-such-program", Path::new("any-file"))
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
            added: None,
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

    /// A processing item whose pages' files are `files`, and an `ffprobe` that goes by what
    /// a file holds: "stuck" ends it by a signal, "held" the same once the file `go` is
    /// beside it, "text" is no media to it, and anything else is a PNG titled by what it
    /// holds. It adds what each file it reads holds to the file `read` beside it.
    #[cfg(unix)]
    struct Judged {
        scratch: crate::scratch::Scratch,
        database: crate::db::Database,
        item: ItemId,
        pages: Vec<i64>,
        programs: Programs,
    }

    #[cfg(unix)]
    impl Judged {
        async fn new(files: &[&str]) -> Judged {
            use crate::blobs::BlobStore;
            use crate::db::{self, Database};
            use crate::items::{NewItem, NewVersion};

            let scratch = crate::scratch::Scratch::new();
            let database = Database::open(&scratch.path().join(db::FILE)).unwrap();
            let blobs = BlobStore::open(scratch.path()).unwrap();
            let mut pages = Vec::new();
            for file in files {
                let mut writer = blobs.writer().await.unwrap();
                writer.write_all(file.as_bytes()).await.unwrap();
                pages.push(NewVersion {
                    blob: writer.finish().await.unwrap(),
                    file_name: None,
                    media_type: None,
                    kind: Kind::Image,
                });
            }
            let (item, pages) = database
                .write(move |tx| {
                    let new = NewItem {
                        pages,
                        attachments: vec![],
                    };
                    let item = items::create(tx, &new, 1).unwrap();
                    Ok::<_, db::Error>((item, items::page_ids(tx, item)?))
                })
                .await
                .unwrap();
            let ffprobe = scripted(
                &scratch,
                "ffprobe",
                r#"for file; do :; done
held=$(cat "$file")
beside=$(dirname "$0")
echo "$held" >> "$beside/read"
case $held in
    stuck*) kill -9 $$ ;;
    held*)
        while [ ! -e "$beside/go" ]; do sleep 0.01; done
        kill -9 $$ ;;
    text*) exit 1 ;;
esac
echo '{"streams": [{"codec_type": "video", "codec_name": "png", "width": 2, "height": 1}],
       "format": {"format_name": "png_pipe", "tags": {"title": "'$held'"}}}'"#,
            );
            Judged {
                scratch,
                database,
                item,
                pages,
                programs: Programs {
                    ffprobe: ffprobe.leak(),
                    ..Programs::default()
                },
            }
        }

        /// Runs the probe at its `attempt`th attempt; how it ended and what it published.
        async fn run(&self, attempt: u32) -> (Result<(), Failure>, Vec<hoard_api::ServerEvent>) {
            self.run_until(attempt, std::future::pending()).await
        }

        /// As [`Judged::run`], the server stopping once `stopped` completes.
        async fn run_until(
            &self,
            attempt: u32,
            stopped: impl Future<Output = ()>,
        ) -> (Result<(), Failure>, Vec<hoard_api::ServerEvent>) {
            use crate::blobs::BlobStore;
            use crate::events::{Events, Next};
            use crate::thumbnails::Thumbnails;
            use hoard_api::ServerEvent;

            let hub = Events::new();
            let mut stream = hub.subscribe(None);
            let (context, _events, stop) = Context::for_test(
                self.database.clone(),
                BlobStore::open(self.scratch.path()).unwrap(),
                Thumbnails::open(self.scratch.path()).unwrap(),
                hub.clone(),
            );
            let probe = Probe {
                item: self.item,
                time_zone: None,
                device: Some(4),
                added: None,
            }
            .run(context.at_attempt(attempt, self.programs));
            let stopping = async {
                stopped.await;
                stop.send(Some(std::time::Instant::now())).unwrap();
                // `ffprobe` is ended only now that the server is stopping.
                std::fs::write(self.scratch.path().join("go"), "").unwrap();
                std::future::pending::<()>().await;
            };
            let ended = tokio::select! {
                ended = probe => ended,
                () = stopping => unreachable!("it never completes"),
            };
            // What it published is here already; a last one marks the end.
            hub.tags_changed(None);
            let mut published = Vec::new();
            while let Some(Next::Event(next)) = stream.next().await {
                if matches!(next.event, ServerEvent::TagsChanged { .. }) {
                    break;
                }
                published.push(next.event);
            }
            (ended, published)
        }

        /// What the files `ffprobe` has read hold, in the order it read them.
        fn read(&self) -> Vec<String> {
            std::fs::read_to_string(self.scratch.path().join("read"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        async fn found(&self) -> Option<items::Item> {
            let item = self.item;
            self.database
                .read(move |connection| items::find(connection, item, SEES_ALL))
                .await
                .unwrap()
        }

        /// What became of each page the item was made with.
        async fn states(&self) -> Vec<Result<hoard_api::PageState, RefusalReason>> {
            let (item, pages) = (self.item, self.pages.clone());
            self.database
                .read(move |connection| {
                    pages
                        .iter()
                        .map(|&page| {
                            items::refuse::page_state(connection, item, page, SEES_ALL, true)
                                .map(|state| state.expect("a page the item had"))
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .await
                .unwrap()
        }

        fn refusal(&self, page: usize, reason: RefusalReason) -> hoard_api::ServerEvent {
            hoard_api::ServerEvent::PageRefused {
                item: self.item,
                page: self.pages[page],
                reason,
                device: Some(4),
            }
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_ffprobe_keeps_failing_on_is_refused_by_itself_at_the_last_attempt() {
        use hoard_api::PageState;

        let judged = Judged::new(&["text", "stuck", "Second", "Third"]).await;
        // While the file may yet be read nothing is refused, the text included, and the
        // files after it are not read for nothing.
        let (ended, published) = judged.run(Probe::MAX_ATTEMPTS - 1).await;
        let failure = ended.unwrap_err();
        assert!(!failure.is_permanent(), "{failure}");
        assert_eq!(published, []);
        assert_eq!(judged.states().await, [Ok(PageState::Pending); 4]);
        assert_eq!(judged.found().await.unwrap().title, None);
        assert_eq!(judged.read(), ["text", "stuck"]);

        let (ended, published) = judged.run(Probe::MAX_ATTEMPTS).await;
        ended.unwrap();
        assert_eq!(
            published,
            [
                judged.refusal(0, RefusalReason::NotMedia),
                judged.refusal(1, RefusalReason::NotConvertible),
            ]
        );
        assert_eq!(
            judged.states().await,
            [
                Err(RefusalReason::NotMedia),
                Err(RefusalReason::NotConvertible),
                Ok(PageState::Pending),
                Ok(PageState::Pending),
            ]
        );
        // The item is of the files that are fine, its title the first of them's.
        let found = judged.found().await.unwrap();
        assert_eq!(found.title.as_deref(), Some("Second"));
        let pages: Vec<_> = found
            .pages
            .iter()
            .map(|page| (page.id, page.position))
            .collect();
        assert_eq!(pages, [(judged.pages[2], 0), (judged.pages[3], 1)]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stop_that_ends_ffprobe_refuses_nothing_at_the_last_attempt() {
        use crate::scratch::HANG;
        use hoard_api::PageState;

        let judged = Judged::new(&["First", "held"]).await;
        let reading = async {
            while judged.read().len() < 2 {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "a poll: nothing announces that ffprobe has begun; HANG bounds it"
                )]
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let run = judged.run_until(Probe::MAX_ATTEMPTS, reading);
        let (ended, published) = tokio::time::timeout(HANG, run).await.unwrap();
        let failure = ended.unwrap_err();
        assert!(failure.is_stopped(), "{failure}");
        assert_eq!(published, []);
        assert_eq!(judged.states().await, [Ok(PageState::Pending); 2]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn with_no_page_fine_the_last_attempt_fails_and_each_page_keeps_its_own_reason() {
        let judged = Judged::new(&["text", "stuck"]).await;
        let (ended, published) = judged.run(Probe::MAX_ATTEMPTS).await;
        ended.unwrap_err();
        assert_eq!(
            published,
            [hoard_api::ServerEvent::ItemRefused {
                item: judged.item,
                reason: RefusalReason::NotMedia,
                device: Some(4),
            }]
        );
        assert!(judged.found().await.is_none());
        assert_eq!(
            judged.states().await,
            [
                Err(RefusalReason::NotMedia),
                Err(RefusalReason::NotConvertible)
            ]
        );
    }
}
