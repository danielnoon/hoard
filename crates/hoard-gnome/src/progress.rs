//! What the progress of adding says, without GTK: the sidebar's foot, the list's head
//! and rows, the toast and the notification at a batch's end, the question before a
//! quit and Background Apps' line (docs/design/gnome-screens.md, Progress, When a batch
//! has finished, Closing while files are being added).

use std::collections::HashSet;

use hoard_core::upload_queue::{
    BatchSummary, UploadFailure, UploadListState, UploadRow, UploadRowState,
};

use crate::strings;

/// What the foot of the sidebar, or the header's button, shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Indicator {
    /// Nothing: there is no foot and no button.
    None,
    /// Files are waiting, uploading or being processed.
    Progress {
        /// "Adding 7 of 12".
        line: String,
        /// The time left, or "Finishing up…"; none until there is an estimate.
        detail: Option<String>,
        /// The bytes sent over the bytes of the batch, 0 when it has none.
        fraction: f64,
        /// Every byte is sent and files are still being processed: the bar pulses.
        finishing: bool,
    },
    /// Nothing is unfinished and a file failed: a warning with this line.
    Failed { line: String },
}

fn is_unfinished(row: &UploadRow) -> bool {
    matches!(
        row.state,
        UploadRowState::Waiting
            | UploadRowState::Uploading { .. }
            | UploadRowState::Processing { .. }
    )
}

fn unfinished(state: &UploadListState) -> bool {
    state.rows.iter().any(is_unfinished)
}

/// A time in whole seconds under a minute and whole minutes above, rounded up.
fn time_left(seconds: u64) -> String {
    if seconds < 60 {
        strings::seconds_left(seconds.max(1))
    } else {
        strings::minutes_left(seconds.div_ceil(60))
    }
}

/// What the foot shows for `state`.
pub fn indicator(state: &UploadListState) -> Indicator {
    if unfinished(state) {
        let batch = &state.batch;
        let detail = if batch.finishing {
            Some(strings::finishing_up().to_owned())
        } else {
            batch.seconds_left.map(time_left)
        };
        let skipped = u64::from(batch.passed_over);
        let detail = match detail {
            _ if skipped == 0 => detail,
            Some(detail) => Some(strings::progress_detail_skipped(&detail, skipped)),
            None => Some(strings::progress_skipped(skipped)),
        };
        let fraction = if batch.bytes == 0 {
            0.0
        } else {
            (batch.sent as f64 / batch.bytes as f64).clamp(0.0, 1.0)
        };
        return Indicator::Progress {
            line: strings::adding_progress(batch.finished.into(), batch.files.into()),
            detail,
            fraction,
            finishing: batch.finishing,
        };
    }
    let failed = failures(state);
    if failed > 0 {
        Indicator::Failed {
            line: strings::files_not_added(failed),
        }
    } else {
        Indicator::None
    }
}

/// The tooltip of the header's button for `indicator`.
pub fn tooltip(indicator: &Indicator) -> &'static str {
    match indicator {
        Indicator::Progress {
            finishing: true, ..
        } => strings::finishing_up_tooltip(),
        _ => strings::adding_files_tooltip(),
    }
}

/// How many rows are of files that could not be added.
fn failures(state: &UploadListState) -> u64 {
    state
        .rows
        .iter()
        .filter(|row| matches!(row.state, UploadRowState::Failed { .. }))
        .count() as u64
}

/// The list's head: while anything is unfinished it counts the running batch's files,
/// otherwise the rows the list shows, the failed ones apart.
pub fn list_head(state: &UploadListState) -> String {
    if unfinished(state) {
        return strings::adding_list_head(state.batch.files.into());
    }
    let failed = failures(state);
    let added = state.rows.len() as u64 - failed;
    match (added, failed) {
        (_, 0) => strings::added_list_head(added),
        (0, _) => strings::notification_files_not_added(failed),
        _ => strings::added_and_failed_list_head(added, failed),
    }
}

/// Whether the list's head has Cancel All.
pub fn can_cancel_all(state: &UploadListState) -> bool {
    unfinished(state)
}

/// The item whose thumbnail a row shows in place of its kind's icon: an added or already
/// held file's, when known.
pub fn wants_thumbnail(row: &UploadRow) -> Option<&str> {
    match &row.state {
        UploadRowState::Added { item } | UploadRowState::AlreadyHeld { item } => item.as_deref(),
        _ => None,
    }
}

/// The first row, in the list's order, that wants a thumbnail and is not in `tried`, with
/// its item: it is added to `tried`.
pub fn next_thumbnail(rows: &[UploadRow], tried: &mut HashSet<u64>) -> Option<(u64, String)> {
    let (id, item) = rows
        .iter()
        .filter(|row| !tried.contains(&row.id))
        .find_map(|row| Some((row.id, wants_thumbnail(row)?.to_owned())))?;
    tried.insert(id);
    Some((id, item))
}

