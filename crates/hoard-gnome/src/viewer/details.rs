//! What the details pane shows for a viewer state, with no widgets
//! (docs/design/gnome-screens.md, Details).

use gtk::glib;
use hoard_core::grid::{ItemKind, PathStep};
use hoard_core::shell::Abilities;
use hoard_core::viewer::{DetailsField, DetailsFiles, DetailsValue, ViewerState, ViewerStatus};

use crate::item_states::Run;
use crate::strings;

use super::shown::kind_word;

/// What the pane draws under its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneState {
    /// The title alone: the details are being read.
    Title,
    /// The title with a spinner under it: the wait is over a second.
    Spinner,
    /// "Couldn't load the details", with Try Again when the read can be asked again.
    Failed { can_retry: bool },
    /// Nothing: the item is gone.
    Gone,
    /// The sections.
    Ready,
}

/// Which of the pane's two forms is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Shows only: for a role that may not edit items.
    Viewing,
    /// Takes edits: the rows are made once and kept from item to item.
    Editing,
}

/// The form to draw: `edit` is whether the item takes edits ([`edits`]), `can_edit_here` whether the pane has
/// what editing needs (the core's tag suggestions).
pub fn form_for(edit: bool, can_edit_here: bool) -> Form {
    if edit && can_edit_here {
        Form::Editing
    } else {
        Form::Viewing
    }
}

/// Whether the item `state` shows takes edits, for the role and the `run` gone through: an
/// item in the Trash does not, and one not read yet is in it in the Trash's run.
pub fn edits(state: Option<&ViewerState>, abilities: Abilities, run: Run) -> bool {
    let trashed = state
        .and_then(|state| state.item.as_ref())
        .and_then(|item| item.trashed);
    abilities.edit && !trashed.unwrap_or(run == Run::Trash)
}

/// Whether the editing form shows its tag entry: it is there while the details are read
/// and when they are, not when the read failed or the item is gone.
pub fn tags_shown(pane: PaneState) -> bool {
    matches!(
        pane,
        PaneState::Title | PaneState::Spinner | PaneState::Ready
    )
}

/// Where the focus goes when it was in the editing form's tag entry and the pane now
/// draws `state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusGoes {
    /// The tag entry is still there.
    Stays,
    /// To Try Again.
    TryAgain,
    /// To the media.
    Media,
}

pub fn tags_focus_goes(state: PaneState) -> FocusGoes {
    match state {
        PaneState::Failed { can_retry: true } => FocusGoes::TryAgain,
        PaneState::Failed { can_retry: false } | PaneState::Gone => FocusGoes::Media,
        _ => FocusGoes::Stays,
    }
}

/// What the pane draws for `state`, `waited_a_second` once the details have been waited
/// for for a second.
pub fn pane_state(state: &ViewerState, waited_a_second: bool) -> PaneState {
    match &state.status {
        ViewerStatus::Gone | ViewerStatus::Trashed => PaneState::Gone,
        _ if state.details.is_some() => PaneState::Ready,
        ViewerStatus::Failed { can_retry, .. } => PaneState::Failed {
            can_retry: *can_retry,
        },
        ViewerStatus::Loading | ViewerStatus::Ready => {
            if waited_a_second {
                PaneState::Spinner
            } else {
                PaneState::Title
            }
        }
    }
}

/// A field's value, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// A value that opens `target`, the address the core gives it.
    Link {
        text: String,
        target: String,
    },
    /// A rating: this many of five stars filled.
    Stars {
        filled: u8,
    },
}

/// A field's name: a custom field's own, or the catalog's word for a built-in key.
pub fn field_name(field: &DetailsField) -> String {
    if let Some(name) = &field.name {
        return name.clone();
    }
    match field.key.as_str() {
        "artist" => strings::sort_artist(),
        "album" => strings::sort_album(),
        "source" => strings::sort_source(),
        "rating" => strings::sort_rating(),
        "date" => strings::details_created(),
        "added" => strings::details_added(),
        "changed" => strings::details_changed(),
        other => return other.to_owned(),
    }
    .to_owned()
}

