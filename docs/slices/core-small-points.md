# Slice: core-small-points

- Track: `backlog-core`, milestone M3
- Design areas: [core.md](../design/core.md) ("Editing an item", rule 3; making a collection; suggestions), [gnome-screens.md](../design/gnome-screens.md) and [android-screens.md](../design/android-screens.md) (the player's times)
- Issues taken: #207, #248, #282
- Model: medium. The hardest decision left is how the shown length and the player's own meet in the GNOME controls.

## Goal

A filled library can be grown in steps, a file has one length wherever it is shown, and the server alone says when a name is too long.

## Acceptance checks

- [ ] #207: `hoard-dev fill 10 --start 10` after `fill 10` leaves 20 items; without `--start` it begins at 0. (test of the arguments, and of the pictures' numbers)
- [ ] #248: with a file whose length by the library is 20,000 ms and by the player 19,980 ms, the total reads 0:20 in both apps, as on its tile, and seeking still ends at the player's length; the time played never reads more than the total. With no length from the library the total is the player's. (unit tests in both apps)
- [ ] #282: a tag's name or a collection's of more than 128 characters is sent, and a refusal comes back: `Refused` for a tag, `InvalidName { TooLong }` for a collection. A decomposed name over 128 that is 128 or fewer in NFC is kept. (tests against the server)
- [ ] #282: suggestions ask the library for a long text too, and answer none when it refuses the text.
- [ ] The tests of the files touched, clippy for the crates touched and `cargo fmt --all --check` pass; CI passes on the pushed head.
- [ ] A screenshot of each app's player with such a file, for the pull request.

## Out of scope

- The core's other checks of a name (empty, control characters, `/`): they stay, and a name only of invisible characters is refused by the server.
- Field keys and choices matched by `to_lowercase()` in the core: an app sends the key it was given.
- A shared crate of name rules, or `icu_normalizer` in the core (the owner's choice, 2026-12-28).
- Any new string.

## Plan

1. **#207** (`hoard-dev/src/main.rs`). `Fill { count, #[arg(long, default_value_t = 0)] start }`, pictures `start..start + count`, refused when the sum passes `u32`.
2. **#282** (`viewer/edit.rs`, `shell/records.rs`, `shell/mod.rs`, `query/mod.rs`). `check_tag_name` and `checked_name` lose the length. `make_collection` answers `InvalidName { TooLong }` when the server refuses with a 400 a name of more than 128 characters, so GNOME's sentence stays. `ValueProblem::TooLong` stays for a web address. The two suggestion paths send any text; a 400 is an empty answer. core.md's rule 3 and `make_collection` say what is left to the server. So do the signatures of M3 that are designed and not built, `CollectionError::InvalidName` ("As `make_collection` finds it, before anything is sent") and `TagError::InvalidName` ("Found before anything is sent, as a collection's name is"): a name too long is the library's refusal, the rest is found before.
3. **#248.** GNOME: `controls.rs` keeps the library's length beside the player's; the label shows the first, the seek bar's range is the second. Android: `Controls.kt` shows `lengthMs` when there is one, and the slider keeps the player's. The time played is held to the total in both. The two screens files say so.

## Decisions made here

- 2026-12-28, #282: the core drops its own length check of names and shows the server's refusal. (core.md)
- 2026-12-28, #248: the player's total is the library's measured length in both apps; the player's own still bounds playing and seeking. (gnome-screens.md, android-screens.md)

## State

Approved by the owner, 2026-12-28, from the draft shown before the slice began.

Read again against `main` on 2026-12-29, after the collections, tags and search designs were merged. One addition, in step 2: the two comments of core.md that repeat the rule this slice changes. No goal, check or decision changed.

Resumed 2026-12-29 in a fresh session, with `main` at dc3dbafc merged in: nothing in it touches the plan. The GNOME items design added `FileError::NotValid` to core.md, which is about attachments and versions and stays as it is.

How this machine is worked on: one cargo or Gradle command at a time, `CARGO_BUILD_JOBS=4` and a `timeout` on each; every process started is stopped. Gradle needs `RUSTUP_TOOLCHAIN=1.100.1-x86_64-unknown-linux-gnu`, the pinned toolchain having no Android targets here. The owner's installed app (`dev.beaw.Hoard`) and library are never touched, and `git stash` is not used. The two screenshots are the orchestrator's to take, once the rest is built.

Checked by the orchestrator at 73fd3fdd: the diff is within the plan. The review (large model, one pass) has run. Of its findings, five are under Next step. To be filed as issues: a 400 to `make_collection` does not say whether the name or the parent is refused, so a name over 128 as sent but not in NFC, into a parent that is gone, reads as too long (the plan's rule stands); GNOME's tag entry stops at 128 characters as typed. To be said in the pull request: a file whose player is a little short of the library's length ends reading 0:19 of 0:20.

## Next step

Fix what the review found, then report:

1. `docs/design/search-and-viewing.md` still says a typed word over 128 characters asks the server nothing. It asks, and finds no tag when refused.
2. `shell/records.rs`: the comment on the 400 that becomes `ParentGone` claims too much. A name that grows in NFC (U+0958, 100 times) is 128 or fewer as sent, is refused for its length, and lands there. Say so in the comment, and in core.md's `make_collection` in a few words. The code stays.
3. core.md says both suggestion calls ask for a text "however long". A text too long for a request's address (about 64 KB) is not a 400 and answers `Failed`. Say so; the code stays.
4. A library length of 0 counts as none, in `playback::shown_times` and `seekTimes`: the player's length is shown then. Add the case to both tests, test first.
5. `tests/query.rs`: `a_word_over_128_characters_has_no_tags_and_is_no_failure` and the new test overlap. Keep one test that covers what both do.
