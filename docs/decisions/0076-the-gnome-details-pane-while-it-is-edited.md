# 0076: In the GNOME details pane every field is a row, typed text saves on Enter or on leaving, and Page Up and Page Down step from inside it

- Date: 2026-12-16
- Status: Accepted

## Context

[Decision 0066](0066-gnome-details-are-edited-in-m2.md) moved editing an item's tags and
fields in the GNOME details pane into M2 and asked for its design first. The pane as
`gnome-details` built it only shows: the title large, a row for each field that has a
value, and the keys that step from item to item left to whatever in the pane has the
focus ([gnome-screens.md](../design/gnome-screens.md#pointer-and-keys), approved
2026-12-08).

Editing does not fit that form as it stands. A field with no value has no row to type
in. The server's two edit endpoints take no version of the item, so a field keeps the
last value written, and an edit can fail when the library does not answer. Going
through a run of items and tagging each is the use the pane is kept open for
([search-and-viewing.md](../design/search-and-viewing.md#tagging-ergonomics)), and with
the focus in the tag entry no key stepped to the next item.

## Decision

The owner chose, on 2026-12-16, the recommended option of each:

- **Every field has a row on every item**, set or not, in one order, for someone who
  may edit; over a row only for a field with a value, and a button to add another.
- **The title and the description are rows** like the fields; over the large text
  edited in place.
- **Page Up and Page Down step to the previous and the next item from anywhere on the
  viewer's page**, the details' rows included, and the focus stays on the same
  control. This changes the keys approved on 2026-12-08, which left them to the pane.
- **Typed text saves on Enter and when the focus leaves its row;** over an apply
  button, and over saving while typing. A pick saves when it is made.
- **A save that fails is shown by kind:** typed text stays in its row, marked, with
  the reason and Try Again; a pick goes back to what the library holds and a toast
  says so.
- **Text being typed stays when another device changes its field,** with a note under
  the row; saving replaces the other value, and Escape shows it.
- **A date is edited as its day,** typed as year, month and day or chosen in a
  calendar. Its time of day is kept, and a value set where there was none is at noon
  ([decision 0041](0041-a-custom-date-is-a-moment.md)).

With the design, on the same day, the owner approved what the session had settled in
writing it: Artist is edited beside Rating, Source and Created, as the server's
endpoint has it, where [decision 0066](0066-gnome-details-are-edited-in-m2.md) named
three; the fields' order is Rating, Artist, Source, Created, the custom fields by
name, Added, Changed; Ctrl+T, "Add tags", puts the focus in the tag entry; Backspace
in the empty tag entry moves the focus to the last chip and removes nothing; quitting
waits two seconds at most for an edit on its way; and the roadmap's
`gnome-details-fields` is two slices, `gnome-details-text` and `gnome-details-picks`.

On 2026-12-17 the owner approved five points the review of the design had added: the
core's edit commands name their item by id, and an edit runs to its end once it is
begun; the editing form stays while the next item's details are read; text typed in
the tag entry and not entered is dropped at a step to another item; a toast's Try
Again goes when its row is edited again or its item is left; and Ctrl+T does nothing
for someone who may not edit.

Someone who may not edit keeps the pane as it was built, but for Page Up and Page
Down. The design that follows from these is [gnome-screens.md](../design/gnome-screens.md#editing-the-details),
[interaction.md](../design/interaction.md#editing-in-the-details) and
[core.md](../design/core.md#editing-an-item).

## Consequences

- The pane has two forms, one for each kind of role, and the editing form keeps its
  rows from item to item where the built one redraws itself.
- Escape on the viewer's page gains two steps: it puts back unsaved text, then moves
  the focus from the details to the media, before it does what it did.
- The core's viewer lists every field the library has, with its type and its choices,
  where it listed only the values an item has. Both apps' built details change with it.
- The grid under an open viewer does not reload, so an item whose tag was the search
  stays in the run while it is being tagged. A notice of this device's own edit, which
  today marks that grid as one that may have changed, is met as another device's is,
  in place, so that going back does not find the pill after every tag.
- Text that could not be saved is dropped when its item is left, with a toast: nothing
  is kept to send later, and nothing is retried by itself.
- A pane in a library with many custom fields is long. Hiding the built-in fields a
  library does not use is issue #49; hiding unset fields is a later choice if the
  length proves a burden.
- Nothing undoes an edit in M2. A tag removed by mistake is typed again.