/// The side of a row's picture, in pixels before the screen's scale.
pub const ROW_PICTURE: i32 = 32;

/// The square a row keeps of its thumbnail, and how the thumbnail is drawn into it: scaled
/// and then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowPicture {
    pub side: i32,
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

/// What a row keeps of a `width` × `height` thumbnail where it shows [`ROW_PICTURE`] at
/// `scale_factor`.
pub fn row_picture(width: i32, height: i32, scale_factor: i32) -> RowPicture {
    let shorter = width.min(height);
    let side = (ROW_PICTURE * scale_factor).min(shorter);
    let scale = f64::from(side) / f64::from(shorter);
    // The middle of the longer side.
    let offset = |length: i32| (f64::from(side) - f64::from(length) * scale) / 2.0;
    RowPicture {
        side,
        scale,
        offset_x: offset(width),
        offset_y: offset(height),
    }
}

/// Keeps of `tried`, as the list closes, the files whose row is `drawn`: the others are
/// asked for again at the next opening.
pub fn keep_drawn(tried: &mut HashSet<u64>, drawn: impl Fn(u64) -> bool) {
    tried.retain(|id| drawn(*id));
}

/// Reads the thumbnails of the rows `next` gives, one at a time, until it gives none, and
/// draws those there are.
pub async fn draw_thumbnails<T, F: Future<Output = Option<T>>>(
    mut next: impl FnMut() -> Option<(u64, String)>,
    mut read: impl FnMut(String) -> F,
    mut draw: impl FnMut(u64, T),
) {
    while let Some((row, item)) = next() {
        if let Some(picture) = read(item).await {
            draw(row, picture);
        }
    }
}

/// What stands at the end of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowEnd {
    Cancel,
    Spinner,
    SpinnerAndCancel,
    /// `object-select-symbolic`; the row shows the item if it is known.
    Added,
    Show,
    TryAgain,
    Nothing,
}

/// "86.0\u{a0}MB of 131.0\u{a0}MB": both as the system words a size.
fn sent_of_size(sent: u64, size: u64) -> String {
    strings::row_uploading(&glib::format_size(sent), &glib::format_size(size))
}

/// The sentence for why a file could not be added.
pub fn reason(failure: &UploadFailure) -> &'static str {
    match failure {
        UploadFailure::Unreadable => strings::add_reason_unreadable(),
        UploadFailure::NoAnswer => strings::add_reason_no_answer(),
        UploadFailure::Interrupted => strings::add_reason_interrupted(),
        UploadFailure::TooLarge => strings::add_reason_too_large(),
        UploadFailure::NotAllowed => strings::add_reason_not_allowed(),
        UploadFailure::DeviceRevoked => strings::add_reason_device_revoked(),
        UploadFailure::NotMedia => strings::add_reason_not_media(),
        UploadFailure::NotConvertible => strings::add_reason_not_convertible(),
        UploadFailure::Refused { .. } | UploadFailure::Failed { .. } => {
            strings::add_reason_failed()
        }
    }
}

/// A row's second line and what stands at its end.
pub fn row(row: &UploadRow) -> (String, RowEnd) {
    match &row.state {
        UploadRowState::Waiting => (strings::row_waiting().to_owned(), RowEnd::Cancel),
        UploadRowState::Uploading { sent } => {
            (sent_of_size(*sent, row.size), RowEnd::SpinnerAndCancel)
        }
        UploadRowState::Processing { conversion } => {
            let line = match conversion {
                Some(conversion) if conversion.total_ms > 0 => {
                    let percent =
                        u128::from(conversion.done_ms) * 100 / u128::from(conversion.total_ms);
                    strings::row_converting(percent.min(100) as u64)
                }
                _ => strings::row_processing().to_owned(),
            };
            (line, RowEnd::Spinner)
        }
        UploadRowState::Added { .. } => (strings::row_added().to_owned(), RowEnd::Added),
        UploadRowState::AlreadyHeld { item } => (
            strings::already_in_the_library().to_owned(),
            if item.is_some() {
                RowEnd::Show
            } else {
                RowEnd::Nothing
            },
        ),
        UploadRowState::Failed {
            reason: why,
            can_retry,
        } => (
            strings::row_failed(reason(why)),
            if *can_retry {
                RowEnd::TryAgain
            } else {
                RowEnd::Nothing
            },
        ),
    }
}

