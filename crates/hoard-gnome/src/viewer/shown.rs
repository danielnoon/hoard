//! What the viewer shows for the core's state and the file's, with no GTK
//! (docs/design/gnome-screens.md, The viewer and States).

use hoard_core::grid::{GridFailure, ItemKind};
use hoard_core::http::HttpError;
use hoard_core::shell::Abilities;
use hoard_core::viewer::{ViewerFile, ViewerItem, ViewerState, ViewerStatus};

use crate::item_states::{self, Change, Run, Sight, StateActions};
use crate::strings;

/// Where the fetch and decoding of the picture's file has got to, or the playing of a
/// video's or a sound's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    /// Nothing asked for: the file is not known yet, or the item has nothing to fetch.
    Idle,
    /// The picture is being fetched; the player waits for its stream, at the start or
    /// after a seek.
    Fetching,
    /// The picture is decoded; the player's stream flows.
    Decoded,
    /// The picture would not decode; this computer has no decoder for the stream.
    CouldNotDecode,
    /// The file could not be read.
    CouldNotFetch(FileFailure),
    /// The player failed for another reason than reading its file.
    CouldNotPlay,
}

/// Why a file could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileFailure {
    /// No connection, a time limit passed or the connection was lost.
    NoAnswer,
    DeviceRevoked,
    NotAllowed,
    Other,
}

impl FileFailure {
    /// Of an answer that is not the file.
    pub fn of_status(status: u16) -> FileFailure {
        match status {
            401 => FileFailure::DeviceRevoked,
            403 => FileFailure::NotAllowed,
            _ => FileFailure::Other,
        }
    }

    /// Of a request or a body that failed.
    pub fn of_error(error: &HttpError) -> FileFailure {
        match error {
            HttpError::Connect { .. }
            | HttpError::Timeout { .. }
            | HttpError::ConnectionLost { .. } => FileFailure::NoAnswer,
            HttpError::Cancelled | HttpError::Protocol { .. } | HttpError::Unexpected { .. } => {
                FileFailure::Other
            }
        }
    }

    /// The name it has in the details of the source element's error.
    pub fn name(self) -> &'static str {
        match self {
            FileFailure::NoAnswer => "no-answer",
            FileFailure::DeviceRevoked => "device-revoked",
            FileFailure::NotAllowed => "not-allowed",
            FileFailure::Other => "other",
        }
    }

    /// The failure of a [`name`](FileFailure::name); an unknown one is `Other`.
    pub fn of_name(name: &str) -> FileFailure {
        match name {
            "no-answer" => FileFailure::NoAnswer,
            "device-revoked" => FileFailure::DeviceRevoked,
            "not-allowed" => FileFailure::NotAllowed,
            _ => FileFailure::Other,
        }
    }

    /// The failure in a sentence.
    fn reason(self) -> &'static str {
        match self {
            FileFailure::NoAnswer => strings::grid_no_answer(),
            FileFailure::DeviceRevoked => strings::grid_device_revoked(),
            FileFailure::NotAllowed => strings::viewer_not_allowed(),
            FileFailure::Other => strings::viewer_file_failed(),
        }
    }
}

/// What stands where the media would be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// A picture: the file once decoded, the grid's thumbnail until then.
    Picture,
    /// A video or a sound with its player: until the first frame, the thumbnail fitted
    /// or the kind's icon; a sound keeps its own page.
    Playback,
    /// This computer has no decoder for the video's or sound's stream.
    CantPlay,
    /// The picture's bytes would not decode.
    CantShowImage,
    /// The item or its file could not be read.
    Failed {
        reason: &'static str,
        /// Whether to offer Try Again.
        can_retry: bool,
        /// Whether Try Again fetches the file again, rather than reads the item again.
        fetch: bool,
    },
    /// In the Trash, with Restore.
    Trashed,
    /// Deleted while open; `next` is the position of the item that followed it, if one
    /// did.
    Gone { next: Option<u64> },
}

/// Which of the header's buttons and the menu's entries there are: what the item read
/// says it is, and none on a state page.
/// Delete Permanently is there in the Trash alone, the `run` of its viewer, and the marks
/// of sensitivity nowhere in it; `sight` says which of them.
pub fn state_actions(
    state: &ViewerState,
    abilities: Abilities,
    sight: Sight,
    run: Run,
) -> StateActions {
    let item = state
        .item
        .as_ref()
        .filter(|_| matches!(state.status, ViewerStatus::Ready | ViewerStatus::Loading));
    let trashed = item.and_then(|item| item.trashed);
    let triage = abilities.triage;
    StateActions {
        // An item in the Trash may still be in the Inbox, but is restored first.
        triage: triage
            && trashed != Some(true)
            && item.is_some_and(|item| item.in_inbox == Some(true)),
        trash: triage && trashed == Some(false),
        restore: triage && trashed == Some(true),
        delete: abilities.delete_for_good && run == Run::Trash && trashed == Some(true),
        ..StateActions::default()
    }
    .with_marks(
        triage && run != Run::Trash && trashed == Some(false),
        sight,
        item_states::known(item.and_then(|item| item.sensitive)),
    )
}