/// A field as it is drawn, dates in `zone`: `None` when the item has no value for it,
/// which the pane leaves out. A field opens by its link and by nothing else.
pub fn field_shown(field: &DetailsField, zone: &glib::TimeZone) -> Option<Value> {
    let value = field.value.as_ref()?;
    Some(match (&field.link, field_value(value, zone)) {
        (Some(target), Value::Text(text)) => Value::Link {
            text,
            target: target.clone(),
        },
        (_, shown) => shown,
    })
}

/// A field's value as it is drawn, dates in `zone`.
pub fn field_value(value: &DetailsValue, zone: &glib::TimeZone) -> Value {
    match value {
        DetailsValue::Text { value } | DetailsValue::Url { value } => Value::Text(value.clone()),
        DetailsValue::Choice { name } => Value::Text(name.clone()),
        DetailsValue::Number { value } => Value::Text(number_text(*value)),
        DetailsValue::Rating { value } => Value::Stars {
            filled: (*value).min(5),
        },
        DetailsValue::Date { ms } => Value::Text(date_text(*ms, zone)),
        DetailsValue::YesNo { value } => Value::Text(
            if *value {
                strings::details_yes()
            } else {
                strings::details_no()
            }
            .to_owned(),
        ),
        DetailsValue::Moment { ms, by } => {
            let date = date_text(*ms, zone);
            Value::Text(match by {
                Some(by) => strings::details_pair(&date, by),
                None => date,
            })
        }
    }
}

/// A number without a trailing ".0".
pub fn number_text(value: f64) -> String {
    if value == 0.0 {
        // Not "-0".
        return "0".to_owned();
    }
    let size = value.abs();
    if !(1e-6..1e15).contains(&size) {
        return format!("{value:e}");
    }
    // `Display` for a float already leaves off the ".0" of a whole number.
    value.to_string()
}

/// Five stars, `filled` of them filled: "★★★★☆".
pub fn stars_text(filled: u8) -> String {
    let filled = usize::from(filled.min(5));
    "★".repeat(filled) + &"☆".repeat(5 - filled)
}

/// What a screen reader says for the stars: "4 of 5".
pub fn stars_label(filled: u8) -> String {
    strings::details_rating_label(u64::from(filled.min(5)))
}

/// A moment as a date in `zone`: "14 Mar 2026".
pub fn date_text(ms: i64, zone: &glib::TimeZone) -> String {
    glib::DateTime::from_unix_utc(ms.div_euclid(1000))
        .and_then(|time| time.to_timezone(zone))
        .and_then(|time| time.format("%-d %b %Y"))
        .map(|text| text.to_string())
        .unwrap_or_default()
}

