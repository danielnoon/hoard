# Decision records

A decision record explains **why** the design is the way it is, at a point where a
future reader would otherwise ask. The design documents say what is true now; these say
how it came to be.

## When to write one

- A decision was contested, surprising, or went against a recommendation.
- A decision reverses or changes an earlier one (a pivot).
- A constraint was discovered that the design now depends on.

Routine choices need no record.

## Rules

- One decision per file, named `NNNN-short-slug.md`, numbered in order.
- A record is never edited after it merges, except to change its status line.
- To change a decision, write a new record and set the old one's status to
  `Superseded by NNNN`. Update the design documents in the same pull request.
- Keep it under a page.

## Template

```markdown
# NNNN: Title stating the decision

- Date: YYYY-MM-DD
- Status: Accepted | Superseded by NNNN

## Context
What forced a decision. Facts, with dates if they may go stale.

## Decision
What was decided.

## Consequences
What this makes easy, what it makes hard, what must be watched.
```

## Index

| No. | Decision | Status |
|---|---|---|
| [0001](0001-pairing-before-passkeys.md) | Device pairing in v1; passkeys arrive with the web client | Accepted |
| [0002](0002-app-supervises-bundled-server.md) | The desktop app stays alive windowless and supervises the bundled server | Accepted |
| [0003](0003-avif-thumbnails.md) | Thumbnails are AVIF; Android 12 is the minimum | Accepted |
| [0004](0004-tus-uploads.md) | Uploads use the tus protocol, implemented in-house | Accepted |
| [0005](0005-platform-http-behind-a-trait.md) | The core's HTTP is supplied by each platform | Accepted |
| [0006](0006-multi-file-items.md) | An item is pages, versions and attachments | Accepted |
| [0007](0007-merge-commits.md) | Pull requests land as merge commits | Accepted |
| [0008](0008-model-sizing.md) | Models are sized to the hardest decision in the work | Accepted |
| [0009](0009-flatpak-built-in-ci.md) | The GNOME Flatpak is built in CI | Accepted; the bundle is joined by a published remote, 0099 |
| [0010](0010-quit-on-close-when-background-refused.md) | When background running is refused, closing the window quits the app | Accepted |
| [0011](0011-avif-kept-after-measurement.md) | AVIF stays after measurement, at 256 and 512 px, speed 8, quality 70 | Accepted |
| [0012](0012-streamed-responses-are-pulled.md) | The core pulls a streamed HTTP response; the platform does not push it | Accepted |
| [0013](0013-local-network-permission-when-needed.md) | The Android app asks for the local-network permission only for a local server | Accepted; when the prompt comes for a code of several addresses is set by 0080 |
| [0014](0014-grid-fetched-by-position.md) | Grid contents are fetched by position, with a total count; other lists keep cursors | Accepted; what it says of other lists is superseded by 0105 |
| [0015](0015-grid-own-selection-model.md) | The GNOME grid has its own bitset selection model, not GtkMultiSelection | Accepted; where the selection is held is changed by 0109 |
| [0016](0016-app-design-before-app-code.md) | Each app's screens and interaction are designed and approved before they are built | Accepted |
| [0017](0017-strings-in-a-toml-catalog.md) | Strings live in a TOML catalog edited by hand, with no export or apply | Accepted |
| [0018](0018-dependabot-keeps-pins-current.md) | Dependabot keeps the pinned versions current | Accepted; who merges its routine groups is changed by 0106 |
| [0019](0019-adapters-without-a-screen-are-not-gated.md) | A platform adapter that draws no screen is not held by the design gate | Accepted |
| [0020](0020-dependabot-security-updates-on.md) | Dependabot security updates are on as well as version updates | Accepted |
| [0021](0021-the-http-contract.md) | The HTTP trait's contract, and a suite any implementation can run | Accepted; one exception to sending once is added by 0104 |
| [0022](0022-whitespace-may-follow-a-negation.md) | In a query, whitespace may follow a negation's `-` | Accepted |
| [0023](0023-mockups-are-html-rendered-to-png.md) | Mockups are HTML and CSS, rendered to PNG beside their sources | Accepted |
| [0024](0024-gnome-m2-gains-search-and-sharing.md) | The GNOME app of M2 has text search and a small sharing dialog | Accepted; the chips builder staying in M3 is superseded by 0154; the dialog moves into Library Settings by 0205 |
| [0025](0025-an-empty-quoted-tag-is-dropped.md) | An empty quoted tag is dropped from a query, not refused | Accepted |
| [0026](0026-advisories-read-in-the-hygiene-pass.md) | Advisories are read in the hygiene pass, not checked on every pull request | Accepted |
| [0027](0027-large-work-runs-on-opus.md) | Large slices run on Opus; Fable is for design, pivots and reviewing large work | Superseded by 0033 |
| [0028](0028-own-pool-and-migration-runner.md) | The database's pool and migration runner are Hoard's own code | Accepted |
| [0029](0029-jobs-woken-by-the-update-hook.md) | The job runner is woken by commits that inserted a job | Accepted |
| [0030](0030-capabilities-declared-as-security-requirements.md) | Each operation declares its capability as its OpenAPI security requirement; the local socket is the owner on the local device | Accepted |
| [0031](0031-gnome-design-changes-three-points.md) | GNOME has four tile sizes, gathers files in Add With Options, and makes collections in M2 | Accepted |
| [0032](0032-slices-run-in-tracks.md) | Slices run in tracks: an orchestrator plans, a subagent implements, one pull request per track | Accepted |
| [0033](0033-models-by-role.md) | In a track, the model follows the role: Opus orchestrates, Sonnet implements, the reviewer is one size above | Accepted |
| [0034](0034-the-listener-binds-every-interface.md) | The network listener binds every interface; codes carry the Tailscale address first | Accepted; the one address in a code is superseded by 0080 |
| [0035](0035-a-standalone-server-listens-by-default.md) | A server listens on the network by default; the desktop app opts out | Accepted |
| [0036](0036-pairing-links-use-the-apps-own-scheme.md) | Pairing links use the app's own scheme, `hoard://pair` | Accepted |
| [0037](0037-item-ids-are-uuidv7.md) | Item IDs are version-7 UUIDs, and the page-and-version structure is confirmed | Accepted |
| [0038](0038-a-used-code-is-announced-on-the-event-stream.md) | A used pairing code is announced on the event stream, to its maker's streams only | Accepted |
| [0039](0039-tag-names-fold-upper-then-lower.md) | Tag names are compared by Unicode case, folded upper then lower | Superseded by 0060 |
| [0040](0040-deleting-a-collection-deletes-its-subtree.md) | Deleting a collection deletes every collection beneath it; its items stay | Accepted |
| [0041](0041-a-custom-date-is-a-moment.md) | A custom date field holds a moment; built-in fields have their keys | Accepted |
| [0042](0042-one-sort-form-beside-the-query.md) | One sort form, beside the query, replaces the grids' order names | Accepted |
| [0043](0043-android-design-settles-three-points.md) | Android writes in sentence case, a video's sound plays on out of sight, and the player has a turn button | Accepted |
| [0044](0044-a-file-held-by-a-hidden-item-is-reported-held.md) | A file held by an item the uploader cannot see is reported as held; a trashed match is restored | Accepted |
| [0045](0045-a-zoneless-date-is-read-in-the-clients-zone.md) | A photo's date without a zone is read in the uploading client's zone | Accepted |
| [0046](0046-ffmpeg-decodes-what-image-cannot-and-no-video-previews.md) | ffmpeg decodes what `image` cannot; v1 makes no video previews | Accepted |
| [0047](0047-m2-is-cut-before-m1-finishes.md) | M2 is cut into slices before M1 finishes, and its free slices start at once | Accepted |
| [0048](0048-media-is-addressed-by-item-and-blob.md) | An item's files and thumbnails are addressed by the item and the blob, and cached as immutable | Accepted |
| [0049](0049-the-trash-is-emptied-by-a-job-behind-a-gate.md) | The Trash is emptied by a `purge` job in batches; blob removals wait at a gate commits hold; reconcile runs at start and daily | Accepted |
| [0050](0050-the-http-trait-carries-options.md) | The HTTP trait carries OPTIONS, so the core calls tus's discovery request | Accepted |
| [0051](0051-the-flatpak-builds-offline-with-the-pinned-toolchain.md) | The Flatpak builds offline, with the pinned Rust and crate sources generated from `Cargo.lock` | Accepted |
| [0052](0052-a-smart-collections-search-combines-its-query.md) | A search in a smart collection combines its saved query with the typed one | Accepted; the Trash offering no search until it has a query key is superseded by 0156 |
| [0053](0053-every-open-issue-gets-an-outcome.md) | Every open issue gets an outcome at each hygiene pass, and slices file fewer | Accepted |
| [0054](0054-the-full-check-runs-in-ci.md) | The full check runs in CI, never on the owner's machine | Accepted |
| [0055](0055-strings-are-written-in-sentence-case.md) | Strings are written in sentence case; GNOME's title case is derived by rule, with overrides | Accepted |
| [0056](0056-no-test-waits-a-fixed-time.md) | No test waits a fixed time; it waits for the state or event it checks | Superseded by 0058 |
| [0057](0057-an-item-appears-once-its-thumbnails-are-made.md) | An item appears in no list, search or count until its thumbnails are made | Accepted |
| [0058](0058-the-no-fixed-waits-lint-is-a-track-of-its-own.md) | The no-fixed-waits lint is a track of its own, and bans `sleep_until` too | Accepted |
| [0059](0059-android-folder-tiles-are-the-item-tiles-square.md) | Android's folder tiles are the item tiles' square, as on GNOME | Accepted |
| [0060](0060-names-are-compared-in-nfc-without-invisible-characters.md) | Names are stored and compared in NFC, without invisible characters | Accepted |
| [0061](0061-the-trash-bounds-every-sort-by-its-trashed-date.md) | The Trash's snapshot is its trashed date in every sort | Accepted |
| [0062](0062-sensitive-is-a-viewing-preference.md) | Sensitive is a viewing preference, not a security boundary | Accepted |
| [0063](0063-search-and-lists-have-a-budget-at-100k-items.md) | Search and lists have a budget at 100k items, not 1M | Accepted |
| [0064](0064-agent-instructions-are-tool-neutral.md) | The agent instructions and skills are tool-neutral, in `AGENTS.md` and `.agents/skills` | Accepted |
| [0065](0065-gnome-playback-reads-through-the-apps-own-source.md) | GNOME playback reads through the app's own GStreamer source, not souphttpsrc | Accepted |
| [0066](0066-gnome-details-are-edited-in-m2.md) | An item's tags and fields are edited in the GNOME details pane in M2 | Accepted |
| [0067](0067-the-gnome-viewers-wheel-steps-through-items-by-default.md) | The GNOME viewer's scroll wheel steps through items by default, with Zoom a choice in Preferences | Accepted |
| [0068](0068-a-double-click-in-the-viewer-is-fullscreen.md) | A double-click in the GNOME viewer is fullscreen on every item; Ctrl+1 shows 100 % | Accepted |
| [0069](0069-android-media-session-publishes-only-what-anyone-may-read.md) | Android's media session publishes only what anyone may read | Accepted |
| [0070](0070-ci-pulls-nothing-from-docker-hub.md) | CI pulls nothing from Docker Hub | Accepted |
| [0071](0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md) | Hoard takes only media, in a fixed set of formats; the server converts into it and keeps the original | Accepted |
| [0072](0072-a-decoder-that-fails-on-a-file-says-so.md) | A decoder that fails on a file says so: "Can't play", with no Try again | Accepted |
| [0073](0073-the-android-connection-banner-sits-above-the-bar.md) | Android's connection banner sits above the bar, its colour under the status bar | Accepted |
| [0074](0074-reconcile-holds-what-no-row-names.md) | Reconcile holds a file no row names for 30 days instead of deleting it, and puts it back if a row names it again | Accepted |
| [0075](0075-a-plural-may-be-a-label.md) | A plural in the strings catalog may be a label | Accepted |
| [0076](0076-the-gnome-details-pane-while-it-is-edited.md) | In the GNOME details pane every field is a row, typed text saves on Enter or on leaving, and Page Up and Page Down step from inside it | Accepted |
| [0077](0077-an-items-source-is-any-text.md) | An item's source is any text, a link when it is a web address | Accepted |
| [0078](0078-a-development-copy-of-the-gnome-app.md) | A development copy of the GNOME app, for iterating; CI's Flatpak stays the check | Accepted |
| [0079](0079-a-folders-walk-takes-only-media-extensions.md) | A folder's walk takes only files with a media extension; a path given on its own is always sent | Accepted |
| [0080](0080-a-pairing-code-carries-every-address.md) | A pairing code carries every address, and a library proves itself before it gets a token | Accepted |
| [0081](0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md) | The GNOME app acts on the Inbox and the Trash in M2, one item at a time | Accepted; the undo of a mark is set by 0083 |
| [0082](0082-one-trashed-item-can-be-deleted-for-good.md) | One trashed item can be deleted for good, by an admin, in the request itself | Accepted |
| [0083](0083-how-the-gnome-app-acts-on-one-items-state.md) | How the GNOME app acts on one item's Inbox and Trash state | Accepted |
| [0084](0084-hoard-gets-a-windows-client.md) | Hoard gets a Windows client, and more platforms stay possible | Accepted |
| [0085](0085-the-windows-client-is-winui-3-in-c-sharp.md) | The Windows client is WinUI 3 in C#, over generated bindings, built only in CI | Accepted; a virtual machine for iterating is added by 0107 |
| [0086](0086-the-windows-app-comes-from-the-microsoft-store.md) | The Windows app is an MSIX from the Microsoft Store, stays in the tray, and ships an LGPL ffmpeg | Accepted |
| [0087](0087-how-the-windows-app-shows-media.md) | The Windows app decodes pictures in Rust and plays through FFmpegInteropX | Accepted |
| [0088](0088-uniffi-upgrades-wait-for-both-generators.md) | UniFFI's version moves only when the Kotlin and C# generators both support it | Accepted; what the Windows spikes may generate from is changed by 0218 |
| [0089](0089-windows-device-tokens-are-kept-in-credential-manager.md) | The Windows app keeps device tokens in Credential Manager | Accepted |
| [0090](0090-the-windows-apps-library-is-removed-with-the-app.md) | The Windows app's library is removed with the app, as the GNOME app's is | Accepted |
| [0091](0091-a-reload-under-a-viewer-keeps-the-departed.md) | A reload under an open viewer keeps the items this device took out at their places | Accepted |
| [0092](0092-what-a-files-own-metadata-fills.md) | What a file's own metadata fills: a photo's title, description, artist and rating, a sound's cover, and tags that exist | Accepted; what it says of an Ogg's or FLAC's description is superseded by 0161 |
| [0093](0093-the-frame-of-the-windows-app.md) | The Windows app asks on a new install, pairs by link, and names its library at the head of the pane | Accepted |
| [0094](0094-the-windows-app-draws-three-controls-itself.md) | The Windows app draws its search box, its player's bar and its short messages itself, and keeps GNOME's keys | Accepted |
| [0095](0095-what-the-windows-app-shows-outside-its-window.md) | Outside its window the Windows app shows media controls, taskbar progress, a tray menu of three items, and can keep the PC awake | Accepted |
| [0096](0096-the-windows-apps-strings-are-a-generated-c-sharp-class.md) | The Windows app's strings are a generated C# class, not Windows resources | Accepted |
| [0097](0097-a-401-is-believed-from-an-address-that-just-proved-itself.md) | A 401 at a plain-HTTP address is believed only from one that has just proved itself | Accepted |
| [0098](0098-the-local-networks-page-covers-every-place.md) | Without the local network permission, its page covers every place and can be dismissed to a banner | Accepted |
| [0099](0099-ci-publishes-the-flatpak-to-a-signed-remote.md) | CI publishes the Flatpak to a signed remote, with a `main` branch for every merge and a `stable` branch for each `v*` tag | Accepted |
| [0100](0100-the-server-copies-the-database-before-it-migrates.md) | The server copies the database before it migrates | Accepted |
| [0101](0101-the-flatpak-remote-is-restored-against-a-record.md) | The Flatpak remote is restored from its address, against a record in the deployment | Accepted |
| [0102](0102-ci-signs-the-android-release-on-a-tag.md) | CI signs the Android release when a `v*` tag is pushed, and it ships for `arm64-v8a` alone | Accepted |
| [0103](0103-the-version-shown-comes-from-the-release-tag.md) | The version Hoard shows comes from its release tag, and any other build says `dev` | Accepted; what it says of a mistyped tag and of a tag on an old tip is superseded by 0126 |
| [0104](0104-android-repeats-a-read-on-a-dead-connection.md) | Android's HTTP client repeats a read once when its kept connection was dead; an exception to 0021 | Accepted |
| [0105](0105-no-list-uses-a-cursor.md) | No list uses a cursor; changes what 0014 says of lists that are not grids | Accepted |
| [0106](0106-a-scheduled-agent-merges-routine-dependabot-updates.md) | A scheduled agent merges Dependabot's routine `crates` and `gradle` groups; every other merge stays the owner's | Accepted |
| [0107](0107-a-windows-virtual-machine-for-iterating.md) | A Windows virtual machine on the owner's computer, for iterating over SSH; CI's `windows` job stays the check | Accepted |
| [0108](0108-a-selection-is-made-of-items.md) | A selection is made of items, not of positions | Accepted |
| [0109](0109-the-cores-grid-holds-the-selection.md) | The core's grid holds the selection; changes 0015 | Accepted |
| [0110](0110-a-change-over-many-items-is-one-request-and-one-write.md) | A change over many items is one request and one write | Accepted |
| [0111](0111-the-library-answers-what-it-changed-and-undo-reverses-exactly-that.md) | The library answers what a bulk change changed, and Undo reverses exactly that | Accepted |
| [0112](0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md) | Every action of a selection that destroys nothing has an Undo, for as long as its toast stays | Accepted; narrowed by 0119 |
| [0113](0113-a-plain-click-toggles-a-tile-while-items-are-selected.md) | While items are selected, a plain click toggles the tile | Accepted |
| [0114](0114-anyone-who-may-triage-marks-items-sensitive.md) | Anyone who may triage marks items sensitive, and is asked first when they will not see them again | Superseded by 0215 |
| [0115](0115-a-tile-shows-that-its-item-is-sensitive.md) | A tile shows that its item is sensitive, to someone who sees sensitive items | Accepted |
| [0116](0116-the-switch-that-shows-sensitive-items-is-designed-with-marking-them.md) | GNOME's switch that shows sensitive items is designed with marking them | Accepted |
| [0117](0117-the-library-tells-an-admin-of-a-trash-they-do-not-see-all-of.md) | The library tells an admin when the Trash holds items they do not see | Accepted |
| [0118](0118-the-librarys-owner-is-granted-sensitive-items-from-the-start.md) | The library's owner is granted sensitive items from the start | Accepted |
| [0119](0119-a-change-of-more-items-than-a-request-can-name-asks-first-and-has-no-undo.md) | A change of more items than a request can name asks first and has no Undo | Accepted |
| [0120](0120-a-selection-is-edited-in-a-details-pane-beside-the-grid.md) | A selection is edited in a details pane beside the grid | Accepted |
| [0121](0121-the-details-of-a-selection-show-only-what-every-item-has-in-common.md) | The details of a selection show only what every selected item has in common | Superseded by 0217 |
| [0122](0122-an-edit-over-a-selection-has-an-undo.md) | An edit over a selection has an Undo, for tags and for fields | Accepted |
| [0123](0123-title-and-description-are-not-edited-over-a-selection.md) | Title and Description are not edited over a selection | Accepted |
| [0124](0124-typed-text-over-a-selection-is-saved-by-a-button-on-its-row.md) | Typed text over a selection is saved by a button on its row | Accepted |
| [0125](0125-edits-over-a-selection-are-designed-in-a-slice-of-their-own.md) | Tags and field values over a selection are designed in a slice of their own | Accepted |
| [0126](0126-the-repositorys-rules-bind-the-owner-too.md) | The repository's rules bind the owner too, and a release tag stays | Accepted |
| [0127](0127-a-client-checks-whose-pipe-it-reached.md) | On Windows a client checks whose pipe it reached, through a connector of Hoard's own | Accepted |
| [0128](0128-a-library-on-windows-has-its-folders-permissions.md) | A library on Windows has the permissions of the folder it is in | Accepted |
| [0129](0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md) | A selection is filed into a collection from the action bar, through a chooser | Accepted |
| [0130](0130-a-drop-on-a-collection-adds-and-with-shift-moves.md) | A drop on a collection adds, and with Shift moves | Accepted |
| [0131](0131-filing-keeps-the-selection-and-taking-out-ends-it.md) | Adding a selection to a collection keeps it selected; taking it out of the collection shown ends selecting | Accepted |
| [0132](0132-deleting-a-collection-asks-first-and-has-no-undo.md) | Deleting a collection asks first and has no Undo | Accepted |
| [0133](0133-a-drag-from-a-tile-selects-it.md) | A drag from a tile selects it, and carries the selection | Accepted |
| [0134](0134-the-top-level-collections-have-a-page.md) | The top-level collections have a page of their own, and their sidebar rows a menu | Accepted |
| [0135](0135-keys-and-menu-entries-reorder-without-a-drag.md) | Keys and menu entries reorder items and collections without a drag | Accepted |
| [0136](0136-an-item-is-filed-from-its-details-by-chips-and-a-popover.md) | An item is filed from its details by chips and the plus popover | Accepted |
| [0137](0137-a-drag-resting-on-a-collection-opens-it.md) | A drag resting on a collection opens it | Accepted |
| [0138](0138-folder-tiles-of-collections-can-be-selected.md) | Folder tiles of collections can be selected | Accepted |
| [0139](0139-a-drop-that-reorders-has-an-undo-and-a-key-has-none.md) | A drop that reorders has an Undo, and a key that reorders has none | Accepted |
| [0140](0140-the-collection-shown-has-its-menu-on-the-path-bar.md) | The collection shown has its menu on the path bar | Accepted |
| [0141](0141-the-trash-takes-dropped-items.md) | The Trash's sidebar row takes dropped items | Accepted |
| [0142](0142-the-chooser-of-collections-can-make-one.md) | The chooser of collections can make a new one | Accepted |
| [0143](0143-what-takes-no-drop.md) | What takes no drop shows no target | Accepted |
| [0144](0144-a-tags-actions-are-in-the-manager-and-on-its-tile.md) | A tag's actions are in the tag manager and on its tile | Accepted |
| [0145](0145-the-tag-manager-is-a-page-of-the-window.md) | The tag manager is a page of the window | Accepted |
| [0146](0146-a-merged-tags-names-become-other-names.md) | A merged tag's names become other names of the tag it went into | Accepted |
| [0147](0147-deleting-a-tag-asks-first-unless-nothing-uses-it.md) | Deleting a tag asks first, unless nothing uses it | Accepted |
| [0148](0148-several-tags-are-selected-in-the-managers-tree.md) | Several tags are selected in the tag manager's tree | Accepted |
| [0149](0149-a-tag-is-moved-by-a-drag-and-by-move-to.md) | A tag is moved by a drag and by Move To… | Accepted |
| [0150](0150-a-rename-to-a-taken-name-offers-to-merge.md) | A rename to a name another tag has offers to merge | Accepted |
| [0151](0151-a-double-click-on-a-tags-row-opens-edit-tag.md) | A double-click on a tag's row opens Edit Tag | Accepted |
| [0152](0152-a-tags-name-and-other-names-are-one-dialog.md) | A tag's name and its other names are edited in one dialog | Accepted |
| [0153](0153-a-tag-is-not-merged-into-a-tag-beneath-it.md) | A tag is not merged into a tag beneath it | Accepted |
| [0154](0154-the-chips-builder-is-not-scheduled.md) | The chips builder is not scheduled | Accepted |
| [0155](0155-a-search-is-saved-from-the-row-above-its-results.md) | A search is saved from the row above its results | Accepted |
| [0156](0156-the-trash-is-searched-as-a-place.md) | The Trash is searched as a place | Accepted |
| [0157](0157-in-names-regular-collections-only.md) | in: names regular collections only | Accepted |
| [0158](0158-a-saved-search-is-changed-in-the-search-entry.md) | A saved search is changed in the search entry | Accepted |
| [0159](0159-a-search-is-saved-as-either-kind-of-collection.md) | A search is saved as either kind of collection | Accepted |
| [0160](0160-a-random-order-is-not-saved.md) | A random order is not saved with a search | Accepted |
| [0161](0161-more-files-speak-for-themselves-within-a-bound.md) | More files speak for themselves (Vorbis descriptions, XMP in animations and videos), within a bound on texts | Accepted |
| [0162](0162-an-avis-picture-with-b-frames-is-encoded-again.md) | An AVI's picture with B-frames is encoded again, not copied | Accepted |
| [0163](0163-left-and-right-turn-pages-and-then-go-on-to-the-next-item.md) | Left and Right turn an item's pages and then go on to the next item | Accepted |
| [0164](0164-an-items-pages-are-a-grid-of-their-own.md) | An item's pages are a grid of their own, and every page has a thumbnail | Accepted |
| [0165](0165-combining-keeps-the-first-item-and-moves-the-others-to-the-trash.md) | Combining keeps the first item and moves the others to the Trash | Accepted |
| [0166](0166-pages-are-split-out-as-separate-items-or-as-one.md) | Pages are split out as separate items or as one | Accepted |
| [0167](0167-add-as-one-item-makes-one-item-of-everything-gathered.md) | Add as One Item makes one item of everything gathered | Accepted |
| [0168](0168-a-page-joins-its-item-once-it-is-ready.md) | A page added to an item joins it once it is ready | Accepted |
| [0169](0169-a-new-item-is-made-of-the-files-that-are-fine.md) | A new item of several files is made of the files that are fine | Accepted |
| [0170](0170-a-page-leaves-its-item-by-the-trash.md) | A page leaves its item by the Trash | Accepted |
| [0171](0171-attachments-are-managed-in-the-details.md) | Attachments are managed in the details | Accepted |
| [0172](0172-attached-subtitles-play.md) | Attached subtitles play | Accepted |
| [0173](0173-a-removed-attachment-is-kept-thirty-days.md) | A removed attachment is kept for thirty days | Accepted |
| [0174](0174-subtitles-and-a-cover-belong-to-a-page.md) | Subtitles and a cover belong to a page | Accepted |
| [0175](0175-a-pages-versions-are-switched-over-the-media-and-managed-in-the-details.md) | A page's versions are switched over the media and managed in the details | Accepted |
| [0176](0176-looking-at-a-version-does-not-change-the-default.md) | Looking at a version does not change the default | Accepted |
| [0177](0177-adding-a-version-asks-whether-it-becomes-the-default.md) | Adding a version asks whether it becomes the default | Accepted |
| [0178](0178-a-version-leaves-its-page-by-the-trash.md) | A version leaves its page by the Trash | Accepted |
| [0179](0179-a-picture-is-edited-in-a-mode-of-the-viewer.md) | A picture is edited in a mode of the viewer | Accepted |
| [0180](0180-a-saved-edit-is-a-new-default-version.md) | A saved edit is a new default version | Accepted |
| [0181](0181-the-editor-turns-flips-straightens-and-crops.md) | The editor turns, flips, straightens and crops | Accepted |
| [0182](0182-only-still-pictures-are-edited.md) | Only still pictures are edited | Accepted |
| [0183](0183-an-edited-picture-is-written-as-a-conversion-writes.md) | An edited picture is written as a conversion writes | Accepted |
| [0184](0184-undoing-an-edit-deletes-the-version-it-made.md) | Undoing an edit deletes the version it made | Accepted |
| [0185](0185-a-saved-edit-is-made-as-a-pending-version.md) | A saved edit is made as a pending version | Accepted |
| [0186](0186-a-slideshow-is-a-thing-of-its-own.md) | A slideshow is a thing of its own, saved on purpose | Accepted |
| [0187](0187-the-server-alone-judges-a-names-length.md) | The server alone judges the length of a tag's or a collection's name | Accepted |
| [0188](0188-a-saved-query-is-rewritten-when-a-name-in-it-changes.md) | A saved query is rewritten when a name in it changes | Accepted |
| [0189](0189-a-date-is-within-the-years-1-to-9999.md) | A date is within the years 1 to 9999 | Accepted |
| [0190](0190-a-slideshow-plays-on-a-page-of-its-own.md) | A slideshow plays on a page of its own, at once and fullscreen | Accepted |
| [0191](0191-f5-plays-a-slideshow-and-reload-keeps-ctrl-r.md) | F5 plays a slideshow, and Reload keeps Ctrl+R | Accepted |
| [0192](0192-a-slideshow-plays-every-page-of-an-item.md) | A slideshow plays every page of an item | Accepted |
| [0193](0193-a-slideshows-transitions-are-none-crossfade-and-slide.md) | A slideshow's transitions are none, crossfade and slide | Accepted |
| [0194](0194-the-soundtrack-ducks-under-an-items-own-sound.md) | The soundtrack ducks under an item's own sound | Accepted |
| [0195](0195-a-smart-collection-can-be-a-soundtrack.md) | A smart collection can be a soundtrack | Accepted |
| [0196](0196-a-saved-slideshow-is-the-librarys.md) | A saved slideshow is the library's | Accepted |
| [0197](0197-a-saved-slideshows-source-is-a-reference.md) | A saved slideshow's source is a reference | Accepted |
| [0198](0198-a-saved-slideshow-has-a-page-and-a-double-click-plays-it.md) | A saved slideshow has a page, and a double-click plays it | Accepted |
| [0199](0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md) | A change while a saved slideshow plays is that playing's alone | Accepted |
| [0200](0200-a-layout-is-views-split-in-two-with-overlays.md) | A layout is views split in two, with overlays | Accepted |
| [0201](0201-every-view-of-a-layout-may-be-heard.md) | Every view of a layout may be heard | Accepted |
| [0202](0202-a-layout-is-changed-while-it-plays.md) | A layout is changed while it plays | Accepted |
| [0203](0203-an-overlays-opacity-is-its-own.md) | An overlay's opacity is its own | Accepted |
| [0204](0204-filing-answers-what-it-renumbered.md) | Filing answers what it renumbered | Accepted |
| [0205](0205-the-windows-player-is-watched-by-the-app.md) | FFmpegInteropX plays on Windows, and the app watches it: waiting, breaking, ending early, AV1's decoder | Accepted |
| [0206](0206-an-admin-sees-a-sign-of-failed-jobs-outside-library-settings.md) | An admin sees a sign of failed jobs outside Library Settings | Accepted |
| [0207](0207-sharing-and-adding-a-device-are-in-library-settings.md) | Sharing and adding a device are in Library Settings | Accepted |
| [0208](0208-every-admin-sees-the-invites-that-are-waiting.md) | Every admin sees the invites that are waiting | Accepted |
| [0209](0209-a-hidden-built-in-field-keeps-its-values.md) | A hidden built-in field keeps its values | Accepted |
| [0210](0210-the-gnome-app-keeps-device-tokens-with-libsecret.md) | The GNOME app keeps device tokens with libsecret | Accepted |
| [0211](0211-the-library-fetches-private-addresses-only-for-an-admin.md) | The library fetches private addresses only for an admin | Accepted |
| [0212](0212-items-picked-by-hand-are-filed-though-their-grid-changed.md) | Items picked by hand are filed though their grid changed | Accepted |
| [0213](0213-selecting-ends-with-the-last-item-taken-out.md) | Selecting ends when the last selected item is taken out again | Accepted |
| [0214](0214-back-is-kept-by-the-app-not-the-core.md) | Back is kept by the app, not the core | Accepted |
| [0215](0215-marking-sensitive-is-offered-only-where-sensitive-items-show.md) | Marking sensitive is offered only where sensitive items show; the library still accepts it from anyone who may triage | Accepted |
| [0216](0216-the-details-of-a-selection-shrink-the-grid-and-move-no-tile.md) | The details of a selection shrink the grid and move no tile | Accepted |
| [0217](0217-the-details-of-a-selection-name-the-tags-only-some-items-carry.md) | The details of a selection name the tags only some items carry | Accepted |
| [0218](0218-the-windows-spikes-generate-from-the-generators-unreleased-upgrade.md) | The Windows spikes generate C# from the generator's unreleased upgrade | Accepted |
| [0219](0219-the-windows-apps-rust-is-built-before-its-bindings.md) | The Windows app's Rust is built before its bindings | Accepted |
| [0220](0220-the-desktop-apps-share-their-supervisors-rules.md) | The desktop apps share their supervisor's rules, and no job object ends the server | Accepted |