/// The toast at a batch's end with the window in front and whether it has the button
/// Show: none for a batch that was cancelled or whose files all failed with none
/// skipped.
pub fn toast(batch: &BatchSummary) -> Option<(String, bool)> {
    let skipped = u64::from(batch.passed_over);
    let head = if batch.added > 0 {
        strings::batch_items_added(batch.added.into())
    } else if batch.already_held > 0 && batch.failed == 0 && batch.cancelled == 0 {
        strings::already_in_the_library().to_owned()
    } else {
        return (skipped > 0 && batch.cancelled == 0)
            .then(|| (strings::batch_all_skipped(skipped), false));
    };
    Some(if skipped > 0 {
        (strings::batch_toast_skipped(&head, skipped), true)
    } else {
        (head, true)
    })
}

/// What a notification's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationButton {
    /// Show: the Inbox.
    Show,
    /// Show Details: the list of files.
    Details,
    /// There is none; a click brings the window up.
    NoButton,
}

/// The notification at a batch's end with no window in front: its title, its body and its
/// button.
pub fn notification(batch: &BatchSummary) -> Option<(String, Option<String>, NotificationButton)> {
    let skipped = u64::from(batch.passed_over);
    // The body ends with how many files were skipped.
    let with_skipped = |body: Option<String>| match body {
        _ if skipped == 0 => body,
        Some(body) => Some(strings::notification_body_skipped(&body, skipped)),
        None => Some(strings::notification_were_skipped(skipped)),
    };
    if batch.failed > 0 {
        let body =
            (batch.added > 0).then(|| strings::notification_items_were_added(batch.added.into()));
        Some((
            strings::notification_files_not_added(batch.failed.into()),
            with_skipped(body),
            NotificationButton::Details,
        ))
    } else if batch.added > 0 {
        Some((
            strings::notification_items_added(batch.added.into()),
            with_skipped(Some(strings::notification_in_the_inbox().to_owned())),
            NotificationButton::Show,
        ))
    } else if batch.cancelled > 0 {
        None
    } else if batch.already_held > 0 {
        Some((
            strings::notification_already_held().to_owned(),
            with_skipped(None),
            NotificationButton::Show,
        ))
    } else {
        (skipped > 0).then(|| {
            (
                strings::notification_files_skipped(skipped),
                Some(strings::add_reason_not_media().to_owned()),
                NotificationButton::NoButton,
            )
        })
    }
}

/// How many files are waiting or uploading: what a quit would stop.
pub fn unsent(state: &UploadListState) -> u32 {
    state
        .rows
        .iter()
        .filter(|row| {
            matches!(
                row.state,
                UploadRowState::Waiting | UploadRowState::Uploading { .. }
            )
        })
        .count() as u32
}

/// The body of the question before a quit, none when nothing is waiting or uploading.
pub fn quit_body(state: &UploadListState) -> Option<String> {
    let unsent = unsent(state);
    let total = state.batch.files.max(unsent);
    (unsent > 0).then(|| {
        if unsent == total {
            strings::stop_adding_body_all(unsent.into())
        } else {
            strings::stop_adding_body(unsent.into(), total.into())
        }
    })
}

