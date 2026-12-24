# Slice: file-tags

- Track: backlog-probe, milestone M2 (backlog)
- Design areas: [data-model.md](../design/data-model.md#tags),
  [server.md](../design/server.md#tags) (Tags; "Probing, as built"),
  [decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md)
- Issues taken: none
- Model: medium. The hardest decision left is none: the matching is `tags::resolve`, the
  reading and the write have their places in `embedded` and `probe::apply`.

## Goal

A new picture carries the library's existing tags that its keywords name.

## Acceptance checks

- [x] `tests/probe.rs`: the committed `photoshop.jpg` (keywords "test keyword 1" and
  "test keyword 2"), added to a library with a tag named "Test Keyword 1" and another tag
  with the alias "TEST KEYWORD 2", carries both once ready, beside a tag chosen in the
  commit; in a library without them it carries only the chosen one and no tag was made.
- [x] The pairs' `added_by` is who added the item; the item's changed date and changed by
  stay.
- [x] A probe run again adds no tag to a ready item, one removed since included.
- [x] Unit tests: keywords from XMP `dc:subject` (a bag, attribute or single text) and
  every IPTC 2:25, together, each once; "Animals|Birds|Heron" is looked up whole, then as
  "Heron"; a blank, over-long or control-character keyword is ignored; two keywords of one
  tag tag once; keywords past the 1,000th are ignored; a keyword naming a parent and one
  naming its child give both tags.
- [x] A keyword that is not a tag never fails the probe, nor does a tag deleted while the
  file is read.
- [ ] CI green on the head commit.

## Out of scope

- Making tags; tags from sounds (genre), videos and animations; `lr:hierarchicalSubject`
  and digiKam's `TagsList`, whose last names both programs also write into `dc:subject`.
- Leaving out a parent tag when its child matches too (shown to the owner, not chosen).

## Plan

1. `embedded`: `xmp::Xmp` and `iptc::Iptc` gain the keywords as read; `Embedded` gains
   `keywords: Vec<String>`: XMP's then IPTC's, cleaned, without repeats, at most 1,000.
2. `tags.rs`: `pub(crate) fn add_named(tx, item, keywords: &[String]) ->
   Result<usize, ...>`: for each, `names::valid_name` (an invalid one is skipped) then
   `resolve`; else, when it holds a `|`, the same for its part after the last one. Inserts
   the pair as `change_item_noting` does, `added_by` the item's own `added_by`, and does
   not touch the item's row.
3. `probe.rs`: `Meta` carries the keywords of the first page's default version when the
   item is processing and the kind is an image; `apply` calls `add_named` in its one write
   only if the item is still processing. No notice: the item is announced when it is ready.
4. Docs: data-model.md (Tags: a file's keywords; what the probe fills), server.md (Tags,
   "Probing, as built").

Run one cargo command at a time, `nice -n 10`, `-j 4`, under `timeout`.

## Decisions made here

By the owner, 2026-12-23 ([decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md)):
only existing tags; pictures only.

## State

Built, 2026-12-23: steps 1 to 4. `cargo test -p hoard-server --lib` and `--test probe`
pass, clippy and fmt are clean. CI not run yet.

## Next step

The review ran once (large, 2026-12-23, on 091920ac): no defect. Do its four hardening
points; they are not reviewed again:

1. `tags::add_named`: the part after the last `|` is looked up also when the whole
   keyword is no valid name (over-long, or a control character in an earlier part). Unit
   case; correct server.md's parenthesis and step 2 above.
2. A unit test of `probe::apply` with keywords: a ready item gets no pair, an item that is
   gone gives `None`.
3. `tests/probe.rs`: an item of two pages, a plain picture and then `photoshop.jpg`, with
   a tag of its keyword in the library, gets no tag.
4. `tags::resolve` prepares its statement cached.
