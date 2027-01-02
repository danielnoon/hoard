//! Items: the grids of All, the Inbox and the Trash, one item, and its state.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{
    AddPages, ApiError, Capability, CommitOutcome, CommitRequest, Committed, ErrorCode, FieldEdit,
    FieldRestore, FieldWas, FileItems, GridAnswer, GridQuery, ITEM_PAGES, Item, ItemFieldsChange,
    ItemId, ItemPosition, ItemStateChange, ItemTagsChange, ItemsChanged, PageState, PagesAdded,
    ProcessingItems, Refile, Selection, SelectionChange, SelectionSummary, Sort, SummaryRequest,
    TagChoice, TagId, TagRef, UnfileItems,
};
use rusqlite::OptionalExtension;

use super::extract::{Body, Params, Query};
use super::uploads;
use super::{ApiFailure, AppState};
use crate::auth::Principal;
use crate::blobs::Pin;
use crate::collections::{self, Filed};
use crate::events::ItemsChange;
use crate::fields;
use crate::ingest;
use crate::items::grid::{GridRequest, Place, grid, unseen};
use crate::items::selection::{self, Change, Changed};
use crate::items::{self, Actor, Error, NewVersion, places_of};
use crate::tags;
use crate::uploads::{Claim, UploadId, rows};

/// A request's `sort` read as a `Sort`; one that does not parse is `invalid_request`.
pub(super) fn parse_sort(text: Option<String>) -> Result<Option<Sort>, ApiFailure> {
    text.map(|text| text.parse::<Sort>())
        .transpose()
        .map_err(|why| ApiFailure::new(ErrorCode::InvalidRequest, why))
}

/// A range of the place's grid, in the sort asked for or the place's default.
pub(super) async fn range(
    state: AppState,
    principal: Principal,
    place: Place,
    query: GridQuery,
) -> Result<Json<GridAnswer>, ApiFailure> {
    let request = GridRequest {
        place,
        sort: parse_sort(query.sort)?,
        offset: query.offset,
        limit: query.limit,
        until: query.until,
        only: query.only,
    };
    let actor = Actor::from(&principal);
    // Only the Trash's range says what it holds that its caller does not see, and only
    // to one who may empty it.
    let says_unseen = place == Place::Trash && principal.can(Capability::EmptyTrash);
    let answer = state
        .database
        .read(move |connection| {
            let mut answer = grid(connection, &request, actor)?;
            if says_unseen && let GridAnswer::Range(range) = &mut answer {
                range.unseen = Some(unseen(connection, actor)?);
            }
            Ok::<_, Error>(answer)
        })
        .await?;
    Ok(Json(answer))
}