/// A length of time: "1:23", "1:02:03".
pub fn duration_text(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// A tag's or collection's path written out: "Reference › Anatomy".
pub fn path_text(path: &[PathStep], name: &str) -> String {
    path.iter()
        .map(|step| step.name.as_str())
        .chain([name])
        .collect::<Vec<_>>()
        .join(" › ")
}

/// The File section's rows, each a name and a value.
pub fn file_rows(files: &DetailsFiles) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let kind = kind_word(files.kind);
    rows.push((
        strings::sort_kind().to_owned(),
        match &files.type_name {
            Some(type_name) => strings::details_pair(kind, type_name),
            None => kind.to_owned(),
        },
    ));
    let size = glib::format_size(files.size).to_string();
    rows.push((
        strings::sort_size().to_owned(),
        match (files.width, files.height) {
            (Some(width), Some(height)) => strings::details_pair(
                &strings::details_dimensions(&width.to_string(), &height.to_string()),
                &size,
            ),
            _ => size,
        },
    ));
    if matches!(files.kind, ItemKind::Video | ItemKind::Audio)
        && let Some(duration) = files.duration_ms
    {
        rows.push((strings::sort_duration().to_owned(), duration_text(duration)));
    }
    if let Some(original) = &files.original {
        let size = glib::format_size(original.size);
        rows.push((
            strings::details_original().to_owned(),
            match &original.type_name {
                Some(type_name) => strings::details_pair(type_name, &size),
                None => size.to_string(),
            },
        ));
    }
    if files.pages > 1 {
        rows.push((strings::sort_pages().to_owned(), files.pages.to_string()));
    }
    if files.versions > 1 {
        rows.push((
            strings::details_versions().to_owned(),
            files.versions.to_string(),
        ));
    }
    if files.attachments > 0 {
        rows.push((
            strings::details_attachments().to_owned(),
            files.attachments.to_string(),
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_focus_in_the_tag_entry_goes_where_the_form_gives_way() {
        assert_eq!(tags_focus_goes(PaneState::Ready), FocusGoes::Stays);
        assert_eq!(tags_focus_goes(PaneState::Title), FocusGoes::Stays);
        assert_eq!(
            tags_focus_goes(PaneState::Failed { can_retry: true }),
            FocusGoes::TryAgain
        );
        assert_eq!(
            tags_focus_goes(PaneState::Failed { can_retry: false }),
            FocusGoes::Media
        );
        assert_eq!(tags_focus_goes(PaneState::Gone), FocusGoes::Media);
    }

    #[test]
    fn the_form_follows_the_right_to_edit() {
        assert_eq!(form_for(true, true), Form::Editing);
        assert_eq!(form_for(false, true), Form::Viewing);
        assert_eq!(form_for(true, false), Form::Viewing);
    }

    #[test]
    fn an_item_in_the_trash_is_not_edited() {
        let item = |trashed| {
            let mut state = state(ViewerStatus::Ready, false);
            state.item = Some(ViewerItem {
                id: "1".to_owned(),
                kind: ItemKind::Image,
                title: None,
                thumbnail: None,
                file: None,
                subtitles: Vec::new(),
                cover: None,
                original: None,
                in_inbox: Some(false),
                trashed,
                sensitive: Some(false),
            });
            state
        };
        let abilities = |edit| Abilities {
            add: false,
            make_collection: false,
            see_trash: true,
            administer: false,
            edit,
            make_tags: false,
            triage: true,
            delete_for_good: false,
            manage_tags: false,
            arrange_collections: false,
        };
        for run in [Run::Inbox, Run::Elsewhere, Run::Trash] {
            assert!(!edits(Some(&item(Some(true))), abilities(true), run));
            assert!(edits(Some(&item(Some(false))), abilities(true), run));
            assert!(!edits(Some(&item(Some(false))), abilities(false), run));
        }
        // Not read yet, it is what the run says.
        for state in [Some(item(None)), None] {
            assert!(!edits(state.as_ref(), abilities(true), Run::Trash));
            assert!(edits(state.as_ref(), abilities(true), Run::Elsewhere));
        }
    }

    #[test]
    fn the_tag_entry_shows_unless_the_read_failed_or_the_item_is_gone() {
        assert!(tags_shown(PaneState::Title));
        assert!(tags_shown(PaneState::Spinner));
        assert!(tags_shown(PaneState::Ready));
        assert!(!tags_shown(PaneState::Gone));
        assert!(!tags_shown(PaneState::Failed { can_retry: true }));
    }

    use super::*;
    use hoard_core::grid::GridFailure;
    use hoard_core::viewer::{Details, DetailsOriginal, ViewerItem};

    fn utc() -> glib::TimeZone {
        glib::TimeZone::from_offset(0)
    }

    fn field(key: &str, name: Option<&str>, value: DetailsValue) -> DetailsField {
        DetailsField {
            key: key.to_owned(),
            name: name.map(str::to_owned),
            kind: hoard_core::viewer::FieldKind::Text,
            value: Some(value),
            editable: true,
            choices: Vec::new(),
            link: None,
        }
    }

    fn text(value: &str) -> DetailsValue {
        DetailsValue::Text {
            value: value.to_owned(),
        }
    }

    // The dates' month is `%b`, which follows the locale. These tests never call
    // `setlocale`, so the process stays in the "C" locale and it reads "Mar".
    // 14 Mar 2026, 23:30 UTC.
    const MARCH_14: i64 = 1_773_531_000_000;

    #[test]
    fn a_built_in_key_has_the_catalogs_word_and_a_custom_field_its_own_name() {
        let named = |key: &str| field_name(&field(key, None, text("x")));
        assert_eq!(named("artist"), "Artist");
        assert_eq!(named("album"), "Album");
        assert_eq!(named("source"), "Source");
        assert_eq!(named("rating"), "Rating");
        assert_eq!(named("date"), "Created");
        assert_eq!(named("added"), "Added");
        assert_eq!(named("changed"), "Changed");
        // A key the app does not know, with no name: the key itself.
        assert_eq!(named("mood"), "mood");
        assert_eq!(field_name(&field("mood", Some("Mood"), text("x"))), "Mood");
    }

    #[test]
    fn text_choice_and_a_web_address_are_as_given() {
        assert_eq!(field_value(&text("Ink"), &utc()), Value::Text("Ink".into()));
        assert_eq!(
            field_value(
                &DetailsValue::Choice {
                    name: "Wash".into()
                },
                &utc()
            ),
            Value::Text("Wash".into())
        );
        assert_eq!(
            field_value(
                &DetailsValue::Url {
                    value: "ftp://example.org/a".into()
                },
                &utc()
            ),
            Value::Text("ftp://example.org/a".into())
        );
    }

    #[test]
    fn a_field_opens_by_its_link_only_and_one_with_no_value_is_left_out() {
        let shown = |field: &DetailsField| field_shown(field, &utc());
        // A source that is plain text has no link.
        let plain = field("source", None, text("Scanned artwork"));
        assert_eq!(shown(&plain), Some(Value::Text("Scanned artwork".into())));
        // One with its scheme left off opens with `https://`, as the core gives it.
        let schemeless = DetailsField {
            link: Some("https://example.org/a".into()),
            ..field("source", None, text("example.org/a"))
        };
        assert_eq!(
            shown(&schemeless),
            Some(Value::Link {
                text: "example.org/a".into(),
                target: "https://example.org/a".into()
            })
        );
        let unset = DetailsField {
            value: None,
            ..field("artist", None, text("x"))
        };
        assert_eq!(shown(&unset), None);
    }

    #[test]
    fn a_number_has_no_trailing_point_zero() {
        assert_eq!(number_text(4.0), "4");
        assert_eq!(number_text(-3.0), "-3");
        assert_eq!(number_text(4.5), "4.5");
        assert_eq!(number_text(0.25), "0.25");
        assert_eq!(number_text(0.0), "0");
        assert_eq!(number_text(-0.0), "0");
    }

    #[test]
    fn a_number_too_large_or_too_small_for_digits_is_written_with_an_exponent() {
        assert_eq!(number_text(1e15), "1e15");
        assert_eq!(number_text(-2.5e20), "-2.5e20");
        assert_eq!(number_text(999_999_999_999_999.0), "999999999999999");
        assert_eq!(number_text(1e-7), "1e-7");
        assert_eq!(number_text(0.000_001), "0.000001");
    }

    #[test]
    fn a_rating_is_five_stars_filled_to_the_value_and_says_so_aloud() {
        assert_eq!(stars_text(4), "★★★★☆");
        assert_eq!(stars_text(1), "★☆☆☆☆");
        assert_eq!(stars_text(5), "★★★★★");
        assert_eq!(stars_label(4), "4 of 5");
        assert_eq!(
            field_value(&DetailsValue::Rating { value: 4 }, &utc()),
            Value::Stars { filled: 4 }
        );
        assert_eq!(
            field_value(&DetailsValue::Rating { value: 9 }, &utc()),
            Value::Stars { filled: 5 }
        );
    }

    #[test]
    fn a_date_is_in_the_zone_given() {
        let date = DetailsValue::Date { ms: MARCH_14 };
        assert_eq!(
            field_value(&date, &utc()),
            Value::Text("14 Mar 2026".into())
        );
        // An hour and a half east of UTC, it is already the 15th.
        let east = glib::TimeZone::from_offset(90 * 60);
        assert_eq!(field_value(&date, &east), Value::Text("15 Mar 2026".into()));
        let west = glib::TimeZone::from_offset(-23 * 3600);
        assert_eq!(field_value(&date, &west), Value::Text("14 Mar 2026".into()));
    }

    #[test]
    fn a_moment_has_who_did_it_or_the_date_alone() {
        let at = |by: Option<&str>| {
            field_value(
                &DetailsValue::Moment {
                    ms: MARCH_14,
                    by: by.map(str::to_owned),
                },
                &utc(),
            )
        };
        assert_eq!(
            at(Some("Daniel")),
            Value::Text("14 Mar 2026, Daniel".into())
        );
        assert_eq!(at(None), Value::Text("14 Mar 2026".into()));
    }

    #[test]
    fn yes_and_no() {
        let yes_no = |value| field_value(&DetailsValue::YesNo { value }, &utc());
        assert_eq!(yes_no(true), Value::Text("Yes".into()));
        assert_eq!(yes_no(false), Value::Text("No".into()));
    }

    #[test]
    fn a_length_is_minutes_and_seconds_with_hours_when_there_are_some() {
        assert_eq!(duration_text(0), "0:00");
        assert_eq!(duration_text(83_000), "1:23");
        assert_eq!(duration_text(83_999), "1:23");
        assert_eq!(duration_text(3_723_000), "1:02:03");
    }

    #[test]
    fn a_path_is_written_with_its_ancestors() {
        let step = |id, name: &str| PathStep {
            id,
            name: name.to_owned(),
        };
        assert_eq!(
            path_text(&[step(1, "Reference")], "Anatomy"),
            "Reference › Anatomy"
        );
        assert_eq!(path_text(&[], "sketch"), "sketch");
    }

    fn files(kind: ItemKind) -> DetailsFiles {
        DetailsFiles {
            kind,
            type_name: Some("PNG".to_owned()),
            size: 2_400_000,
            width: Some(2480),
            height: Some(3508),
            duration_ms: None,
            pages: 1,
            versions: 1,
            attachments: 0,
            original: None,
        }
    }

    fn row(rows: &[(String, String)], name: &str) -> Option<String> {
        rows.iter()
            .find(|(row, _)| row == name)
            .map(|(_, value)| value.clone())
    }

    #[test]
    fn the_file_rows_are_the_kind_and_the_size() {
        assert_eq!(
            file_rows(&files(ItemKind::Image)),
            [
                ("Kind".to_owned(), "Image, PNG".to_owned()),
                ("Size".to_owned(), "2480 × 3508, 2.4\u{a0}MB".to_owned()),
            ]
        );
    }

    #[test]
    fn a_kind_with_no_type_name_and_a_size_with_no_dimensions_are_alone() {
        let mut other = files(ItemKind::Other);
        other.type_name = None;
        other.width = None;
        other.height = None;
        let rows = file_rows(&other);
        assert_eq!(row(&rows, "Kind").as_deref(), Some("File"));
        assert_eq!(row(&rows, "Size").as_deref(), Some("2.4\u{a0}MB"));
    }

    #[test]
    fn a_video_or_a_sound_has_its_length() {
        for kind in [ItemKind::Video, ItemKind::Audio] {
            let mut media = files(kind);
            media.duration_ms = Some(3_723_000);
            assert_eq!(
                row(&file_rows(&media), "Length").as_deref(),
                Some("1:02:03")
            );
            media.duration_ms = None;
            assert_eq!(row(&file_rows(&media), "Length"), None);
        }
        let mut image = files(ItemKind::Image);
        image.duration_ms = Some(1000);
        assert_eq!(row(&file_rows(&image), "Length"), None);
    }

    #[test]
    fn an_original_follows_the_size_and_length() {
        let mut converted = files(ItemKind::Video);
        converted.duration_ms = Some(1000);
        converted.original = Some(DetailsOriginal {
            type_name: Some("JPEG XL".to_owned()),
            size: 3_100_000,
        });
        let rows = file_rows(&converted);
        assert_eq!(
            rows.iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["Kind", "Size", "Length", "Original"]
        );
        assert_eq!(
            row(&rows, "Original").as_deref(),
            Some("JPEG XL, 3.1\u{a0}MB")
        );
        converted.original = Some(DetailsOriginal {
            type_name: None,
            size: 3_100_000,
        });
        assert_eq!(
            row(&file_rows(&converted), "Original").as_deref(),
            Some("3.1\u{a0}MB")
        );
        assert_eq!(row(&file_rows(&files(ItemKind::Image)), "Original"), None);
    }

    #[test]
    fn pages_versions_and_attachments_show_only_when_there_is_more_than_one() {
        let mut many = files(ItemKind::Image);
        assert_eq!(file_rows(&many).len(), 2);
        many.pages = 3;
        many.versions = 2;
        many.attachments = 1;
        let rows = file_rows(&many);
        assert_eq!(row(&rows, "Pages").as_deref(), Some("3"));
        assert_eq!(row(&rows, "Versions").as_deref(), Some("2"));
        assert_eq!(row(&rows, "Attachments").as_deref(), Some("1"));
        many.pages = 2;
        many.versions = 1;
        many.attachments = 0;
        let rows = file_rows(&many);
        assert_eq!(row(&rows, "Pages").as_deref(), Some("2"));
        assert_eq!(row(&rows, "Versions"), None);
        assert_eq!(row(&rows, "Attachments"), None);
    }

    fn state(status: ViewerStatus, details: bool) -> ViewerState {
        ViewerState {
            position: Some(0),
            count: Some(1),
            tile: Some(0),
            tile_after: Some(0),
            has_previous: false,
            has_next: false,
            item: None,
            status,
            details: details.then(|| Details {
                title: None,
                description: None,
                tags: Vec::new(),
                collections: Vec::new(),
                fields: Vec::new(),
                files: files(ItemKind::Image),
            }),
        }
    }

    #[test]
    fn the_pane_shows_the_title_then_a_spinner_after_a_second_then_the_sections() {
        let loading = state(ViewerStatus::Loading, false);
        assert_eq!(pane_state(&loading, false), PaneState::Title);
        assert_eq!(pane_state(&loading, true), PaneState::Spinner);
        let ready = state(ViewerStatus::Ready, true);
        assert_eq!(pane_state(&ready, false), PaneState::Ready);
        assert_eq!(pane_state(&ready, true), PaneState::Ready);
    }

    #[test]
    fn details_that_are_there_win_over_a_failure_and_a_ready_state_without_them_waits() {
        let failed = ViewerStatus::Failed {
            reason: GridFailure::NoAnswer,
            can_retry: true,
        };
        assert_eq!(pane_state(&state(failed, true), false), PaneState::Ready);
        let none = state(ViewerStatus::Ready, false);
        assert_eq!(pane_state(&none, false), PaneState::Title);
        assert_eq!(pane_state(&none, true), PaneState::Spinner);
    }

    #[test]
    fn a_failed_read_offers_try_again_when_it_can_and_a_gone_item_shows_nothing() {
        let failed = |can_retry| {
            state(
                ViewerStatus::Failed {
                    reason: GridFailure::NoAnswer,
                    can_retry,
                },
                false,
            )
        };
        assert_eq!(
            pane_state(&failed(true), true),
            PaneState::Failed { can_retry: true }
        );
        assert_eq!(
            pane_state(&failed(false), false),
            PaneState::Failed { can_retry: false }
        );
        assert_eq!(
            pane_state(&state(ViewerStatus::Gone, false), false),
            PaneState::Gone
        );
        assert_eq!(
            pane_state(&state(ViewerStatus::Gone, true), false),
            PaneState::Gone
        );
        assert_eq!(
            pane_state(&state(ViewerStatus::Trashed, false), false),
            PaneState::Gone
        );
    }
}