/// Background Apps' line while the upload list is busy: the batch's unfinished files.
pub fn background_line(state: &UploadListState) -> Option<String> {
    if !state.busy {
        return None;
    }
    let left = state.batch.files.saturating_sub(state.batch.finished);
    (left > 0).then(|| strings::background_adding(left.into()))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::pin::pin;

    use futures_channel::oneshot;
    use futures_util::FutureExt;

    use super::*;
    use std::collections::HashSet;

    use hoard_core::upload_queue::{BatchProgress, Conversion};

    fn file(id: u64, size: u64, state: UploadRowState) -> UploadRow {
        UploadRow {
            id,
            name: format!("file{id}.png"),
            size,
            state,
        }
    }

    fn list(rows: Vec<UploadRow>, batch: BatchProgress) -> UploadListState {
        let busy = rows.iter().any(is_unfinished);
        UploadListState { rows, batch, busy }
    }

    fn batch(files: u32, finished: u32) -> BatchProgress {
        BatchProgress {
            files,
            finished,
            bytes: 1000,
            sent: 250,
            ..BatchProgress::default()
        }
    }

    fn failed(can_retry: bool, reason: UploadFailure) -> UploadRowState {
        UploadRowState::Failed { reason, can_retry }
    }

    #[test]
    fn the_foot_counts_files_and_bytes() {
        let mut progress = batch(12, 7);
        progress.seconds_left = Some(40);
        let state = list(vec![file(1, 1000, UploadRowState::Waiting)], progress);
        assert_eq!(
            indicator(&state),
            Indicator::Progress {
                line: "Adding 7 of 12".into(),
                detail: Some("40 seconds left".into()),
                fraction: 0.25,
                finishing: false,
            }
        );
    }

    #[test]
    fn the_time_left_is_left_out_until_there_is_one_and_rounded_up() {
        let state = |seconds_left| {
            let mut progress = batch(2, 0);
            progress.seconds_left = seconds_left;
            list(vec![file(1, 1000, UploadRowState::Waiting)], progress)
        };
        let detail = |state| match indicator(&state) {
            Indicator::Progress { detail, .. } => detail,
            other => panic!("{other:?}"),
        };
        assert_eq!(detail(state(None)), None);
        assert_eq!(detail(state(Some(1))).as_deref(), Some("1 second left"));
        assert_eq!(detail(state(Some(59))).as_deref(), Some("59 seconds left"));
        assert_eq!(detail(state(Some(60))).as_deref(), Some("1 minute left"));
        assert_eq!(detail(state(Some(61))).as_deref(), Some("2 minutes left"));
        assert_eq!(detail(state(Some(170))).as_deref(), Some("3 minutes left"));
    }

    #[test]
    fn finishing_says_so_in_place_of_the_time_and_a_batch_of_no_bytes_is_empty() {
        let mut progress = batch(3, 2);
        progress.finishing = true;
        progress.seconds_left = Some(9);
        progress.bytes = 0;
        progress.sent = 0;
        let state = list(
            vec![file(1, 0, UploadRowState::Processing { conversion: None })],
            progress,
        );
        assert_eq!(
            indicator(&state),
            Indicator::Progress {
                line: "Adding 2 of 3".into(),
                detail: Some("Finishing up…".into()),
                fraction: 0.0,
                finishing: true,
            }
        );
        assert_eq!(tooltip(&indicator(&state)), "Finishing Up…");
    }

    #[test]
    fn failures_show_once_nothing_is_unfinished_and_nothing_shows_otherwise() {
        let rows = vec![
            file(1, 10, failed(true, UploadFailure::NoAnswer)),
            file(2, 10, failed(false, UploadFailure::TooLarge)),
            file(3, 10, UploadRowState::Added { item: None }),
        ];
        let state = list(rows.clone(), batch(3, 3));
        let shown = indicator(&state);
        assert_eq!(
            shown,
            Indicator::Failed {
                line: "2 files couldn't be added".into()
            }
        );
        assert_eq!(tooltip(&shown), "Adding Files");
        let one = list(rows[..1].to_vec(), batch(1, 1));
        assert_eq!(
            indicator(&one),
            Indicator::Failed {
                line: "1 file couldn't be added".into()
            }
        );
        // Something unfinished comes first.
        let mut mixed = rows;
        mixed.push(file(4, 10, UploadRowState::Waiting));
        assert!(matches!(
            indicator(&list(mixed, batch(4, 3))),
            Indicator::Progress { .. }
        ));
        let done = list(
            vec![file(1, 10, UploadRowState::Added { item: None })],
            batch(1, 1),
        );
        assert_eq!(indicator(&done), Indicator::None);
        assert_eq!(
            indicator(&list(Vec::new(), BatchProgress::default())),
            Indicator::None
        );
    }

    #[test]
    fn the_head_counts_the_batch_and_says_when_it_is_done() {
        let rows = |count: u64, state: UploadRowState| {
            (1..=count).map(|id| file(id, 1, state.clone())).collect()
        };
        let busy = list(rows(12, UploadRowState::Waiting), batch(12, 0));
        assert_eq!(list_head(&busy), "Adding 12 Files");
        assert!(can_cancel_all(&busy));
        let done = list(
            rows(12, UploadRowState::Added { item: None }),
            batch(12, 12),
        );
        assert_eq!(list_head(&done), "12 Files Added");
        assert!(!can_cancel_all(&done));
        let one = list(
            vec![file(1, 1, UploadRowState::Added { item: None })],
            batch(1, 1),
        );
        assert_eq!(list_head(&one), "1 File Added");
        // While anything is unfinished the running batch's files are counted, not the
        // rows: a row of an earlier batch stays listed beside a stuck one.
        let mut earlier = rows(1, UploadRowState::Added { item: None });
        earlier.push(file(2, 1, UploadRowState::Processing { conversion: None }));
        assert_eq!(list_head(&list(earlier, batch(1, 0))), "Adding 1 File");
        let cancelled = list(rows(5, UploadRowState::Waiting), batch(5, 0));
        assert_eq!(list_head(&cancelled), "Adding 5 Files");
        // Once done the rows shown are counted, whatever the batch says.
        let forgotten = list(rows(3, UploadRowState::Added { item: None }), batch(12, 12));
        assert_eq!(list_head(&forgotten), "3 Files Added");
        let none = list(Vec::new(), BatchProgress::default());
        assert_eq!(list_head(&none), "0 Files Added");
    }

    #[test]
    fn the_head_counts_the_failures_and_says_when_every_file_failed() {
        let added = || UploadRowState::Added { item: None };
        let refused = || failed(false, UploadFailure::NotMedia);
        let head = |states: Vec<UploadRowState>| {
            let rows: Vec<UploadRow> = states
                .into_iter()
                .zip(1..)
                .map(|(state, id)| file(id, 1, state))
                .collect();
            let files = rows.len() as u32;
            list_head(&list(rows, batch(files, files)))
        };
        let some = |ok: usize, bad: usize| {
            let mut states = vec![added(); ok];
            states.extend(vec![refused(); bad]);
            head(states)
        };
        assert_eq!(some(10, 2), "10 Files Added, 2 Failed");
        assert_eq!(some(1, 1), "1 File Added, 1 Failed");
        assert_eq!(some(1, 2), "1 File Added, 2 Failed");
        assert_eq!(some(0, 2), "2 Files Couldn't Be Added");
        assert_eq!(some(0, 1), "1 File Couldn't Be Added");
        // A file already in the library counts as added.
        assert_eq!(
            head(vec![UploadRowState::AlreadyHeld { item: None }, refused()]),
            "1 File Added, 1 Failed"
        );
    }

    fn added(item: &str) -> UploadRowState {
        UploadRowState::Added {
            item: Some(item.to_owned()),
        }
    }

    #[test]
    fn a_row_of_a_known_item_that_is_ready_wants_a_thumbnail() {
        let wants = |state| wants_thumbnail(&file(1, 1, state)).map(str::to_owned);
        assert_eq!(wants(added("a")).as_deref(), Some("a"));
        let held = UploadRowState::AlreadyHeld {
            item: Some("b".to_owned()),
        };
        assert_eq!(wants(held).as_deref(), Some("b"));
        for state in [
            UploadRowState::Waiting,
            UploadRowState::Uploading { sent: 1 },
            UploadRowState::Processing { conversion: None },
            UploadRowState::Added { item: None },
            UploadRowState::AlreadyHeld { item: None },
            failed(true, UploadFailure::NoAnswer),
        ] {
            assert_eq!(wants(state.clone()), None, "{state:?}");
        }
    }

    #[test]
    fn thumbnails_are_read_one_at_a_time_in_the_lists_order() {
        let rows = RefCell::new(vec![
            file(1, 1, added("a")),
            file(2, 1, UploadRowState::Waiting),
            file(3, 1, added("c")),
            file(4, 1, added("d")),
        ]);
        let tried = RefCell::new(HashSet::new());
        // A scripted reader: each read waits until the test answers it.
        let reads = RefCell::new(Vec::new());
        let answers = RefCell::new(Vec::<oneshot::Sender<Option<char>>>::new());
        let drawn = RefCell::new(Vec::new());
        let answer = |with| answers.borrow_mut().pop().unwrap().send(with).unwrap();
        let mut task = pin!(draw_thumbnails(
            || next_thumbnail(&rows.borrow(), &mut tried.borrow_mut()),
            |item: String| {
                let (send, answered) = oneshot::channel();
                reads.borrow_mut().push(item);
                answers.borrow_mut().push(send);
                async { answered.await.ok().flatten() }
            },
            |row, picture| drawn.borrow_mut().push((row, picture)),
        ));
        assert!(task.as_mut().now_or_never().is_none());
        assert_eq!(*reads.borrow(), ["a"]);
        // Until the first is answered nothing else is read.
        assert!(task.as_mut().now_or_never().is_none());
        assert_eq!(*reads.borrow(), ["a"]);
        answer(Some('A'));
        assert!(task.as_mut().now_or_never().is_none());
        assert_eq!(*reads.borrow(), ["a", "c"]);
        // A row that became ready meanwhile is taken in its place in the list, and one
        // with no picture draws nothing.
        rows.borrow_mut()[1].state = added("b");
        answer(None);
        assert!(task.as_mut().now_or_never().is_none());
        assert_eq!(*reads.borrow(), ["a", "c", "b"]);
        answer(Some('B'));
        assert!(task.as_mut().now_or_never().is_none());
        answer(Some('D'));
        // Each was tried once, so the task ends.
        assert!(task.as_mut().now_or_never().is_some());
        assert_eq!(*reads.borrow(), ["a", "c", "b", "d"]);
        assert_eq!(*drawn.borrow(), [(1, 'A'), (2, 'B'), (4, 'D')]);
    }

    #[test]
    fn a_row_keeps_no_more_of_a_thumbnail_than_it_shows_cropped_to_fill() {
        let kept = |side, scale, offset_x, offset_y| RowPicture {
            side,
            scale,
            offset_x,
            offset_y,
        };
        // Wide, tall and square, the middle of the longer side.
        assert_eq!(row_picture(256, 128, 1), kept(32, 0.25, -16.0, 0.0));
        assert_eq!(row_picture(128, 256, 1), kept(32, 0.25, 0.0, -16.0));
        assert_eq!(row_picture(256, 256, 2), kept(64, 0.25, 0.0, 0.0));
        // One smaller than the row shows is not scaled up: the row does that.
        assert_eq!(row_picture(48, 16, 1), kept(16, 1.0, -16.0, 0.0));
        assert_eq!(row_picture(20, 40, 2), kept(20, 1.0, 0.0, -10.0));
    }

    #[test]
    fn what_has_no_picture_is_tried_again_and_a_drawn_row_is_not() {
        let rows = [file(1, 1, added("a")), file(2, 1, added("b"))];
        let mut tried = HashSet::new();
        while next_thumbnail(&rows, &mut tried).is_some() {}
        // The first was drawn, the second's could not be had.
        keep_drawn(&mut tried, |id| id == 1);
        assert_eq!(next_thumbnail(&rows, &mut tried), Some((2, "b".to_owned())));
        assert_eq!(next_thumbnail(&rows, &mut tried), None);
    }

    #[test]
    fn each_row_state_has_its_second_line_and_end() {
        let item = Some("item".to_owned());
        let large = 131_000_000;
        let cases = [
            (
                file(1, large, UploadRowState::Waiting),
                "Waiting",
                RowEnd::Cancel,
            ),
            (
                file(1, large, UploadRowState::Uploading { sent: 86_000_000 }),
                "86.0\u{a0}MB of 131.0\u{a0}MB",
                RowEnd::SpinnerAndCancel,
            ),
            (
                file(1, 4_200_000, UploadRowState::Uploading { sent: 1_000_000 }),
                "1.0\u{a0}MB of 4.2\u{a0}MB",
                RowEnd::SpinnerAndCancel,
            ),
            (
                file(1, 900, UploadRowState::Uploading { sent: 100 }),
                "100 bytes of 900 bytes",
                RowEnd::SpinnerAndCancel,
            ),
            (
                file(1, 12_000, UploadRowState::Uploading { sent: 0 }),
                "0 bytes of 12.0\u{a0}kB",
                RowEnd::SpinnerAndCancel,
            ),
            (
                file(
                    1,
                    3_000_000_000,
                    UploadRowState::Uploading {
                        sent: 1_500_000_000,
                    },
                ),
                "1.5\u{a0}GB of 3.0\u{a0}GB",
                RowEnd::SpinnerAndCancel,
            ),
            (
                file(1, large, UploadRowState::Processing { conversion: None }),
                "Processing",
                RowEnd::Spinner,
            ),
            (
                file(
                    1,
                    large,
                    UploadRowState::Processing {
                        conversion: Some(Conversion {
                            done_ms: 1599,
                            total_ms: 4000,
                        }),
                    },
                ),
                "Converting, 39 %",
                RowEnd::Spinner,
            ),
            (
                file(1, large, UploadRowState::Added { item: item.clone() }),
                "Added",
                RowEnd::Added,
            ),
            (
                file(1, large, UploadRowState::Added { item: None }),
                "Added",
                RowEnd::Added,
            ),
            (
                file(1, large, UploadRowState::AlreadyHeld { item }),
                "Already in the library",
                RowEnd::Show,
            ),
            (
                file(1, large, UploadRowState::AlreadyHeld { item: None }),
                "Already in the library",
                RowEnd::Nothing,
            ),
            (
                file(1, large, failed(true, UploadFailure::NoAnswer)),
                "Couldn't be added: The library did not answer",
                RowEnd::TryAgain,
            ),
            (
                file(1, large, failed(false, UploadFailure::TooLarge)),
                "Couldn't be added: The file is too large for this library",
                RowEnd::Nothing,
            ),
            // A refusal cannot be tried again.
            (
                file(1, large, failed(false, UploadFailure::NotMedia)),
                "Couldn't be added: Hoard takes pictures, video and sound",
                RowEnd::Nothing,
            ),
            (
                file(1, large, failed(false, UploadFailure::NotConvertible)),
                "Couldn't be added: the library couldn't read or convert it",
                RowEnd::Nothing,
            ),
        ];
        for (row_in, line, end) in cases {
            assert_eq!(row(&row_in), (line.to_owned(), end), "{row_in:?}");
        }
    }

    #[test]
    fn a_conversion_is_worded_as_a_whole_percent_held_to_a_hundred() {
        let line = |done_ms, total_ms| {
            let conversion = Some(Conversion { done_ms, total_ms });
            row(&file(1, 1, UploadRowState::Processing { conversion })).0
        };
        assert_eq!(line(0, 10), "Converting, 0 %");
        assert_eq!(line(999, 1000), "Converting, 99 %");
        assert_eq!(line(20, 10), "Converting, 100 %");
        assert_eq!(line(u64::MAX, u64::MAX), "Converting, 100 %");
        assert_eq!(line(5, 0), "Processing");
    }

    #[test]
    fn the_foot_says_how_many_files_were_skipped() {
        let detail = |seconds_left, finishing, passed_over| {
            let mut progress = batch(2, 0);
            progress.seconds_left = seconds_left;
            progress.finishing = finishing;
            progress.passed_over = passed_over;
            match indicator(&list(vec![file(1, 1, UploadRowState::Waiting)], progress)) {
                Indicator::Progress { detail, .. } => detail,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            detail(Some(40), false, 5).as_deref(),
            Some("40 seconds left · 5 skipped")
        );
        assert_eq!(
            detail(None, true, 5).as_deref(),
            Some("Finishing up… · 5 skipped")
        );
        assert_eq!(detail(None, false, 5).as_deref(), Some("5 skipped"));
        assert_eq!(detail(None, false, 0), None);
    }

    #[test]
    fn sizes_are_worded_by_the_system_at_the_edges() {
        let line = |size, sent| row(&file(1, size, UploadRowState::Uploading { sent })).0;
        assert_eq!(line(0, 0), "0 bytes of 0 bytes");
        assert_eq!(line(999_999, 999_999), "1000.0\u{a0}kB of 1000.0\u{a0}kB");
        assert_eq!(line(999, 1), "1 byte of 999 bytes");
    }

    #[test]
    fn every_failure_has_its_sentence() {
        let cases = [
            (UploadFailure::Unreadable, "The file could not be read"),
            (UploadFailure::NoAnswer, "The library did not answer"),
            (UploadFailure::Interrupted, "The upload was interrupted"),
            (
                UploadFailure::TooLarge,
                "The file is too large for this library",
            ),
            (
                UploadFailure::NotAllowed,
                "This library does not let you add files",
            ),
            (
                UploadFailure::DeviceRevoked,
                "The library no longer knows this device",
            ),
            (
                UploadFailure::Refused {
                    status: 400,
                    detail: "x".into(),
                },
                "Something went wrong in the library",
            ),
            (
                UploadFailure::Failed { detail: "x".into() },
                "Something went wrong in the library",
            ),
            (
                UploadFailure::NotMedia,
                "Hoard takes pictures, video and sound",
            ),
            (
                UploadFailure::NotConvertible,
                "the library couldn't read or convert it",
            ),
        ];
        for (failure, sentence) in cases {
            assert_eq!(reason(&failure), sentence);
        }
    }

    fn summary(added: u32, already_held: u32, failed: u32, cancelled: u32) -> BatchSummary {
        BatchSummary {
            added,
            already_held,
            failed,
            cancelled,
            passed_over: 0,
        }
    }

    #[test]
    fn the_toast_counts_what_was_added_or_says_the_library_held_it_all() {
        let skipping = |passed_over, mut summary: BatchSummary| {
            summary.passed_over = passed_over;
            toast(&summary)
        };
        let shown = |text: &str| Some((text.to_owned(), true));
        let alone = |text: &str| Some((text.to_owned(), false));
        assert_eq!(toast(&summary(10, 0, 0, 0)), shown("10 items added"));
        assert_eq!(toast(&summary(1, 3, 2, 1)), shown("1 item added"));
        assert_eq!(toast(&summary(0, 2, 0, 0)), shown("Already in the library"));
        assert_eq!(toast(&summary(0, 2, 1, 0)), None);
        assert_eq!(toast(&summary(0, 2, 0, 1)), None);
        assert_eq!(toast(&summary(0, 0, 3, 0)), None);
        assert_eq!(toast(&summary(0, 0, 0, 3)), None);

        assert_eq!(
            skipping(5, summary(10, 0, 0, 0)),
            shown("10 items added, 5 files skipped")
        );
        assert_eq!(
            skipping(1, summary(1, 0, 2, 1)),
            shown("1 item added, 1 file skipped")
        );
        assert_eq!(
            skipping(5, summary(0, 2, 0, 0)),
            shown("Already in the library, 5 files skipped")
        );
        let all = "5 files skipped: Hoard takes pictures, video and sound";
        assert_eq!(skipping(5, summary(0, 0, 0, 0)), alone(all));
        assert_eq!(skipping(5, summary(0, 0, 3, 0)), alone(all));
        assert_eq!(
            skipping(1, summary(0, 0, 0, 0)),
            alone("1 file skipped: Hoard takes pictures, video and sound")
        );
        assert_eq!(skipping(5, summary(0, 2, 1, 0)), alone(all));
        assert_eq!(skipping(5, summary(0, 0, 0, 3)), None);
    }

    #[test]
    fn the_notification_has_a_title_a_body_and_a_button() {
        use NotificationButton::{Details, NoButton, Show};
        let skipping = |passed_over, mut summary: BatchSummary| {
            summary.passed_over = passed_over;
            notification(&summary)
        };
        let told = |title: &str, body: Option<&str>, button| {
            Some((title.to_owned(), body.map(str::to_owned), button))
        };
        assert_eq!(
            notification(&summary(12, 0, 0, 0)),
            told("12 Items Added", Some("They are in the Inbox"), Show)
        );
        assert_eq!(
            notification(&summary(1, 4, 0, 2)),
            told("1 Item Added", Some("They are in the Inbox"), Show)
        );
        assert_eq!(
            notification(&summary(10, 0, 2, 0)),
            told(
                "2 Files Couldn't Be Added",
                Some("10 items were added"),
                Details
            )
        );
        assert_eq!(
            notification(&summary(0, 0, 1, 0)),
            told("1 File Couldn't Be Added", None, Details)
        );
        assert_eq!(
            notification(&summary(0, 3, 0, 0)),
            told("Already in the Library", None, Show)
        );
        assert_eq!(
            notification(&summary(4, 1, 2, 3)),
            told(
                "2 Files Couldn't Be Added",
                Some("4 items were added"),
                Details
            )
        );
        assert_eq!(notification(&summary(0, 0, 0, 5)), None);
        assert_eq!(notification(&summary(0, 3, 0, 1)), None);

        assert_eq!(
            skipping(5, summary(12, 0, 0, 0)),
            told(
                "12 Items Added",
                Some("They are in the Inbox. 5 files were skipped"),
                Show
            )
        );
        assert_eq!(
            skipping(1, summary(10, 0, 2, 0)),
            told(
                "2 Files Couldn't Be Added",
                Some("10 items were added. 1 file was skipped"),
                Details
            )
        );
        assert_eq!(
            skipping(5, summary(0, 0, 1, 0)),
            told(
                "1 File Couldn't Be Added",
                Some("5 files were skipped"),
                Details
            )
        );
        assert_eq!(
            skipping(5, summary(0, 3, 0, 0)),
            told("Already in the Library", Some("5 files were skipped"), Show)
        );
        let takes = Some("Hoard takes pictures, video and sound");
        assert_eq!(
            skipping(5, summary(0, 0, 0, 0)),
            told("5 Files Skipped", takes, NoButton)
        );
        assert_eq!(
            skipping(1, summary(0, 0, 0, 0)),
            told("1 File Skipped", takes, NoButton)
        );
        assert_eq!(skipping(5, summary(0, 0, 0, 3)), None);
        assert_eq!(skipping(5, summary(0, 3, 0, 1)), None);
    }

    #[test]
    fn the_quit_question_counts_files_waiting_or_uploading_only() {
        let rows = vec![
            file(1, 1, UploadRowState::Waiting),
            file(2, 1, UploadRowState::Uploading { sent: 0 }),
            file(3, 1, UploadRowState::Processing { conversion: None }),
            file(4, 1, UploadRowState::Added { item: None }),
        ];
        let state = list(rows, batch(12, 5));
        assert_eq!(unsent(&state), 2);
        assert_eq!(
            quit_body(&state).as_deref(),
            Some(
                "2 of 12 files have not been added yet. Closing Hoard now stops them, and they will have to be added again."
            )
        );
        let one = list(vec![file(1, 1, UploadRowState::Waiting)], batch(12, 0));
        assert_eq!(
            quit_body(&one).as_deref(),
            Some(
                "1 of 12 files has not been added yet. Closing Hoard now stops it, and it will have to be added again."
            )
        );
        let processing = list(
            vec![file(1, 1, UploadRowState::Processing { conversion: None })],
            batch(1, 0),
        );
        assert_eq!(unsent(&processing), 0);
        assert_eq!(quit_body(&processing), None);
    }

    #[test]
    fn background_apps_counts_the_unfinished_files_while_busy() {
        let busy = list(vec![file(1, 1, UploadRowState::Waiting)], batch(12, 7));
        assert_eq!(background_line(&busy).as_deref(), Some("Adding 5 files"));
        let last = list(
            vec![file(1, 1, UploadRowState::Processing { conversion: None })],
            batch(12, 11),
        );
        assert_eq!(background_line(&last).as_deref(), Some("Adding 1 file"));
        let idle = list(
            vec![file(1, 1, UploadRowState::Added { item: None })],
            batch(12, 12),
        );
        assert_eq!(background_line(&idle), None);
        // Busy with every file counted finished: nothing to say.
        let nothing_left = list(
            vec![file(1, 1, UploadRowState::Processing { conversion: None })],
            batch(12, 12),
        );
        assert!(nothing_left.busy);
        assert_eq!(background_line(&nothing_left), None);
    }
}