/// A range of every item that is not in the Trash. Items arrive in the Inbox, so this is
/// the library as it is browsed. In the `sort` asked for, any field sort or random,
/// `added:desc` by default; items with no value for the key come last either way.
///
/// The first range of a grid answers `until`, which every later range sends back: the
/// items that arrived in the place after it are left out of the range and the total, so
/// positions hold still while the grid is scrolled. Items that leave the place still
/// shift the positions after them.
#[utoipa::path(
    get,
    path = "/places/all/items",
    tag = "items",
    security(("device" = ["view"])),
    params(GridQuery),
    responses(
        (status = 200, description = "The range", body = GridAnswer),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn all(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<GridQuery>,
) -> Result<Json<GridAnswer>, ApiFailure> {
    range(state, principal, Place::All, query).await
}

/// A range of the Inbox: every untrashed item not yet triaged. See `/places/all/items`
/// for the snapshot.
#[utoipa::path(
    get,
    path = "/places/inbox/items",
    tag = "items",
    security(("device" = ["view"])),
    params(GridQuery),
    responses(
        (status = 200, description = "The range", body = GridAnswer),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn inbox(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<GridQuery>,
) -> Result<Json<GridAnswer>, ApiFailure> {
    range(state, principal, Place::Inbox, query).await
}

/// A range of the Trash: every trashed item, by default the most recently trashed first
/// (`trashed:desc`), or in any field sort or random. See `/places/all/items` for the
/// snapshot.
#[utoipa::path(
    get,
    path = "/places/trash/items",
    tag = "items",
    security(("device" = ["triage"])),
    params(GridQuery),
    responses(
        (status = 200, description = "The range", body = GridAnswer),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn trash(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<GridQuery>,
) -> Result<Json<GridAnswer>, ApiFailure> {
    range(state, principal, Place::Trash, query).await
}

/// How many items are processing, in every place, trashed or not, sensitive or not: a
/// count and nothing else, so it shows no hidden item. It is what a client waits on
/// before it empties the library, as no place lists a processing item.
#[utoipa::path(
    get,
    path = "/items/processing",
    operation_id = "processing_items",
    tag = "items",
    security(("device" = ["empty_trash"])),
    responses(
        (status = 200, description = "The number of items still processing", body = ProcessingItems),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn processing(
    State(state): State<AppState>,
) -> Result<Json<ProcessingItems>, ApiFailure> {
    let count = state
        .database
        .read(|connection| {
            connection.query_row(
                "SELECT COUNT(*) FROM items WHERE processing = 1",
                [],
                |row| row.get::<_, i64>(0),
            )
        })
        .await?;
    Ok(Json(ProcessingItems {
        count: count.unsigned_abs(),
    }))
}

/// One item with its pages, versions, attachments, custom field values and state. An item that is
/// sensitive, for a caller who does not see sensitive items, or trashed, for one who may
/// not triage, is not found. An item refused in the last 30 days is gone (410), with the
/// reason as the code, `not_media` or `not_convertible`, to a caller who could have seen
/// it, by the same rules, and not found to any other.
#[utoipa::path(
    get,
    path = "/items/{id}",
    tag = "items",
    security(("device" = ["view"])),
    params(("id" = ItemId, Path, description = "The item")),
    responses(
        (status = 200, description = "The item", body = Item),
        (status = 410, description = "The item was refused: `not_media` or `not_convertible`", body = ApiError),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
) -> Result<Json<Item>, ApiFailure> {
    let actor = Actor::from(&principal);
    let triages = principal.can(Capability::Triage);
    let found = state
        .database
        .read(move |connection| {
            let Some(item) = items::find(connection, id, actor)? else {
                return Ok::<_, rusqlite::Error>(Err(items::refuse::refused(
                    connection, id, actor, triages,
                )?));
            };
            let added_by_name = user_name(connection, item.added_by)?;
            let changed_by_name = user_name(connection, item.changed_by)?;
            Ok(Ok((
                item,
                tags::of_item_with_paths(connection, id)?,
                collections::of_item_with_paths(connection, id)?,
                fields::of_item(connection, id)?,
                added_by_name,
                changed_by_name,
            )))
        })
        .await?;
    let (item, tags, collections, fields, added_by_name, changed_by_name) = match found {
        Ok(found) => Some(found),
        Err(Some(reason)) => return Err(gone("item", reason)),
        Err(None) => None,
    }
    .filter(|(item, ..)| item.trashed_at.is_none() || principal.can(Capability::Triage))
    .ok_or(Error::NotFound)?;
    let mut item = Item::from(item);
    item.tags = tags;
    item.collections = collections;
    item.fields = fields;
    item.added_by_name = added_by_name;
    item.changed_by_name = changed_by_name;
    Ok(Json(item))
}

/// What became of one page of an item: `pending` while the item is processing, or until a
/// page added to an item that exists has joined it; `joined` after that. A page refused in
/// the last 30 days, by itself or with its item, is gone (410), with the reason as the code, `not_media` or `not_convertible`. A page the
/// item never had is not found, and so is any page of an item the caller may not see, or
/// could not have seen, by the rules of `/items/{id}`.
#[utoipa::path(
    get,
    path = "/items/{id}/pages/{page}",
    tag = "items",
    security(("device" = ["view"])),
    params(
        ("id" = ItemId, Path, description = "The item"),
        ("page" = i64, Path, description = "The page, as the request that made it answered"),
    ),
    responses(
        (status = 200, description = "The page's state", body = PageState),
        (status = 410, description = "The page was refused: `not_media` or `not_convertible`", body = ApiError),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn page_state(
    State(state): State<AppState>,
    principal: Principal,
    Params((id, page)): Params<(ItemId, i64)>,
) -> Result<Json<PageState>, ApiFailure> {
    let actor = Actor::from(&principal);
    let triages = principal.can(Capability::Triage);
    let (found, item) = state
        .database
        .read(move |connection| {
            let found = items::refuse::page_state(connection, id, page, actor, triages)?;
            let item = items::state(connection, id, actor)?;
            Ok::<_, rusqlite::Error>((found, item))
        })
        .await?;
    found
        .ok_or_else(|| match item {
            Some(item) if item.trashed_at.is_none() || triages => {
                ApiFailure::new(ErrorCode::NotFound, "no such page")
            }
            _ => Error::NotFound.into(),
        })?
        .map(Json)
        .map_err(|reason| gone("page", reason))
}

/// The answer for an item or a page, as `what` says, refused for `reason`.
fn gone(what: &str, reason: items::refuse::RefusalReason) -> ApiFailure {
    use items::refuse::RefusalReason;
    match reason {
        RefusalReason::NotMedia => ApiFailure::new(
            ErrorCode::NotMedia,
            format!("the {what} was refused: its file is not media Hoard takes"),
        ),
        RefusalReason::NotConvertible | RefusalReason::Unknown => ApiFailure::new(
            ErrorCode::NotConvertible,
            format!("the {what} was refused: the library could not read or convert its file"),
        ),
    }
}

/// A user's name; none for no user.
fn user_name(
    connection: &rusqlite::Connection,
    user: Option<i64>,
) -> rusqlite::Result<Option<String>> {
    let Some(user) = user else {
        return Ok(None);
    };
    connection
        .query_row("SELECT name FROM users WHERE id = ?1", [user], |row| {
            row.get(0)
        })
        .optional()
}

/// Commits finished uploads of the caller's, with tags and collections.
///
/// One upload whose bytes already back a page of an item is applied to that item: the tags
/// and collections are added to it, and an item in the Trash is restored (`existing`,
/// `restored`; 200). When only an item the caller does not see holds the bytes, nothing is
/// applied and no item is named (`hidden`; 200). Otherwise one item is made in the Inbox
/// whose pages are the uploads in the order given (`added`; 201). More than 1,000 uploads
/// (`hoard_api::ITEM_PAGES`, the most pages an item holds) is `too_many_pages`, with
/// nothing claimed. Where several items hold the bytes, one that is not in the Trash is
/// chosen before one that is, then the oldest. An item's kind comes from the upload's
/// `filetype` metadata, else its `filename`'s extension, else it is `image`; the file's own
/// bytes correct it later. Every upload named is consumed, whatever the outcome; a request
/// refused leaves them all. `pages` names the pages made, in the order of the uploads, or
/// the one page that holds the file already, or none for `hidden`. Two uploads of the same bytes committed at the same time make
/// one item.
///
/// A name no tag has makes a tag at the root, which needs `create_tags_and_collections`
/// as well; a collection must exist and be regular. An upload that is not the caller's or
/// does not exist is `not_found`, an expired one `upload_expired`, one that has not
/// received all its bytes `upload_incomplete`. A change to an item is told to every event
/// stream that may see it.
#[utoipa::path(
    post,
    path = "/items",
    operation_id = "commit_uploads",
    tag = "items",
    security(("device" = ["edit_items"])),
    request_body = CommitRequest,
    responses(
        (status = 201, description = "A new item was made", body = Committed),
        (status = 200, description = "The file was held already: `existing`, `restored` or `hidden`", body = Committed),
        (status = 409, description = "`too_many_pages`: more uploads than an item holds pages; `upload_incomplete`", body = ApiError),
        (status = "default", description = "The request failed; `upload_expired`", body = ApiError),
    ),
)]
pub async fn commit(
    State(state): State<AppState>,
    principal: Principal,
    Body(request): Body<CommitRequest>,
) -> Result<(StatusCode, Json<Committed>), ApiFailure> {
    let actor = Actor::from(&principal);
    let (user, device) = (principal.user.id, principal.device.id);
    let may_create = principal.can(Capability::CreateTagsAndCollections);

    let ids = named(&request.uploads, request.time_zone.as_deref())?;

    // Refused before anything is claimed: taking a claim stops a request that is writing
    // the upload, which a refusal must not do.
    verify(&state, user, &ids).await?;
    check_choices(&state, &request, may_create).await?;

    let committing = state.clone();
    let done = tracked(&state, async move {
        let by = By {
            actor,
            user,
            device,
            may_create,
        };
        run(committing, by, ids, request).await
    })
    .await?;
    let status = match done.committed.outcome {
        CommitOutcome::Added => StatusCode::CREATED,
        _ => StatusCode::OK,
    };
    Ok((status, Json(done.committed)))
}

/// Adds finished uploads of the caller's to an item that exists, as pages at its end, in the
/// order given.
///
/// Each page is pending at first: `GET /items/{id}` leaves it out, its state is `pending`,
/// and its file is served as the item's are. Once its file is read, converted when it is
/// outside the set, and its thumbnails made, and no page added before it is still being
/// judged, it joins the item: that sets the item's changed date and is told by
/// `items_changed`. A page whose file is refused goes by itself, told by `page_refused`, and
/// leaves the item as it was. No item that holds the same bytes is looked for. Every upload
/// named is consumed; a request refused leaves them all.
///
/// It needs `reshape` as well. An item that is gone, or that the caller may not see, is `not_found`; one in the Trash is
/// `invalid_request`; one that would have more than 1,000 pages (`hoard_api::ITEM_PAGES`),
/// its pending ones counted, is `too_many_pages`. The uploads are refused as a commit's are.
#[utoipa::path(
    post,
    path = "/items/{id}/pages",
    tag = "items",
    security(("device" = ["edit_items"])),
    params(("id" = ItemId, Path, description = "The item")),
    request_body = AddPages,
    responses(
        (status = 201, description = "The pages were added, and are pending", body = PagesAdded),
        (status = 409, description = "`too_many_pages`: the item would have more pages than one holds; `upload_incomplete`", body = ApiError),
        (status = "default", description = "The request failed; `upload_expired`", body = ApiError),
    ),
)]
pub async fn add_pages(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
    Body(request): Body<AddPages>,
) -> Result<(StatusCode, Json<PagesAdded>), ApiFailure> {
    let actor = Actor::from(&principal);
    let (user, device) = (principal.user.id, principal.device.id);
    let triages = principal.can(Capability::Triage);
    if !principal.can(Capability::Reshape) {
        return Err(ApiFailure::new(
            ErrorCode::Forbidden,
            "adding pages to an item needs the capability to reshape items",
        ));
    }
    let ids = named(&request.uploads, request.time_zone.as_deref())?;

    // Before anything is claimed, as for a commit.
    let more = ids.len();
    state
        .database
        .read(move |connection| ingest::check_room(connection, id, more, actor, triages))
        .await?;
    verify(&state, user, &ids).await?;

    let adding = state.clone();
    let pages = tracked(&state, async move {
        let placed = place(&adding, user, &ids).await?;
        let pages = placed.pages.clone();
        let written = adding
            .database
            .write(move |tx| {
                let addition = ingest::Addition {
                    item: id,
                    pages,
                    uploads: &ids,
                    time_zone: request.time_zone.as_deref(),
                    device: Some(device),
                };
                ingest::add_pages(tx, addition, actor, triages)
            })
            .await;
        drop(placed);
        Ok(written?)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(PagesAdded { pages })))
}

/// The uploads a request names, each once, at least one and no more than an item holds
/// pages; `time_zone` is one the server knows.
fn named(uploads: &[String], time_zone: Option<&str>) -> Result<Vec<UploadId>, ApiFailure> {
    let ids = uploads
        .iter()
        .map(|text| uploads::id_of(text))
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        return Err(ApiFailure::new(
            ErrorCode::InvalidRequest,
            "the request names at least one upload",
        ));
    }
    if ids.len() > ITEM_PAGES {
        return Err(ingest::Error::TooManyPages.into());
    }
    let sorted = in_order(&ids);
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(ApiFailure::new(
            ErrorCode::InvalidRequest,
            "an upload is named twice",
        ));
    }
    if let Some(name) = time_zone {
        ingest::check_time_zone(name)?;
    }
    Ok(ids)
}

