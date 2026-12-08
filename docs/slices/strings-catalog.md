# Slice: strings-catalog

- Milestone: M0
- Design areas: [strings.md](../design/strings.md) (new), [core.md](../design/core.md#strings),
  [tooling.md](../design/tooling.md#the-check-command),
  [dependencies.md](../design/dependencies.md#tooling), [android.md](../design/android.md)
- Model: medium; the hardest decision is the catalog's validation and escaping rules once
  the owner has chosen the format. Run on: Opus 5.5

## Goal

Every user-facing string lives in `strings/catalog.toml`, edited by hand, and
`cargo xtask strings` generates Android's `strings.xml` and the GNOME app's Rust module
from it, with `cargo xtask check` failing when the catalog is invalid or a generated file
is stale.

## Acceptance checks

- [ ] `strings/catalog.toml` holds the app's existing strings ("Hoard", the core version
  line) and a small set exercising placeholders (text and number, more than one in a
  string), plurals (one with an extra placeholder, one whose `one` form omits the count),
  and characters Android must escape (apostrophe, `%`).
- [ ] `cargo xtask strings` writes `android/app/src/main/res/values/strings.xml` and
  `crates/hoard-gnome/src/strings.rs`; a second run changes nothing (`git status` clean).
- [ ] `cargo xtask check` runs a `strings` step that fails, naming the file and telling
  how to fix it, when a generated file differs from what the catalog generates (shown by
  editing a text in the catalog without regenerating).
- [ ] The `strings` step fails on an invalid catalog: an undeclared or unused placeholder,
  a missing note, a malformed key, a plural without a `count` number, an unknown field,
  text with leading or trailing whitespace. Covered by unit tests in `xtask`.
- [ ] Unit tests cover placeholder parsing, Android escaping and the generated Rust.
- [ ] The Android app takes its two visible strings and its launcher label from the
  generated resources; `cargo xtask android` builds the APK.
- [ ] A test in `hoard-gnome` calls generated functions, including both plural forms.
- [ ] Design: `docs/design/strings.md` describes the catalog, generation and check and is
  indexed in `docs/design/README.md`; the open question is removed; core.md's section
  points there; tooling.md lists the step and command; dependencies.md records toml and
  serde for xtask; decision record 0016 records the format and the dropped export/apply;
  the roadmap line says what was built.
- [ ] CI's path filter sends a change under `strings/` to the `android` job.
- [ ] `cargo xtask check --for-main` passes, output in the pull request.

## Out of scope

- Languages other than English: the catalog is structured for them, but locale files,
  locale selection at run time and CLDR plural rules are left Open in strings.md.
- Export and apply commands: dropped by the owner (decision 0016).
- Real UI text: screens arrive with M2; the exercise strings are plausible future ones,
  unused for now.
- Running the APK on the phone: the change to the visible text is two `stringResource`
  calls; the owner may look, but it is not required.

## Plan

1. Decision record 0016 and the design: new `strings.md`, README index and open
   question, core.md, roadmap line, dependencies.md, xtask's description.
2. `xtask/src/strings/`: catalog model and loading (toml + serde), placeholder parser,
   validation, Android and Rust generators, test-first.
3. `cargo xtask strings` command; `strings` step at the start of `cargo xtask check`.
4. Write the catalog; generate; wire the Android app (`stringResource`,
   `@string/app_name`) and `hoard-gnome` (`mod strings` and a test).
5. tooling.md (step, command), `changed-areas.sh` (`strings/`).
6. `cargo xtask check --for-main`, then `finish-slice`.

## Decisions made here

- Catalog format: a TOML catalog of our own, `strings/catalog.toml` (owner, 2026-12-08,
  over Fluent and gettext PO). Written into strings.md and decision 0016.
- No export or apply: the owner edits the catalog directly; the check's validation takes
  apply's place (owner, 2026-12-08). Folded into this slice's pull request rather than a
  separate docs pull request, since no code implemented the old design (owner). Decision
  0016, core.md, roadmap.
- TOML parsing with toml 1.2.3 and serde 1.0.229 derive, both already in `Cargo.lock`
  through UniFFI (owner, over toml_edit and basic-toml). dependencies.md.

## State

Slice file written; branch renamed to `slice/strings-catalog`. Format, export and
dependency decisions taken with the owner. Waiting for plan approval.

## Next step

Once the owner approves the plan: write decision 0016 and `docs/design/strings.md`.