/// The change the Delete key asks for where `offered` is what the keys do.
pub fn delete_key_change(offered: StateActions) -> Change {
    if offered.delete {
        Change::DeleteForGood
    } else {
        Change::Trash
    }
}

/// What the keys do: as [`state_actions`], but for an item not read yet, which they
/// take for what its `run` says, unless it has `left` it: one just restored is not
/// asked about.
pub fn key_actions(
    state: &ViewerState,
    abilities: Abilities,
    run: Run,
    left: bool,
) -> StateActions {
    let unread = state.status == ViewerStatus::Loading
        && state
            .item
            .as_ref()
            .is_some_and(|item| item.trashed.is_none());
    if unread {
        StateActions {
            triage: abilities.triage && run == Run::Inbox,
            trash: abilities.triage && run != Run::Trash,
            restore: false,
            delete: abilities.delete_for_good && run == Run::Trash && !left,
            ..StateActions::default()
        }
    } else {
        // No key marks sensitive.
        state_actions(state, abilities, Sight::NotGranted, run).with_marks(
            false,
            Sight::NotGranted,
            item_states::known(None),
        )
    }
}

/// The longer side of a sound's cover on its page, in logical pixels.
const COVER_SIDE: i32 = 240;

/// The size a cover of `width` by `height` pixels is shown at: whole, its longer side
/// [`COVER_SIDE`], a small one enlarged, and neither side under 1.
pub fn cover_size(width: i32, height: i32) -> (i32, i32) {
    let longer = f64::from(width.max(height).max(1));
    let side = |side: i32| {
        (f64::from(side) * f64::from(COVER_SIDE) / longer)
            .round()
            .max(1.0) as i32
    };
    (side(width), side(height))
}

/// Whether `kind` is shown as a picture.
pub fn is_picture(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Image | ItemKind::Animation)
}

/// The position of the item that followed one that is gone, for Next Item. The core
/// keeps the gone item at its position; the grid may or may not have dropped it from
/// its count yet. `count_before` is the count the viewer last saw while the item was
/// there: a smaller count now means the grid dropped it, so what followed it is at its
/// position; otherwise it is at the next one.
pub fn gone_next(state: &ViewerState, count_before: Option<u64>) -> Option<u64> {
    let (position, count) = (state.position?, state.count?);
    if count_before.is_some_and(|before| count < before) {
        return (position < count).then_some(position);
    }
    state.has_next.then_some(position + 1)
}

/// The page for a state of the core's viewer and of the picture's file; `count_before`
/// is [`gone_next`]'s.
pub fn page(state: &ViewerState, file: FileState, count_before: Option<u64>) -> Page {
    match &state.status {
        ViewerStatus::Trashed => Page::Trashed,
        ViewerStatus::Gone => Page::Gone {
            next: gone_next(state, count_before),
        },
        ViewerStatus::Failed { reason, can_retry } => Page::Failed {
            reason: reason_in_words(reason),
            can_retry: *can_retry,
            fetch: false,
        },
        ViewerStatus::Loading => match state.item.as_ref().map(|item| item.kind) {
            Some(ItemKind::Video | ItemKind::Audio) => Page::Playback,
            _ => Page::Picture,
        },
        ViewerStatus::Ready => match state.item.as_ref().map(|item| item.kind) {
            // A kind from a newer library.
            Some(ItemKind::Other) => Page::CantShowImage,
            Some(ItemKind::Video | ItemKind::Audio) => match file {
                FileState::CouldNotDecode => Page::CantPlay,
                FileState::CouldNotFetch(failure) => Page::Failed {
                    reason: failure.reason(),
                    can_retry: true,
                    fetch: true,
                },
                FileState::CouldNotPlay => Page::Failed {
                    reason: strings::viewer_playback_failed(),
                    can_retry: true,
                    fetch: true,
                },
                FileState::Idle | FileState::Fetching | FileState::Decoded => Page::Playback,
            },
            _ => match file {
                FileState::CouldNotDecode => Page::CantShowImage,
                FileState::CouldNotFetch(failure) => Page::Failed {
                    reason: failure.reason(),
                    can_retry: true,
                    fetch: true,
                },
                FileState::Idle
                | FileState::Fetching
                | FileState::Decoded
                | FileState::CouldNotPlay => Page::Picture,
            },
        },
    }
}