/// The uploads in one fixed order, whatever the order they were named in.
fn in_order(ids: &[UploadId]) -> Vec<&UploadId> {
    let mut sorted: Vec<&UploadId> = ids.iter().collect();
    sorted.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    sorted
}

/// Runs `work` in a tracked task of its own, so that a request dropped meanwhile (its client
/// gone, or the drain's deadline passed) still finishes, and shutdown waits for it before
/// closing the database.
async fn tracked<T: Send + 'static>(
    state: &AppState,
    work: impl Future<Output = Result<T, ApiFailure>> + Send + 'static,
) -> Result<T, ApiFailure> {
    let guard = state.in_flight.enter();
    let task = tokio::spawn(async move {
        let _guard = guard;
        work.await
    });
    match task.await {
        Ok(done) => done,
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        // Only a runtime that is shutting down cancels the task.
        Err(_) => Err(crate::db::closed().into()),
    }
}

/// Who commits.
#[derive(Clone, Copy)]
struct By {
    actor: Actor,
    user: i64,
    device: i64,
    may_create: bool,
}

/// Every upload is the caller's, unexpired and whole; the rows if so.
async fn verify(
    state: &AppState,
    user: i64,
    ids: &[UploadId],
) -> Result<Vec<rows::Row>, ApiFailure> {
    let found = {
        let ids = ids.to_vec();
        state
            .database
            .read(move |connection| {
                ids.iter()
                    .map(|id| rows::find(connection, user, id))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await?
    };
    let now = crate::accounts::now();
    let mut rows_found = Vec::new();
    for (id, row) in ids.iter().zip(found) {
        let row = row.ok_or_else(uploads::not_found)?;
        if row.expires_at <= now {
            return Err(ApiFailure::new(
                ErrorCode::UploadExpired,
                "an upload is past its time and is being deleted",
            ));
        }
        if row.blob_id.is_none() {
            let offset = state.uploads.offset(id).map_err(uploads::file_failed)?;
            if i64::try_from(offset).map_or(true, |offset| offset < row.length) {
                return Err(ApiFailure::new(
                    ErrorCode::UploadIncomplete,
                    "an upload has not received all its bytes",
                ));
            }
        }
        rows_found.push(row);
    }
    Ok(rows_found)
}

/// The tags and collections can be applied.
async fn check_choices(
    state: &AppState,
    request: &CommitRequest,
    may_create: bool,
) -> Result<(), ApiFailure> {
    let (tags, collections) = (request.tags.clone(), request.collections.clone());
    state
        .database
        .read(move |connection| ingest::check(connection, &tags, &collections, may_create))
        .await?;
    Ok(())
}

/// The commit from the claims on.
async fn run(
    state: AppState,
    by: By,
    ids: Vec<UploadId>,
    request: CommitRequest,
) -> Result<ingest::Done, ApiFailure> {
    let By {
        actor,
        user,
        device,
        may_create,
    } = by;
    let placed = place(&state, user, &ids).await?;
    let pages = placed.pages.clone();

    let written = state
        .write_and_publish(
            {
                let (ids, tags, collections, time_zone) = (
                    ids.clone(),
                    request.tags.clone(),
                    request.collections.clone(),
                    request.time_zone.clone(),
                );
                move |tx| {
                    ingest::commit(
                        tx,
                        ingest::Commit {
                            pages,
                            uploads: &ids,
                            tags: &tags,
                            collections: &collections,
                            may_create_tags: may_create,
                            time_zone: time_zone.as_deref(),
                            device: Some(device),
                        },
                        actor,
                    )
                }
            },
            move |events, done| {
                if done.made_tag {
                    events.tags_changed(Some(device));
                }
                let Some(change) = &done.change else { return };
                // A processing item, one just made among them, is announced once it is
                // ready, by the job that makes it so.
                if change.after.processing {
                    return;
                }
                let (places, hidden) = match &change.before {
                    Some(before) => (
                        places_of(before, &change.after),
                        before.sensitive && change.after.sensitive,
                    ),
                    None => (change.after.places(), change.after.sensitive),
                };
                events.items_changed(ItemsChange {
                    items: vec![change.item],
                    many: false,
                    places,
                    device: Some(device),
                    hidden,
                });
            },
        )
        .await;
    drop(placed);
    Ok(written?)
}

/// The files of a request's uploads, in the blob store.
struct Placed {
    /// One per upload, in the order given.
    pages: Vec<NewVersion>,
    /// Held until the write that names the blobs has ended.
    _pin: Pin,
    /// As long: nothing else writes or takes the uploads.
    _claims: Vec<Claim>,
}

/// Claims the uploads, which [`verify`] found whole, and moves their files into the blob
/// store.
async fn place(state: &AppState, user: i64, ids: &[UploadId]) -> Result<Placed, ApiFailure> {
    // Claimed in one fixed order, so that two requests naming the same uploads cannot each
    // wait for the other; held until the work ends.
    let mut claims = Vec::new();
    for id in in_order(ids) {
        claims.push(state.uploads.claim(id).await);
    }
    // Looked at again now that nothing is writing them.
    let rows_found = verify(state, user, ids).await?;

    // Hashed before the pin, since a large file takes long and a removal waiting for the
    // pin holds up every other commit. An upload with a `blob_id` is in the store already.
    let mut hashed = Vec::new();
    for (id, row) in ids.iter().zip(&rows_found) {
        hashed.push(match row.blob_id {
            Some(_) => None,
            None => match state.blobs.hash(&state.uploads.path(id)).await {
                Ok(hashed) => Some(hashed),
                Err(error) => return Err(not_stored(state, user, id, error).await),
            },
        });
    }

    // The bytes are stored before the row that names them commits, and no blob is
    // removed from the first one placed until that write has committed: a blob found
    // already stored is about to be named again. Recording `blob_id` on each upload row
    // right after placing keeps it protected and lets a failed commit be retried without
    // re-uploading.
    let pin = state.blobs.pin().await;
    let mut pages = Vec::new();
    for ((id, row), hashed) in ids.iter().zip(&rows_found).zip(hashed) {
        let (file_name, media_type) = ingest::file_of(&row.metadata);
        let blob = if let Some(blob_id) = row.blob_id {
            if state.blobs.local_path(&blob_id).is_none() {
                tracing::error!(
                    "upload {id} names adopted blob {blob_id}, which is missing from the blob store"
                );
                return Err(ApiFailure::new(
                    ErrorCode::Internal,
                    "the server failed; its log says why",
                ));
            }
            crate::blobs::Stored {
                id: blob_id,
                size: u64::try_from(row.length).expect("a length is never negative"),
            }
        } else {
            let hashed = hashed.expect("an upload with no blob was hashed above");
            match state.blobs.place(hashed).await {
                Ok(blob) => {
                    let save_id = id.clone();
                    let blob_id = blob.id;
                    if let Err(error) = state
                        .database
                        .write(move |tx| rows::set_blob(tx, &save_id, &blob_id))
                        .await
                    {
                        tracing::error!(
                            "could not record adopted blob {blob_id} on upload {id}: {error}"
                        );
                        forget(state, user, std::slice::from_ref(id)).await;
                        return Err(ApiFailure::new(
                            ErrorCode::Internal,
                            "the server failed; its log says why",
                        ));
                    }
                    blob
                }
                Err(error) => return Err(not_stored(state, user, id, error).await),
            }
        };
        pages.push(NewVersion {
            kind: ingest::kind_of(media_type.as_deref(), file_name.as_deref()),
            blob,
            file_name,
            media_type,
        });
    }
    Ok(Placed {
        pages,
        _pin: pin,
        _claims: claims,
    })
}

/// The answer when an upload's file could not be hashed or moved into the blob store. Its
/// row is deleted if the file is gone.
async fn not_stored(
    state: &AppState,
    user: i64,
    id: &UploadId,
    error: crate::blobs::Error,
) -> ApiFailure {
    tracing::error!("an upload could not be hashed or moved into the blob store: {error}");
    if !state.uploads.path(id).exists() {
        forget(state, user, std::slice::from_ref(id)).await;
    }
    ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
}

/// Deletes the rows of uploads whose files are gone.
async fn forget(state: &AppState, user: i64, ids: &[UploadId]) {
    let ids = ids.to_vec();
    let result = state
        .database
        .write(move |tx| {
            ids.iter()
                .try_for_each(|id| rows::delete(tx, user, id).map(drop))
        })
        .await;
    if let Err(error) = result {
        tracing::error!("could not delete the rows of uploads that were moved: {error}");
    }
}

/// Adds tags to an item and removes tags from it, all or none: `add` first, then
/// `remove`. A tag is named by ID or by a name or alias, ignoring case; a name no tag has
/// makes a tag at the root, which needs `create_tags_and_collections` as well. Adding a
/// tag the item carries, or removing one it does not, changes nothing. A change that
/// changes the item's tags sets its changed date and is told to every event stream that
/// may see the item. Answers the item's tags.
#[utoipa::path(
    patch,
    path = "/items/{id}/tags",
    operation_id = "change_item_tags",
    tag = "items",
    security(("device" = ["edit_items"])),
    params(("id" = ItemId, Path, description = "The item")),
    request_body = ItemTagsChange,
    responses(
        (status = 200, description = "The item's tags", body = Vec<TagRef>),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change_tags(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
    Body(change): Body<ItemTagsChange>,
) -> Result<Json<Vec<TagRef>>, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let may_triage = principal.can(Capability::Triage);
    let may_create = principal.can(Capability::CreateTagsAndCollections);
    let (_, _, tags) = state
        .write_and_publish(
            move |tx| {
                let item_state = items::state(tx, id, actor)?
                    .filter(|item| item.trashed_at.is_none() || may_triage)
                    .ok_or(tags::Error::NoSuchItem)?;
                let (changed, made) = tags::change_item_noting(tx, id, &change, actor, may_create)?;
                Ok::<_, tags::Error>((item_state, (changed, made), tags::of_item(tx, id)?))
            },
            move |events, (item_state, (changed, made), _)| {
                if *made {
                    events.tags_changed(Some(device));
                }
                if *changed && !item_state.processing {
                    events.items_changed(ItemsChange {
                        items: vec![id],
                        many: false,
                        places: item_state.places(),
                        device: Some(device),
                        hidden: item_state.sensitive,
                    });
                }
            },
        )
        .await?;
    Ok(Json(tags))
}

/// Sets and clears fields of an item, built-in and custom, each named by its key, all or
/// none: `clear` first, then `set`. The built-in keys that may be edited are `title`,
/// `description`, `artist`, `album`, `source`, `rating` and `date`. A key may appear once. The
/// source is any text. An empty string clears a text, title, description, artist, album or source
/// value. A change that changes something sets the item's changed date and is told to
/// every event stream that may see the item.
#[utoipa::path(
    patch,
    path = "/items/{id}/fields",
    operation_id = "change_item_fields",
    tag = "items",
    security(("device" = ["edit_items"])),
    params(("id" = ItemId, Path, description = "The item")),
    request_body = ItemFieldsChange,
    responses(
        (status = 204, description = "The item's fields are changed"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change_fields(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
    Body(change): Body<ItemFieldsChange>,
) -> Result<StatusCode, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let may_triage = principal.can(Capability::Triage);
    state
        .write_and_publish(
            move |tx| {
                let item_state = items::state(tx, id, actor)?
                    .filter(|item| item.trashed_at.is_none() || may_triage)
                    .ok_or(fields::Error::NoSuchItem)?;
                let changed = fields::change_item(tx, id, &change, actor, may_triage)?;
                Ok::<_, fields::Error>((item_state, changed))
            },
            move |events, (item_state, changed)| {
                if *changed && !item_state.processing {
                    events.items_changed(ItemsChange {
                        items: vec![id],
                        many: false,
                        places: item_state.places(),
                        device: Some(device),
                        hidden: item_state.sensitive,
                    });
                }
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes an item's state: puts it in the Inbox or takes it out, marks it sensitive or
/// not, moves it to the Trash or restores it. Every change given is made, or none. A
/// change that changes something is told to every event stream that may see the item.
#[utoipa::path(
    patch,
    path = "/items/{id}",
    operation_id = "change_item",
    tag = "items",
    security(("device" = ["triage"])),
    params(("id" = ItemId, Path, description = "The item")),
    request_body = ItemStateChange,
    responses(
        (status = 204, description = "The item is changed"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
    Body(change): Body<ItemStateChange>,
) -> Result<StatusCode, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    state
        .write_and_publish(
            move |tx| {
                // An item the actor does not see is not found, even when no change is asked.
                let before = items::state(tx, id, actor)?.ok_or(Error::NotFound)?;
                // Visibility is decided once, here: an item the caller marks sensitive stops
                // being visible to them, and the rest of their request still applies.
                let actor = Actor {
                    sees_sensitive: true,
                    ..actor
                };
                if let Some(inbox) = change.inbox {
                    items::set_inbox(tx, id, inbox, actor)?;
                }
                if let Some(sensitive) = change.sensitive {
                    items::set_sensitive(tx, id, sensitive, actor)?;
                }
                match change.trashed {
                    Some(true) => items::trash(tx, id, actor)?,
                    Some(false) => items::restore(tx, id, actor)?,
                    None => {}
                }
                let after = items::state(tx, id, actor)?.expect("the item was there at the start");
                Ok::<_, Error>((before, after))
            },
            move |events, (before, after)| {
                if before != after && !after.processing {
                    events.items_changed(ItemsChange {
                        items: vec![id],
                        many: false,
                        places: places_of(before, after),
                        device: Some(device),
                        hidden: before.sensitive && after.sensitive,
                    });
                }
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What a [`SelectionChange`] asks for.
#[derive(Debug)]
enum Asked {
    Over(Selection, Over),
    Restore(FieldRestore),
    Refile(Refile),
}

/// A change to every item of a selection.
#[derive(Debug)]
enum Over {
    State(Change),
    AddTag(TagChoice),
    RemoveTag(TagId),
    Field(FieldEdit),
    File(FileItems),
    Unfile(UnfileItems),
}

impl Asked {
    /// The one change `body` has, which needs a selection unless it is `restore` or
    /// `refile`.
    fn of(body: SelectionChange) -> Result<Asked, ApiFailure> {
        let invalid = |why| ApiFailure::new(ErrorCode::InvalidRequest, why);
        let SelectionChange {
            of,
            inbox,
            sensitive,
            trashed,
            add_tag,
            remove_tag,
            field,
            restore,
            file,
            unfile,
            refile,
        } = body;
        let mut changes = [
            inbox.map(|inbox| Over::State(Change::Inbox(inbox))),
            sensitive.map(|sensitive| Over::State(Change::Sensitive(sensitive))),
            trashed.map(|trashed| Over::State(Change::Trashed(trashed))),
            add_tag.map(Over::AddTag),
            remove_tag.map(Over::RemoveTag),
            field.map(Over::Field),
            file.map(Over::File),
            unfile.map(Over::Unfile),
        ]
        .into_iter()
        .flatten();
        let mut own = [restore.map(Asked::Restore), refile.map(Asked::Refile)]
            .into_iter()
            .flatten();
        match (changes.next(), changes.next(), own.next()) {
            (Some(change), None, None) => of
                .map(|of| Asked::Over(of, change))
                .ok_or_else(|| invalid("this change needs a selection, `of`")),
            (None, None, Some(asked)) if own.next().is_none() => match of {
                None => Ok(asked),
                Some(_) => Err(invalid(
                    "`restore` and `refile` name their own items, not `of`",
                )),
            },
            _ => Err(invalid(
                "a change over a selection is exactly one of inbox, sensitive, trashed, add_tag, \
                 remove_tag, field, restore, file, unfile and refile",
            )),
        }
    }

    /// The capability the change needs.
    fn needs(&self) -> Capability {
        match self {
            Asked::Over(_, Over::State(_)) => Capability::Triage,
            Asked::Over(
                _,
                Over::AddTag(_)
                | Over::RemoveTag(_)
                | Over::Field(_)
                | Over::File(_)
                | Over::Unfile(_),
            )
            | Asked::Restore(_)
            | Asked::Refile(_) => Capability::EditItems,
        }
    }
}

/// What a change over a selection did, as it is answered and told.
struct Done {
    changed: Changed,
    /// The tag given, and whether it was made.
    tag: Option<(TagRef, bool)>,
    was: Option<Option<Vec<FieldWas>>>,
    added: Option<Option<Vec<ItemId>>>,
    taken: Option<Option<Vec<ItemPosition>>>,
    moved: Option<Option<Vec<ItemPosition>>>,
}

impl From<Changed> for Done {
    fn from(changed: Changed) -> Self {
        Done {
            changed,
            tag: None,
            was: None,
            added: None,
            taken: None,
            moved: None,
        }
    }
}

impl From<Filed> for Done {
    fn from(filed: Filed) -> Self {
        Done {
            added: filed.added,
            taken: filed.taken,
            moved: filed.moved,
            ..filed.changed.into()
        }
    }
}

/// Changes one thing for every item of a selection, in one write, all or none. The body has
/// exactly one change and, with every change but `restore` and `refile`, `of`.
///
/// - `inbox`, `sensitive`, `trashed` (`triage`): puts the items in the Inbox or takes them
///   out, marks them sensitive or not, moves them to the Trash or restores them.
/// - `add_tag`, `remove_tag` (`edit_items`): gives the items a tag, or takes off one they
///   carry themselves. An ID that is no tag is `not_found`; a name no tag has makes a tag
///   at the root, which also needs `create_tags_and_collections`.
/// - `field` (`edit_items`): sets one field, built-in or custom, or clears it with null, and
///   answers the values it replaced. `title` and `description` are not taken.
/// - `restore` (`edit_items`): puts back the values a `field` change answered, whatever the
///   items hold now.
/// - `file` (`edit_items`): adds the items to a regular collection, in the order their grid
///   has them, and with `out_of` takes them out of another; answers `added`, `taken` with
///   the positions they had, and with `before` `moved`, the items renumbered to make room.
///   An `order` whose grid cannot be read does not refuse it: the items are added by ID.
/// - `unfile` (`edit_items`): takes the items out of a regular collection; answers `taken`.
/// - `refile` (`edit_items`): undoes those, or a reorder of a collection's items, by what
///   they answered: takes items out of one collection, and puts items at the positions they
///   had in each of others.
///
/// A collection that is none is `not_found`, with nothing applied.
///
/// The selection is resolved in the same write. Passed over, with no error and nothing in
/// the answer that says so: an item already as asked, an ID that is no item, and an item
/// the caller does not see, a trashed one for a caller without `triage` among them.
/// Everything in the Trash needs `triage`. Answers what it changed, so that the opposite
/// change over those items undoes it. The change is told to every event stream that may see
/// the items.
#[utoipa::path(
    patch,
    path = "/items",
    operation_id = "change_items",
    tag = "items",
    security(("device" = ["triage"]), ("device" = ["edit_items"])),
    request_body = SelectionChange,
    responses(
        (status = 200, description = "What was changed", body = ItemsChanged),
        (status = 409, description = "`result_changed`: the smart collection's query is another by now, and nothing is changed", body = ApiError),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change_items(
    State(state): State<AppState>,
    principal: Principal,
    Body(body): Body<SelectionChange>,
) -> Result<Json<ItemsChanged>, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let may_triage = principal.can(Capability::Triage);
    let may_create = principal.can(Capability::CreateTagsAndCollections);
    let asked = Asked::of(body)?;
    if !principal.can(asked.needs()) {
        return Err(ApiFailure::new(
            ErrorCode::Forbidden,
            "the caller's role does not carry the capability this change needs",
        ));
    }
    let done = state
        .write_and_publish(
            move |tx| {
                let (of, change) = match asked {
                    Asked::Over(of, change) => (of, change),
                    Asked::Restore(restore) => {
                        return Ok(fields::restore_over(tx, &restore, actor, may_triage)?.into());
                    }
                    Asked::Refile(refile) => {
                        return Ok(collections::refile(tx, &refile, actor, may_triage)?.into());
                    }
                };
                let over = selection::resolve(tx, &of, actor, may_triage)?;
                Ok::<Done, selection::Error>(match change {
                    Over::State(change) => selection::change_state(tx, over, change, actor)?.into(),
                    Over::AddTag(choice) => {
                        let (changed, tag, made) =
                            tags::add_over(tx, over, &choice, actor, may_create)?;
                        Done {
                            tag: Some((tag, made)),
                            ..changed.into()
                        }
                    }
                    Over::RemoveTag(tag) => tags::remove_over(tx, over, tag, actor)?.into(),
                    Over::Field(edit) => {
                        let (changed, was) = fields::set_over(tx, over, &edit, actor)?;
                        Done {
                            was: Some(was),
                            ..changed.into()
                        }
                    }
                    Over::File(file) => {
                        collections::file_over(tx, &of, over, &file, actor, may_triage)?.into()
                    }
                    Over::Unfile(unfile) => {
                        collections::unfile_over(tx, over, unfile.out_of, actor)?.into()
                    }
                })
            },
            move |events, done| {
                if matches!(done.tag, Some((_, true))) {
                    events.tags_changed(Some(device));
                }
                for notice in done.changed.notices(device) {
                    events.items_changed(notice);
                }
            },
        )
        .await?;
    Ok(Json(ItemsChanged {
        count: done.changed.count,
        changed: done.changed.ids,
        tag: done.tag.map(|(tag, _)| tag),
        was: done.was,
        added: done.added,
        taken: done.taken,
        moved: done.moved,
    }))
}

/// What the items of a selection have in common: how many the caller sees, the tags every
/// one of them carries itself, and for each field an edit over a selection takes whether
/// they hold no value, the same one, or different ones. It names no item, and no tag that
/// only some carry. The selection is read as `PATCH /api/items` reads it, and refused as
/// there.
#[utoipa::path(
    post,
    path = "/items/summary",
    operation_id = "summarise_items",
    tag = "items",
    security(("device" = ["view"])),
    request_body = SummaryRequest,
    responses(
        (status = 200, description = "What the items have in common", body = SelectionSummary),
        (status = 409, description = "`result_changed`: the smart collection's query is another by now", body = ApiError),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn summarise_items(
    State(state): State<AppState>,
    principal: Principal,
    Body(body): Body<SummaryRequest>,
) -> Result<Json<SelectionSummary>, ApiFailure> {
    let actor = Actor::from(&principal);
    let may_triage = principal.can(Capability::Triage);
    let summary = state
        .database
        .read(move |connection| {
            let of = selection::resolve(connection, &body.of, actor, may_triage)?;
            Ok::<_, selection::Error>(selection::summarise(connection, &of)?)
        })
        .await?;
    Ok(Json(summary))
}

impl From<items::Item> for Item {
    fn from(item: items::Item) -> Self {
        Item {
            id: item.id,
            kind: item.kind,
            page_count: item.page_count,
            title: item.title,
            description: item.description,
            artist: item.artist,
            album: item.album,
            source: item.source,
            rating: item.rating,
            content_at: item.content_at,
            inbox: item.inbox,
            sensitive: item.sensitive,
            processing: item.processing,
            trashed_at: item.trashed_at,
            added_at: item.added_at,
            added_by: item.added_by,
            added_by_name: None,
            changed_at: item.changed_at,
            changed_by: item.changed_by,
            changed_by_name: None,
            tags: Vec::new(),
            collections: Vec::new(),
            fields: Vec::new(),
            pages: item
                .pages
                .into_iter()
                .map(|page| hoard_api::Page {
                    id: page.id,
                    position: page.position,
                    versions: page
                        .versions
                        .into_iter()
                        .map(|version| hoard_api::Version {
                            id: version.id,
                            blob: version.blob.to_string(),
                            size: version.size,
                            is_default: version.is_default,
                            file_name: version.file_name,
                            media_type: version.media_type,
                            kind: version.kind,
                            width: version.width,
                            height: version.height,
                            duration_ms: version.duration_ms,
                            original: version.original,
                        })
                        .collect(),
                })
                .collect(),
            attachments: item
                .attachments
                .into_iter()
                .map(|attachment| hoard_api::Attachment {
                    id: attachment.id,
                    role: attachment.role,
                    blob: attachment.blob.to_string(),
                    size: attachment.size,
                    file_name: attachment.file_name,
                    media_type: attachment.media_type,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// No role carries `edit_items` without `triage`, so what each change needs is
    /// checked here and not through the API.
    #[test]
    fn a_change_over_a_selection_needs_its_own_capability() {
        let of = json!({"items": []});
        for (body, needs) in [
            (json!({"of": of, "inbox": true}), Capability::Triage),
            (json!({"of": of, "sensitive": true}), Capability::Triage),
            (json!({"of": of, "trashed": true}), Capability::Triage),
            (json!({"of": of, "add_tag": 1}), Capability::EditItems),
            (json!({"of": of, "remove_tag": 1}), Capability::EditItems),
            (
                json!({"of": of, "field": {"key": "rating", "value": 1}}),
                Capability::EditItems,
            ),
            (
                json!({"restore": {"key": "rating", "was": []}}),
                Capability::EditItems,
            ),
            (
                json!({"of": of, "file": {"into": 1}}),
                Capability::EditItems,
            ),
            (
                json!({"of": of, "unfile": {"out_of": 1}}),
                Capability::EditItems,
            ),
            (json!({"refile": {}}), Capability::EditItems),
        ] {
            let asked = Asked::of(serde_json::from_value(body.clone()).unwrap()).unwrap();
            assert_eq!(asked.needs(), needs, "{body}");
        }
    }
}
