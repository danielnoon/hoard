//! What the viewer shows for the core's state and the file's, with no GTK
//! (docs/design/gnome-screens.md, The viewer and States).

use hoard_core::grid::{GridFailure, ItemKind};
use hoard_core::viewer::{ViewerFile, ViewerItem, ViewerState, ViewerStatus};

use crate::strings;

/// Where the fetch and decoding of the picture's file has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    /// Nothing asked for: the file is not known yet, or the item has no picture to fetch.
    Idle,
    Fetching,
    Decoded,
    CouldNotDecode,
    CouldNotFetch,
}

/// What stands where the media would be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// A picture: the file once decoded, the grid's thumbnail until then.
    Picture,
    /// A video or a sound, until playback is built: the thumbnail fitted, or the kind's
    /// icon.
    Poster,
    /// The picture's bytes would not decode.
    CantShowImage,
    /// A file of no first-class kind.
    OtherKind,
    /// The item or its file could not be read.
    Failed {
        reason: &'static str,
        /// Whether to offer Try Again.
        can_retry: bool,
        /// Whether Try Again fetches the file again, rather than reads the item again.
        fetch: bool,
    },
    /// Deleted while open; `next` is whether the grid has an item after it.
    Gone { next: bool },
}

/// Whether `kind` is shown as a picture.
pub fn is_picture(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Image | ItemKind::Animation)
}

/// The page for a state of the core's viewer and of the picture's file.
pub fn page(state: &ViewerState, file: FileState) -> Page {
    match &state.status {
        ViewerStatus::Gone => Page::Gone {
            next: state.has_next,
        },
        ViewerStatus::Failed { reason, can_retry } => Page::Failed {
            reason: reason_in_words(reason),
            can_retry: *can_retry,
            fetch: false,
        },
        ViewerStatus::Loading => Page::Picture,
        ViewerStatus::Ready => match state.item.as_ref().map(|item| item.kind) {
            Some(ItemKind::Other) => Page::OtherKind,
            Some(ItemKind::Video | ItemKind::Audio) => Page::Poster,
            _ => match file {
                FileState::CouldNotDecode => Page::CantShowImage,
                FileState::CouldNotFetch => Page::Failed {
                    reason: strings::viewer_file_failed(),
                    can_retry: true,
                    fetch: true,
                },
                FileState::Idle | FileState::Fetching | FileState::Decoded => Page::Picture,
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

/// Whether the media is being waited for, which shows a spinner once it has taken more
/// than a second.
pub fn waiting(state: &ViewerState, file: FileState) -> bool {
    match page(state, file) {
        Page::Picture => {
            state.status == ViewerStatus::Loading
                || file == FileState::Fetching
                || (file == FileState::Idle && file_to_fetch(state).is_some())
        }
        _ => false,
    }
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
    Some(strings::viewer_position(state.position? + 1, state.count?))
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
        }
    }

    fn state(item: Option<ViewerItem>, status: ViewerStatus) -> ViewerState {
        ViewerState {
            position: Some(11),
            count: Some(1204),
            tile: Some(11),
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
        assert_eq!(page(&state, FileState::Fetching), Page::Picture);
        assert!(waiting(&state, FileState::Fetching));
        assert!(waiting(&state, FileState::Idle));
        assert_eq!(page(&state, FileState::Decoded), Page::Picture);
        assert!(!waiting(&state, FileState::Decoded));
    }

    #[test]
    fn an_item_being_read_shows_its_thumbnail_and_waits() {
        let state = state(
            Some(item(ItemKind::Image, None, None)),
            ViewerStatus::Loading,
        );
        assert_eq!(page(&state, FileState::Idle), Page::Picture);
        assert!(waiting(&state, FileState::Idle));
    }

    #[test]
    fn bytes_that_would_not_decode_are_cant_show() {
        assert_eq!(
            page(&ready(ItemKind::Image), FileState::CouldNotDecode),
            Page::CantShowImage
        );
    }

    #[test]
    fn a_failed_fetch_offers_to_fetch_again() {
        assert_eq!(
            page(&ready(ItemKind::Animation), FileState::CouldNotFetch),
            Page::Failed {
                reason: "The file could not be loaded",
                can_retry: true,
                fetch: true
            }
        );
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
            page(&failed, FileState::Idle),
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
        assert_eq!(page(&gone, FileState::Idle), Page::Gone { next: true });
        gone.has_next = false;
        assert_eq!(page(&gone, FileState::Idle), Page::Gone { next: false });
    }

    #[test]
    fn other_kinds_and_media_have_pages_of_their_own_and_nothing_to_fetch() {
        assert_eq!(
            page(&ready(ItemKind::Other), FileState::Idle),
            Page::OtherKind
        );
        assert_eq!(page(&ready(ItemKind::Video), FileState::Idle), Page::Poster);
        assert_eq!(page(&ready(ItemKind::Audio), FileState::Idle), Page::Poster);
        assert!(file_to_fetch(&ready(ItemKind::Video)).is_none());
        assert!(file_to_fetch(&ready(ItemKind::Other)).is_none());
        assert!(file_to_fetch(&ready(ItemKind::Image)).is_some());
        assert!(file_to_fetch(&state(None, ViewerStatus::Loading)).is_none());
        assert!(!waiting(&ready(ItemKind::Video), FileState::Idle));
    }
}