/// The picture's file to fetch for `state`: only a ready picture has one.
pub fn file_to_fetch(state: &ViewerState) -> Option<(&ViewerItem, &ViewerFile)> {
    if state.status != ViewerStatus::Ready {
        return None;
    }
    let item = state.item.as_ref()?;
    if !is_picture(item.kind) {
        return None;
    }
    Some((item, item.file.as_ref()?))
}

/// Whether an animation is playing or on its way, which hiding the window and the item's
/// going to the Trash stop.
pub fn animation_under_way(playing: bool, file: FileState, kind: Option<ItemKind>) -> bool {
    playing || (file == FileState::Fetching && kind == Some(ItemKind::Animation))
}

/// The video's or sound's file to play for `state`: only a ready one has one.
pub fn media_to_play(state: &ViewerState) -> Option<(&ViewerItem, &ViewerFile)> {
    if state.status != ViewerStatus::Ready {
        return None;
    }
    let item = state.item.as_ref()?;
    if !matches!(item.kind, ItemKind::Video | ItemKind::Audio) {
        return None;
    }
    Some((item, item.file.as_ref()?))
}

/// Whether the media is being waited for, which shows a spinner once it has taken more
/// than a second: a picture's file, or a video's or sound's stream at its start or
/// after a seek.
pub fn waiting(state: &ViewerState, file: FileState) -> bool {
    match page(state, file, None) {
        Page::Picture => {
            state.status == ViewerStatus::Loading
                || file == FileState::Fetching
                || (file == FileState::Idle && file_to_fetch(state).is_some())
        }
        Page::Playback => {
            state.status == ViewerStatus::Loading
                || matches!(file, FileState::Idle | FileState::Fetching)
        }
        _ => false,
    }
}

/// Whether the back gesture is withheld: only while the picture is shown and zoomed in
/// (`fits` is the zoom's, `None` while there is no picture).
pub fn can_pop(page: Page, fits: Option<bool>) -> bool {
    page != Page::Picture || fits.unwrap_or(true)
}

/// Whether the header and the controls hide after three seconds: over a picture, and
/// over a video while it plays; not while it is paused, on a state page or the
/// other-kind page, nor over a sound.
pub fn hides_chrome(page: Page, kind: Option<ItemKind>, playing: bool) -> bool {
    match page {
        Page::Picture => true,
        Page::Playback => kind == Some(ItemKind::Video) && playing,
        _ => false,
    }
}

/// Whether the play glyph is over the media: the picture shown is an animation that is
/// paused. `paused` is the animation's, `None` while there is none.
pub fn play_glyph(page: Page, paused: Option<bool>) -> bool {
    page == Page::Picture && paused == Some(true)
}

/// Whether the zoom's three buttons are shown.
pub fn zoom_buttons(page: Page) -> bool {
    page == Page::Picture
}

/// The header's title: the item's title or file name, else its kind's word.
pub fn title(item: Option<&ViewerItem>) -> String {
    let Some(item) = item else {
        return String::new();
    };
    item.title
        .clone()
        .filter(|title| !title.is_empty())
        .or_else(|| {
            item.file
                .as_ref()
                .and_then(|file| file.file_name.clone())
                .filter(|name| !name.is_empty())
        })
        .unwrap_or_else(|| kind_word(item.kind).to_owned())
}

/// What a kind is called, for an item with no name.
pub fn kind_word(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Image | ItemKind::Animation => strings::viewer_kind_image(),
        ItemKind::Video => strings::viewer_kind_video(),
        ItemKind::Audio => strings::viewer_kind_sound(),
        ItemKind::Other => strings::viewer_kind_file(),
    }
}

/// "12 of 1204", under the title; none for an item shown by itself.
pub fn position_line(state: &ViewerState) -> Option<String> {
    let (position, count) = (state.position? + 1, state.count?);
    Some(strings::viewer_position(
        &position.to_string(),
        &count.to_string(),
    ))
}

