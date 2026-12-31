# Slice: design-gnome-libraries

- Track: design-gnome-library, milestone M3
- Design areas: [interaction.md](../design/interaction.md#libraries-and-pairing),
  [gnome-screens.md](../design/gnome-screens.md), [gnome.md](../design/gnome.md#connecting),
  [mockups](../design/mockups/README.md), [core.md](../design/core.md),
  [auth.md](../design/auth.md#pairing), [dependencies.md](../design/dependencies.md),
  [windows-screens.md](../design/windows-screens.md#libraries) (the same rules, built
  for another toolkit), [README.md](../design/README.md)
- Issues taken: #72 (device tokens in the Secret Service: decided here, closed by the
  slice that builds it)
- Model: extra large, a design slice: no implementer. The orchestrator writes the
  documents with the owner; the review is on the extra-large model.

## Goal

The design files say, with mockups the owner has approved, how the GNOME app pairs
with libraries other than its own, shows which library the window is on and switches
between them, manages and forgets them, what it shows when one cannot be reached, and
where their tokens are kept, and the roadmap holds the slices that build it.

## Acceptance checks

- [ ] `interaction.md` has the rules every desktop app shares for several libraries
  (one window, one library; what belongs to the library shown; adding goes on in
  another; where a switch lands; what forgetting does and where the app goes next),
  and its table of areas agrees.
- [ ] `gnome-screens.md` has "Libraries": the sidebar header's switcher, pairing by a
  pasted or opened link with its confirmation and each failure's copy, the Libraries
  dialog (the list, a library's page: who this device is there, its name there, the
  addresses, Forget with its question), the states of a paired library that cannot be
  reached, is no longer paired or needs pairing again, what the rest of the app
  shows or hides for a paired library (Library Settings, sharing, Preferences,
  background), the narrow window, the starting copy; the main menu and "Not
  confirmed" agree with it.
- [ ] `gnome.md` says where tokens are kept and how a `hoard://pair` link reaches the
  app; `dependencies.md` records the choice with its alternatives and versions;
  `core.md` names anything asked of the core beyond what `core-libraries` built.
- [ ] Mockups exist as `docs/design/mockups/gnome/libraries-*.html` with their `.png`,
  every part the text cites has a callout, and `index.html` is regenerated.
- [ ] Each answer of the owner's that the rules for records call for is a record
  from 0208 on, indexed.
- [ ] `docs/ROADMAP.md` holds the slices that build the design, and the owner has
  approved the design (date in `docs/design/README.md`).
- [ ] `docs/design/mockups/options/` is absent at close.

## Out of scope

- A GNOME app with no library of its own, or one that hides it: the bundled library
  is always first.
- Two windows, or one window on two libraries at once.
- Scanning a code with a camera.
- Search, a slideshow or a collection across libraries.
- Moving or copying items between libraries (`design-gnome-moving-in` covers export
  and import).
- TLS and certificates (issue #31).
- Any code, and any change to how Android or Windows do this.

## Plan

No implementer: the orchestrator does this with the owner.

1. Put the questions to the owner. (Done 2026-12-30: four answers, below.)
2. Write the shared rules in `interaction.md` and the screens in `gnome-screens.md`.
3. Write the token store and the link handler in `gnome.md`, the dependency in
   `dependencies.md`, and what is asked of the core in `core.md`.
4. Put to the owner each choice the writing turns up that is theirs.
5. Draw the mockups: `libraries-switch` (the header's list), `libraries-pair`
   (the link, the confirmation, failures), `libraries-manage` (the dialog, a
   library's page, Forget), `libraries-states` (cannot be reached and the rest),
   `libraries-narrow`.
6. Cut the build slices into `docs/ROADMAP.md`.
7. Put the gallery on the owner's review page, show the documents and mockups,
   record the approval.
8. `finish-slice`, with the review on the extra-large model.

## Decisions made here

Owner, 2026-12-30, each the recommended option:

- **Where libraries are switched:** the sidebar's header names the library shown and
  a click lists the others, with Pair with Another Library and Manage Libraries;
  managing is a Libraries dialog, also in the main menu (over a dialog alone, and
  over radio items in the main menu).
- **Pairing takes a link, pasted or opened** (`hoard://pair`, which the desktop file
  claims), as on Windows; nothing is scanned (over a pasted link alone, and over a
  camera as well).
- **Tokens are kept with libsecret** (crate `libsecret` 0.9.0, MIT, over the
  runtime's C library), over oo7 0.7.3 (brings zbus and ashpd) and a private file.
  That it keeps a file of the app's own through the Secret portal inside the Flatpak
  is to be shown by the build slice first.
- **One window shows one library; files being added to one go on while another is
  shown** (over asking before a switch).

## State

Plan approved by the owner, 2026-12-30. Steps 1 to 7 done: the design and its
mockups were approved by the owner on 2026-12-30 (settled in the writing and approved
with it: a keyring that cannot be read is shown as that; forgetting gives up that
library's adds; the row of the library on this computer does nothing in the Libraries
dialog; a link waits for an open dialog). finish-slice: the review ran on the extra-large model (one pass, 13 findings). Two
were the owner's to settle, 2026-12-30, each the recommended option: paired libraries
work without the library on this computer, and adding is counted per library. All
were fixed in this slice's files, not reviewed again.

## Next step

Step 8.