/// A failure of the read in a sentence.
fn reason_in_words(failure: &GridFailure) -> &'static str {
    match failure {
        GridFailure::NoAnswer => strings::grid_no_answer(),
        GridFailure::NotAllowed => strings::viewer_not_allowed(),
        GridFailure::DeviceRevoked => strings::grid_device_revoked(),
        GridFailure::Gone
        | GridFailure::SavedQueryWrong
        | GridFailure::Refused { .. }
        | GridFailure::Failed { .. } => strings::viewer_failed(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::http::{HttpMethod, HttpRequest};

    fn file(name: Option<&str>) -> ViewerFile {
        ViewerFile {
            request: HttpRequest::new(HttpMethod::Get, "http://hoard/file"),
            file_name: name.map(str::to_owned),
            media_type: None,
            type_name: None,
            size: 10,
            width: Some(4),
            height: Some(3),
            duration_ms: None,
        }
    }

    fn item(kind: ItemKind, title: Option<&str>, name: Option<&str>) -> ViewerItem {
        ViewerItem {
            id: "1".to_owned(),
            kind,
            title: title.map(str::to_owned),
            thumbnail: None,
            file: Some(file(name)),
            subtitles: Vec::new(),
            cover: None,
            original: None,
            in_inbox: Some(true),
            trashed: Some(false),
            sensitive: Some(false),
        }
    }

    fn state(item: Option<ViewerItem>, status: ViewerStatus) -> ViewerState {
        ViewerState {
            position: Some(11),
            count: Some(1204),
            tile: Some(11),
            tile_after: Some(11),
            has_previous: true,
            has_next: true,
            item,
            status,
            details: None,
        }
    }

    fn ready(kind: ItemKind) -> ViewerState {
        state(Some(item(kind, None, None)), ViewerStatus::Ready)
    }

    #[test]
    fn an_animation_is_under_way_while_it_plays_or_is_fetched() {
        let still = Some(ItemKind::Image);
        let animation = Some(ItemKind::Animation);
        assert!(animation_under_way(true, FileState::Decoded, animation));
        assert!(animation_under_way(false, FileState::Fetching, animation));
        assert!(!animation_under_way(false, FileState::Decoded, animation));
        assert!(!animation_under_way(false, FileState::Fetching, still));
        assert!(!animation_under_way(false, FileState::Idle, None));
    }

    #[test]
    fn the_title_is_the_title_then_the_file_name_then_the_kinds_word() {
        assert_eq!(
            title(Some(&item(ItemKind::Image, Some("Otter"), Some("a.png")))),
            "Otter"
        );
        assert_eq!(
            title(Some(&item(ItemKind::Image, None, Some("a.png")))),
            "a.png"
        );
        assert_eq!(title(Some(&item(ItemKind::Image, Some(""), None))), "Image");
        assert_eq!(title(Some(&item(ItemKind::Video, None, None))), "Video");
        assert_eq!(title(Some(&item(ItemKind::Audio, None, None))), "Sound");
        assert_eq!(title(Some(&item(ItemKind::Other, None, None))), "File");
        assert_eq!(title(None), "");
    }

    #[test]
    fn the_position_counts_from_one_with_the_digits_ungrouped() {
        assert_eq!(
            position_line(&ready(ItemKind::Image)).as_deref(),
            Some("12 of 1204")
        );
        let mut alone = ready(ItemKind::Image);
        alone.position = None;
        alone.count = None;
        assert_eq!(position_line(&alone), None);
    }

    #[test]
    fn a_picture_waits_for_its_file_and_then_shows_it() {
        let state = ready(ItemKind::Image);
        assert_eq!(page(&state, FileState::Fetching, None), Page::Picture);
        assert!(waiting(&state, FileState::Fetching));
        assert!(waiting(&state, FileState::Idle));
        assert_eq!(page(&state, FileState::Decoded, None), Page::Picture);
        assert!(!waiting(&state, FileState::Decoded));
    }

    #[test]
    fn an_item_being_read_shows_its_thumbnail_and_waits() {
        let state = state(
            Some(item(ItemKind::Image, None, None)),
            ViewerStatus::Loading,
        );
        assert_eq!(page(&state, FileState::Idle, None), Page::Picture);
        assert!(waiting(&state, FileState::Idle));
    }

    #[test]
    fn bytes_that_would_not_decode_are_cant_show() {
        assert_eq!(
            page(&ready(ItemKind::Image), FileState::CouldNotDecode, None),
            Page::CantShowImage
        );
    }

    #[test]
    fn the_play_glyph_shows_over_a_paused_animation_only() {
        assert!(play_glyph(Page::Picture, Some(true)));
        assert!(!play_glyph(Page::Picture, Some(false)));
        assert!(!play_glyph(Page::Picture, None));
        assert!(!play_glyph(Page::Trashed, Some(true)));
        assert!(!play_glyph(Page::Playback, Some(true)));
    }

    #[test]
    fn a_cover_is_whole_with_its_longer_side_240() {
        assert_eq!(cover_size(1000, 1000), (240, 240));
        assert_eq!(cover_size(1600, 900), (240, 135));
        assert_eq!(cover_size(900, 1600), (135, 240));
        // A small one is enlarged.
        assert_eq!(cover_size(60, 30), (240, 120));
        assert_eq!(cover_size(10_000, 3), (240, 1));
        assert_eq!(cover_size(1, 10_000), (1, 240));
    }

    #[test]
    fn a_failed_fetch_says_why_and_offers_to_fetch_again() {
        for (failure, reason) in [
            (FileFailure::NoAnswer, "The library did not answer"),
            (
                FileFailure::DeviceRevoked,
                "This device is no longer allowed in this library",
            ),
            (
                FileFailure::NotAllowed,
                "This library does not let you see this item",
            ),
            (FileFailure::Other, "The file could not be loaded"),
        ] {
            for kind in [ItemKind::Animation, ItemKind::Video, ItemKind::Audio] {
                assert_eq!(
                    page(&ready(kind), FileState::CouldNotFetch(failure), None),
                    Page::Failed {
                        reason,
                        can_retry: true,
                        fetch: true
                    },
                    "{kind:?}"
                );
            }
        }
    }

    #[test]
    fn a_failure_is_told_by_the_status_or_the_error() {
        assert_eq!(FileFailure::of_status(401), FileFailure::DeviceRevoked);
        assert_eq!(FileFailure::of_status(403), FileFailure::NotAllowed);
        for status in [200, 404, 416, 500, 503] {
            assert_eq!(FileFailure::of_status(status), FileFailure::Other);
        }
        let detail = String::new;
        for error in [
            HttpError::Connect { detail: detail() },
            HttpError::Timeout { detail: detail() },
            HttpError::ConnectionLost { detail: detail() },
        ] {
            assert_eq!(FileFailure::of_error(&error), FileFailure::NoAnswer);
        }
        for error in [
            HttpError::Cancelled,
            HttpError::Protocol { detail: detail() },
            HttpError::Unexpected { detail: detail() },
        ] {
            assert_eq!(FileFailure::of_error(&error), FileFailure::Other);
        }
    }

    #[test]
    fn a_failures_name_reads_back_and_an_unknown_one_is_other() {
        for failure in [
            FileFailure::NoAnswer,
            FileFailure::DeviceRevoked,
            FileFailure::NotAllowed,
            FileFailure::Other,
        ] {
            assert_eq!(FileFailure::of_name(failure.name()), failure);
        }
        assert_eq!(FileFailure::of_name("unheard-of"), FileFailure::Other);
    }

    #[test]
    fn a_failed_read_gives_its_reason_and_reads_again() {
        let failed = state(
            None,
            ViewerStatus::Failed {
                reason: GridFailure::NoAnswer,
                can_retry: true,
            },
        );
        assert_eq!(
            page(&failed, FileState::Idle, None),
            Page::Failed {
                reason: "The library did not answer",
                can_retry: true,
                fetch: false
            }
        );
    }

    #[test]
    fn a_gone_item_offers_the_next_or_the_grid() {
        let mut gone = state(None, ViewerStatus::Gone);
        assert_eq!(
            page(&gone, FileState::Idle, None),
            Page::Gone { next: Some(12) }
        );
        gone.has_next = false;
        assert_eq!(
            page(&gone, FileState::Idle, None),
            Page::Gone { next: None }
        );
    }

    #[test]
    fn an_item_in_the_trash_has_its_own_page() {
        let trashed = state(
            Some(item(ItemKind::Video, None, None)),
            ViewerStatus::Trashed,
        );
        assert_eq!(page(&trashed, FileState::Decoded, None), Page::Trashed);
        assert!(!waiting(&trashed, FileState::Idle));
        assert!(!hides_chrome(Page::Trashed, Some(ItemKind::Video), true));
    }

    fn triager(triage: bool) -> Abilities {
        Abilities {
            add: false,
            make_collection: false,
            see_trash: triage,
            administer: false,
            edit: false,
            make_tags: false,
            triage,
            delete_for_good: false,
        }
    }

    fn both(triage: bool, trash: bool) -> StateActions {
        StateActions {
            triage,
            trash,
            restore: false,
            delete: false,
            ..StateActions::default()
        }
    }

    /// Without the marks of sensitivity, which have a test of their own.
    fn state_actions(state: &ViewerState, abilities: Abilities, run: Run) -> StateActions {
        let mut actions = super::state_actions(state, abilities, Sight::NotGranted, run);
        actions.hide_as_sensitive = false;
        actions
    }

    #[test]
    fn the_viewers_marks_are_by_run_role_sight_and_what_the_item_says() {
        let marks = |state: &ViewerState, who, sight, run| {
            let o = super::state_actions(state, who, sight, run);
            (o.mark_sensitive, o.hide_as_sensitive, o.mark_not_sensitive)
        };
        let mut state = ready(ItemKind::Image);
        let (may, may_not) = (triager(true), triager(false));
        for (sensitive, seen) in [
            (Some(false), (true, false, false)),
            (Some(true), (false, false, true)),
            (None, (true, false, true)),
        ] {
            state.item.as_mut().unwrap().sensitive = sensitive;
            for run in [Run::Inbox, Run::Elsewhere] {
                assert_eq!(marks(&state, may, Sight::Sees, run), seen);
                for sight in [Sight::TurnedOff, Sight::NotGranted] {
                    assert_eq!(marks(&state, may, sight, run), (false, true, false));
                }
                assert_eq!(
                    marks(&state, may_not, Sight::Sees, run),
                    (false, false, false)
                );
            }
            assert_eq!(
                marks(&state, may, Sight::Sees, Run::Trash),
                (false, false, false)
            );
        }
        state.item.as_mut().unwrap().trashed = Some(true);
        assert_eq!(
            marks(&state, may, Sight::Sees, Run::Elsewhere),
            (false, false, false)
        );
    }

    fn restore_alone() -> StateActions {
        StateActions {
            restore: true,
            ..StateActions::default()
        }
    }

    #[test]
    fn the_viewer_offers_by_what_the_item_says_and_the_role() {
        let mut state = ready(ItemKind::Image);
        assert_eq!(
            state_actions(&state, triager(true), Run::Elsewhere),
            both(true, true)
        );
        assert_eq!(
            state_actions(&state, triager(false), Run::Elsewhere),
            both(false, false)
        );
        state.item.as_mut().unwrap().in_inbox = Some(false);
        assert_eq!(
            state_actions(&state, triager(true), Run::Elsewhere),
            both(false, true)
        );
        state.item.as_mut().unwrap().trashed = Some(true);
        assert_eq!(
            state_actions(&state, triager(true), Run::Elsewhere),
            restore_alone()
        );
        assert_eq!(
            state_actions(&state, triager(false), Run::Elsewhere),
            both(false, false)
        );
        // In the Trash and never triaged: still Restore alone.
        state.item.as_mut().unwrap().in_inbox = Some(true);
        assert_eq!(
            state_actions(&state, triager(true), Run::Elsewhere),
            restore_alone()
        );
        // Read again after an edit, it still says.
        let mut loading = ready(ItemKind::Image);
        loading.status = ViewerStatus::Loading;
        assert_eq!(
            state_actions(&loading, triager(true), Run::Elsewhere),
            both(true, true)
        );
        for status in [
            ViewerStatus::Gone,
            ViewerStatus::Trashed,
            ViewerStatus::Failed {
                reason: GridFailure::NoAnswer,
                can_retry: true,
            },
        ] {
            let mut state = ready(ItemKind::Image);
            state.status = status;
            assert_eq!(
                state_actions(&state, triager(true), Run::Elsewhere),
                both(false, false)
            );
            assert_eq!(
                key_actions(&state, triager(true), Run::Inbox, false),
                both(false, false)
            );
        }
    }

    #[test]
    fn before_the_item_is_read_the_keys_go_by_the_place() {
        let mut unread = ready(ItemKind::Image);
        unread.status = ViewerStatus::Loading;
        let item = unread.item.as_mut().unwrap();
        item.in_inbox = None;
        item.trashed = None;
        assert_eq!(
            state_actions(&unread, triager(true), Run::Elsewhere),
            both(false, false)
        );
        assert_eq!(
            key_actions(&unread, triager(true), Run::Inbox, false),
            both(true, true)
        );
        assert_eq!(
            key_actions(&unread, triager(true), Run::Elsewhere, false),
            both(false, true)
        );
        assert_eq!(
            key_actions(&unread, triager(false), Run::Inbox, false),
            both(false, false)
        );
        assert_eq!(
            key_actions(&unread, triager(true), Run::Trash, false),
            both(false, false)
        );
        // Once it is read, the item says, whatever the place.
        let read = ready(ItemKind::Image);
        assert_eq!(
            key_actions(&read, triager(true), Run::Elsewhere, false),
            both(true, true)
        );
    }

    #[test]
    fn delete_permanently_is_offered_to_an_admin_on_a_trashed_item_in_the_trash() {
        let admin = Abilities {
            delete_for_good: true,
            ..triager(true)
        };
        let mut state = ready(ItemKind::Image);
        state.item.as_mut().unwrap().trashed = Some(true);
        let both_in_the_trash = StateActions {
            delete: true,
            ..restore_alone()
        };
        for actions in [state_actions, |s: &ViewerState, a, r| {
            key_actions(s, a, r, false)
        }] {
            assert_eq!(actions(&state, admin, Run::Trash), both_in_the_trash);
            assert_eq!(actions(&state, triager(true), Run::Trash), restore_alone());
            for run in [Run::Inbox, Run::Elsewhere] {
                assert!(!actions(&state, admin, run).delete);
            }
        }
        // A restored item, stepped back to, is moved to the Trash again.
        state.item.as_mut().unwrap().trashed = Some(false);
        let restored = key_actions(&state, admin, Run::Trash, false);
        assert!(restored.trash && !restored.delete);
        // Not read yet: the Trash's viewer takes it to be in the Trash.
        state.status = ViewerStatus::Loading;
        state.item.as_mut().unwrap().trashed = None;
        assert!(key_actions(&state, admin, Run::Trash, false).delete);
        assert!(!key_actions(&state, triager(true), Run::Trash, false).delete);
        assert!(!key_actions(&state, admin, Run::Elsewhere, false).delete);
        assert!(!state_actions(&state, admin, Run::Trash).delete);
        // Restored from this viewer and not read again: nothing to delete for good.
        assert!(!key_actions(&state, admin, Run::Trash, true).delete);
        // A state page has none of it.
        state.status = ViewerStatus::Trashed;
        state.item.as_mut().unwrap().trashed = Some(true);
        assert!(!key_actions(&state, admin, Run::Trash, false).delete);
    }

    #[test]
    fn the_delete_key_asks_to_delete_for_good_where_that_is_offered() {
        let delete = StateActions {
            delete: true,
            ..restore_alone()
        };
        assert_eq!(delete_key_change(delete), Change::DeleteForGood);
        // Elsewhere it is Move to Trash, which does nothing where that is not offered.
        for offered in [both(true, true), restore_alone(), StateActions::default()] {
            assert_eq!(delete_key_change(offered), Change::Trash);
        }
    }

    #[test]
    fn other_kinds_and_media_have_pages_of_their_own_and_nothing_to_fetch() {
        assert_eq!(
            page(&ready(ItemKind::Other), FileState::Idle, None),
            Page::CantShowImage
        );
        assert_eq!(
            page(&ready(ItemKind::Video), FileState::Idle, None),
            Page::Playback
        );
        assert_eq!(
            page(&ready(ItemKind::Audio), FileState::Idle, None),
            Page::Playback
        );
        assert!(file_to_fetch(&ready(ItemKind::Video)).is_none());
        assert!(file_to_fetch(&ready(ItemKind::Other)).is_none());
        assert!(file_to_fetch(&ready(ItemKind::Image)).is_some());
        assert!(file_to_fetch(&state(None, ViewerStatus::Loading)).is_none());
    }

    #[test]
    fn a_ready_video_or_sound_is_played_and_a_picture_or_other_file_is_not() {
        assert!(media_to_play(&ready(ItemKind::Video)).is_some());
        assert!(media_to_play(&ready(ItemKind::Audio)).is_some());
        assert!(media_to_play(&ready(ItemKind::Image)).is_none());
        assert!(media_to_play(&ready(ItemKind::Other)).is_none());
        let loading = state(
            Some(item(ItemKind::Video, None, None)),
            ViewerStatus::Loading,
        );
        assert!(media_to_play(&loading).is_none());
    }

    #[test]
    fn a_video_waits_until_its_stream_flows() {
        let video = ready(ItemKind::Video);
        assert!(waiting(&video, FileState::Idle));
        assert!(waiting(&video, FileState::Fetching));
        assert!(!waiting(&video, FileState::Decoded));
        assert!(!waiting(&video, FileState::CouldNotDecode));
    }

    #[test]
    fn a_stream_with_no_decoder_is_cant_play_and_another_failure_offers_to_try_again() {
        let video = ready(ItemKind::Video);
        assert_eq!(
            page(&video, FileState::CouldNotDecode, None),
            Page::CantPlay
        );
        assert_eq!(
            page(&ready(ItemKind::Audio), FileState::CouldNotDecode, None),
            Page::CantPlay
        );
        assert_eq!(
            page(&video, FileState::CouldNotFetch(FileFailure::Other), None),
            Page::Failed {
                reason: strings::viewer_file_failed(),
                can_retry: true,
                fetch: true
            }
        );
        assert_eq!(
            page(&video, FileState::CouldNotPlay, None),
            Page::Failed {
                reason: strings::viewer_playback_failed(),
                can_retry: true,
                fetch: true
            }
        );
    }

    /// A gone item as the core sends it: the item still there, the status Gone.
    fn gone(position: u64, count: u64) -> ViewerState {
        let mut gone = state(Some(item(ItemKind::Image, None, None)), ViewerStatus::Gone);
        gone.position = Some(position);
        gone.count = Some(count);
        gone.has_previous = position > 0;
        gone.has_next = position + 1 < count;
        gone
    }

    #[test]
    fn next_item_goes_to_what_followed_a_gone_item_while_the_grid_still_counts_it() {
        // A, B, C, D viewing B (position 1), trashed: the grid still has four.
        assert_eq!(gone_next(&gone(1, 4), Some(4)), Some(2));
        assert_eq!(gone_next(&gone(1, 4), None), Some(2));
    }

    #[test]
    fn next_item_goes_to_its_own_position_once_the_grid_dropped_the_gone_item() {
        // The grid now has A, C, D: C is at position 1, and "next" would skip it.
        assert_eq!(gone_next(&gone(1, 3), Some(4)), Some(1));
        // A, B, C viewing B, trashed: A, C.
        assert_eq!(gone_next(&gone(1, 2), Some(3)), Some(1));
    }

    #[test]
    fn back_to_the_grid_shows_only_when_nothing_followed() {
        // A, B, C viewing C: the grid still counts it, or has dropped it.
        assert_eq!(gone_next(&gone(2, 3), Some(3)), None);
        assert_eq!(gone_next(&gone(2, 2), Some(3)), None);
        assert_eq!(
            page(&gone(2, 2), FileState::Idle, Some(3)),
            Page::Gone { next: None }
        );
        assert_eq!(
            page(&gone(1, 2), FileState::Idle, Some(3)),
            Page::Gone { next: Some(1) }
        );
    }

    #[test]
    fn a_failed_read_with_an_item_present_shows_the_failure() {
        let failed = state(
            Some(item(ItemKind::Image, None, None)),
            ViewerStatus::Failed {
                reason: GridFailure::NotAllowed,
                can_retry: false,
            },
        );
        assert_eq!(
            page(&failed, FileState::Fetching, None),
            Page::Failed {
                reason: "This library does not let you see this item",
                can_retry: false,
                fetch: false
            }
        );
    }

    #[test]
    fn a_video_being_read_shows_its_poster_and_not_the_pictures_zoom() {
        let loading = state(
            Some(item(ItemKind::Video, None, None)),
            ViewerStatus::Loading,
        );
        let page = page(&loading, FileState::Idle, None);
        assert_eq!(page, Page::Playback);
        assert!(!zoom_buttons(page));
        assert!(zoom_buttons(Page::Picture));
    }

    #[test]
    fn the_back_gesture_is_withheld_only_while_the_picture_is_shown_zoomed_in() {
        assert!(!can_pop(Page::Picture, Some(false)));
        assert!(can_pop(Page::Picture, Some(true)));
        assert!(can_pop(Page::Picture, None));
        // A zoom that outlives its page, such as a failed read over a zoomed picture.
        assert!(can_pop(Page::CantShowImage, Some(false)));
        assert!(can_pop(Page::Playback, Some(false)));
        assert!(can_pop(Page::Gone { next: None }, Some(false)));
    }

    #[test]
    fn the_header_and_controls_hide_over_a_picture_or_a_playing_video_only() {
        assert!(hides_chrome(Page::Picture, Some(ItemKind::Image), false));
        assert!(hides_chrome(Page::Playback, Some(ItemKind::Video), true));
        assert!(!hides_chrome(Page::Playback, Some(ItemKind::Video), false));
        assert!(!hides_chrome(Page::Playback, Some(ItemKind::Audio), true));
        assert!(!hides_chrome(Page::CantPlay, Some(ItemKind::Video), false));
        assert!(!hides_chrome(
            Page::CantShowImage,
            Some(ItemKind::Image),
            false
        ));
        assert!(!hides_chrome(Page::Gone { next: None }, None, false));
        let failed = Page::Failed {
            reason: "",
            can_retry: true,
            fetch: false,
        };
        assert!(!hides_chrome(failed, None, true));
    }
}
