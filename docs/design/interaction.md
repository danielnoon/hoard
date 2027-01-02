# Interaction model

How a person moves through Hoard: the areas of each app, the ways between them, and
what each screen is for. The three apps (GNOME, Android, Windows) share one model and
differ in how their toolkit expresses it. The core's view-models are cut from the
[last part of this file](#what-each-screen-needs-from-the-core).

- Every area of v1 is here coarsely. The flows M2 builds are here in detail.
- The GNOME app's M2 screens are taken to the level a slice builds from (the widgets,
  the exact layout, narrow and wide windows, the copy) in
  [gnome-screens.md](gnome-screens.md), and the Android app's in
  [android-screens.md](android-screens.md).
- The Windows app is designed and not built. Its basic flows are
  [below](#windows-the-basic-flows) and its screens are in
  [windows-screens.md](windows-screens.md), written by reference to the GNOME app's:
  the two desktop apps behave alike wherever the platform allows.
- M3 and M4 begin with design slices that detail what is coarse here.

Mockups are in [`mockups/`](mockups/README.md). A reference such as
[gnome/library](mockups/gnome/library.png) (4) means callout 4 on that picture; the
legend of every picture is in its `.html` source and in the gallery,
[`mockups/index.html`](mockups/index.html). A mockup shows what is on a screen and where.
It does not fix spacing, wording or icons: those are each app's design file's to settle.

## The shared model

### Words

| Word | Meaning |
|---|---|
| **Place** | Somewhere in a library that has a grid of its own: All, the Inbox, the Trash, a collection, a tag, and the top level of collections. |
| **Search** | A query run in a **scope**: one place and everything beneath it, or the whole library. |
| **Grid** | The items of one place or one search, as tiles, in one order. |
| **Viewer** | One item filling the window or screen, reached from a grid and stepping through that grid's items. |
| **Details** | What is known about an item: title, description, tags, collections, fields, files. |

Place, scope, grid, viewer and details are in the
[glossary](overview.md#glossary) and are used with these meanings in the core's
view-models and in every app.

### Places

- **All** holds every ready item that is not in the Trash, the Inbox's items included.
  A new file is therefore never out of sight: it appears once it is ready (its file
  read, converted if its format is outside the [set](server.md#formats), and its
  thumbnail made or found impossible), in every place it belongs to at once. Until then it is
  [processing](data-model.md#state), and only the upload list shows it
  ([decision 0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)).
- **Inbox** holds the items nobody has triaged. **Trash** holds what was deleted. Both
  are flat grids.
- A **collection** or a **tag** is hierarchical: its grid begins with a folder tile for
  each child, then the items directly in it. Opening a folder tile goes one level
  deeper. A smart collection has no children and its grid is its query's result.
- The top level of collections and the top level of tags are lists of folder tiles with
  no items of their own, and a search started there looks everywhere. The top level
  of tags is not a place; the top level of collections is one
  ([Collections](#collections)), to arrange them in.
- The number on a folder tile counts what is in it and beneath it.
- A **saved slideshow** is a place too, from M3: it shows no grid but the slideshow's
  page ([A saved slideshow](#a-saved-slideshow)).
- The Inbox is a place from M2. On GNOME, M2 also marks an item triaged, moves one to
  the Trash, and shows the Trash as a place, with Restore, deleting one item for good
  and Empty, each on one item at a time
  ([decision 0081](../decisions/0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md)):
  [Acting on an item's state](#acting-on-an-items-state), and on GNOME
  [gnome-screens.md](gnome-screens.md#an-items-state). The same over
  [a selection](#a-selection) is M3's. On Android all of it arrives in M4. The basic Windows app does what the GNOME
  app of M2 does.

### Grids

- **A tile is a square, and every tile in a grid is the same size**, because a grid is
  sized from its item count and fetched by position
  ([decision 0014](../decisions/0014-grid-fetched-by-position.md)). A picture is shown
  whole inside its square as far as 2:1 either way; a longer one is cut to 2:1 from its
  middle. The square behind it is faintly tinted so the grid stays even.
- A badge on a tile says what is not a still image: a video's or a sound's length, a
  page count, an animation ([gnome/library](mockups/gnome/library.png) (7)).
- **Order** is chosen outside the query text, per place, and remembered per place on
  that device. A place offers every field but the built-in ones the library
  [hides](#fields). All, the Inbox and tags start newest added first. A regular
  collection starts in its own order; a smart collection in its saved sort; the Trash
  most recently trashed first. Every search starts newest added first, but one in the
  Trash, which starts most recently trashed first, and an order
  chosen while searching lasts for that search and is not kept (owner, 2026-12-10,
  with `vm-library`). Tile size is stepped, each app choosing its own steps
  (each has four), and belongs to the window or app, not to the place
  ([decision 0031](../decisions/0031-gnome-design-changes-three-points.md)).
- **A search result is always flat**: no folder tiles, whatever the scope.

### Search

- The query is text, in the language of
  [search-and-viewing.md](search-and-viewing.md#query-language), and stays visible and
  editable while its results are shown.
- A search started inside a place is scoped to that place and everything beneath it. A
  two-way switch widens it to the whole library and back. Started in All, or at the
  top level of collections or tags, there is no switch. The scope is state beside the
  query, not text inside it.
- A search scoped to a smart collection runs as its saved query and the typed one
  together, `(saved) (typed)`, since the server has no scope for one (issue #84); a
  mistake is marked in the typed text, and one in the saved part is the collection's
  own ([decision 0052](../decisions/0052-a-smart-collections-search-combines-its-query.md)).
  `in:` names regular collections only
  ([decision 0157](../decisions/0157-in-names-regular-collections-only.md)).
- **The Trash is searched as a place** (M3, designed;
  [decision 0156](../decisions/0156-the-trash-is-searched-as-a-place.md)): a search
  started there looks in the Trash alone and cannot be widened, and no other search
  finds a trashed item. The query language has no word for it. Its results are the
  Trash's items, with the Trash's actions. In M2 the Trash offers no search.
- The grid follows the query as it is typed (GNOME) or when it is submitted (Android).
  While a query is incomplete or wrong, the last good result stays on screen, and the
  mistake is marked in the entry with its reason close by, where each app's design
  puts it. Nothing pops up. An unfinished
  query (a quote not closed, a key with no value yet) is waited for, not complained
  about.
- Suggestions complete the word at the cursor: tags by name or alias, and field names
  where one fits. From M3 (designed) they complete a value too, after a key whose
  values the library knows all of: what an item is, its kind, yes or no, a choice, a
  user, a collection's path.
- Leaving a search returns to the place it started from, as it was.
- Saving a search as a smart collection (M3, designed;
  [decision 0155](../decisions/0155-a-search-is-saved-from-the-row-above-its-results.md))
  writes the scope into the saved query, so a smart collection needs no scope of its
  own. It is offered beside the results to someone who may make collections; it asks
  a name, where, and which kind: a smart collection that keeps updating, or a
  regular one holding the items found now
  ([decision 0159](../decisions/0159-a-search-is-saved-as-either-kind-of-collection.md)).
  It shows what will be saved, and saves the order the results are in, but a random
  one, which a smart collection does not keep
  ([decision 0160](../decisions/0160-a-random-order-is-not-saved.md)). The app then
  shows the new collection.
- A saved search is changed as a search (M3, designed;
  [decision 0158](../decisions/0158-a-saved-search-is-changed-in-the-search-entry.md)):
  its query goes into the search, the results follow as it is edited, and the screen
  says which collection is being changed, with a way to save and a way out. The
  order chosen meanwhile is saved with it. It is for someone who may arrange
  collections.
- A chips builder is not scheduled
  ([decision 0154](../decisions/0154-the-chips-builder-is-not-scheduled.md)).

### Viewer and details

- Opening a tile shows that item in the viewer. Previous and next step through the
  whole grid it came from, by position, across kinds.
- Leaving the viewer returns to the grid, scrolled to the item last shown.
- The grid's thumbnail is shown at once, enlarged, and the file replaces it when it has
  loaded. Something that says "waiting" appears only after a second of waiting.
- What the viewer shows is always a file in the [set](server.md#formats), which both
  apps show and play, so no item is one device's and not another's. Where the library
  converted the file that was added, the item's menu also offers the original to
  another app, and the details name its format and size
  ([decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
- A video or a sound plays in the viewer and, from M3, in [a slideshow](#a-slideshow), and nowhere else: no mini-player, no queue. In the viewer it
  starts when its item is opened and stops when the viewer moves to another item or
  closes.
- There is one details surface for the life of each app. It shows an item, and it is
  where the item's tags and fields are edited, each edit saving itself: on GNOME in M2
  ([decision 0066](../decisions/0066-gnome-details-are-edited-in-m2.md)), on Android
  from M4, on Windows in its basic app ([Editing in the details](#editing-in-the-details)). Filing the item into
  collections from it is M3's ([Collections](#collections); Android: M4).
  It stays open from item to item, which is what
  [tagging](search-and-viewing.md#tagging-ergonomics) asks for.
- A tag or a collection named in the details is a way to that place. Going back from
  there returns to the item it was followed from.
- Every app reopens where it was left: the same library, place and scroll position.

### Editing in the details

The rules every app shares (owner, 2026-12-16,
[decision 0076](../decisions/0076-the-gnome-details-pane-while-it-is-edited.md)).
GNOME's pane is in [gnome-screens.md](gnome-screens.md#editing-the-details) and
Windows' in [windows-screens.md](windows-screens.md#details); Android's is M4's design
slice, which starts from these.

- **Who.** Someone whose role may edit items. For anyone else the details only show,
  and nothing in them suggests an edit
  ([below](#what-a-role-cannot-do-is-not-shown)).
- **What.** An item's tags, added with suggestions and removed, a new tag made by
  typing its name; its title and description; the built-in fields a person sets
  (rating, artist, album, source, the content date); the values of the custom fields the
  library has. Defining fields, filing into collections, and marking an item
  sensitive, triaged or trashed are not edits of the details in M2.
- **Every field has its place** in the details of someone who may edit, whether the
  item has a value for it or not, in one order on every item: the built-in ones, but
  those the library [hides](#fields), then the custom ones in the library's order.
- **Each edit saves itself.** Something picked (a rating, a date, a choice, a yes or
  no, a tag added or removed) is saved when it is picked. Text that is typed is saved
  when it is confirmed or left, never half typed. Nothing says that a save worked, and
  an edit has no undo: the value before is typed or picked again ([decision
  0112](../decisions/0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md)).
- **The details show what the library holds,** and an edit from the moment it is
  made. The exception is text that was typed and is not saved, which stays where it was typed, marked, until it is saved or put
  back, so that typing is not lost.
- **What is typed is taken as it is meant, where that is plain** (owner, 2026-12-16).
  The source is any text, "Scanned artwork" as much as an address, and is a link when
  it is an address ([decision 0077](../decisions/0077-an-items-source-is-any-text.md)). A web
  address typed without `https://` gets it. A number may be typed with a comma.
- **Text that is not valid** (a web address that is not one, a number that is not one)
  is never sent: it is marked where it was typed, with the reason close by, as a
  mistake in a query is.
- **A save that fails.** Typed text stays, marked, with the reason and a way to try
  again where that can help. A pick goes back to what the library holds, and a short
  message says what could not be saved, with a way to try again where that can help.
- **Nothing is tried again by itself** and nothing waits for the library to come back:
  an edit made while the library cannot be reached fails. Leaving an item drops text
  that was not saved, and says so.
- **A change from another device** shows in place. Text being typed stays, with a mark
  that the value changed elsewhere; saving it replaces the other value, because the
  library keeps the last one written. Tags are added and removed one by one, so two
  devices never undo each other's tags ([data-model.md](data-model.md#tags)).
- **An edit does not move the run being viewed.** The grid under the viewer stays as
  it is while the viewer is open, so an item edited out of the place or the search it
  was opened from is still there to step back to. Back in the grid, a tile that only
  changed has changed in place; where an item moved or left, the grid reloads at its
  top and shows its pill elsewhere ([A library that changes](#a-library-that-changes)).
- **Going through a run of items** keeps the details open and, on GNOME, the keyboard
  where it is: enter a tag, step, and type the next item's.

### Acting on an item's state

The rules every app shares (owner, 2026-12-23,
[decision 0083](../decisions/0083-how-the-gnome-app-acts-on-one-items-state.md)).
GNOME's screens are in [gnome-screens.md](gnome-screens.md#an-items-state) and
[its Trash](gnome-screens.md#the-trash), Windows' in
[windows-screens.md](windows-screens.md#an-items-state); Android's are M4's design
slice, which starts from these.

- **Who.** Someone whose role may triage marks an item triaged, moves one to the
  Trash, sees the Trash and restores from it. Only an admin deletes for good, one item
  or the whole Trash ([auth.md](auth.md)). For anyone else none of it shows
  ([below](#what-a-role-cannot-do-is-not-shown)).
- **What.** Four actions on one item, from its place in a grid and from the viewer,
  and one on the Trash:
  - **Move to Trash.** The item leaves every place but the Trash.
  - **Mark as triaged.** The item leaves the Inbox and stays everywhere else. Nothing
    else takes an item out of the Inbox, and M2 has no lasting way to put one back.
  - **Restore**, in the Trash. The item is back in every place it was in, the Inbox
    included if it had not been triaged.
  - **Delete for good**, in the Trash: the item and the files nothing else uses.
  - **Empty**, of the Trash: the same for everything in it.
- **Only what destroys asks first.** Moving to the Trash, marking triaged and restoring
  act at once. Deleting for good and emptying ask, and say that it cannot be undone.
- **What a slip could do is followed by a way back.** After Move to Trash and Mark as
  triaged a short message says what was done and offers to undo it, for a few seconds.
  The undo of a mark puts that one item back in the Inbox. Only the latest action has
  its undo. Restore says nothing: the Trash is its way back. Over
  [a selection](#a-selection) the message stays, and Restore has its undo too.
- **It shows at once.** In a grid the item is marked as on its way and is gone when the
  library has answered; the grid keeps its place and shows no pill, since it is the
  user's own doing. In the viewer the next item still in the run shows at once, or
  the nearest before it at the end of the run, or the grid when there is no other.
- **The viewer moves on only when the item left what is being gone through:** always
  for a move to the Trash, and for a restore or a delete made in the Trash; for a
  mark, when the run is the Inbox's.
  Otherwise it stays on the item, which no longer offers the action.
- **The run being viewed does not move**, as for [an edit](#editing-in-the-details):
  positions and the count stay while the viewer is open, and the item acted on keeps
  its position. Stepped back to, an item that was triaged or restored shows as it is;
  one in the Trash says so and offers Restore; one deleted for good is gone. Nothing
  later in the run is skipped or shown twice for it.
- **Back in the grid**, the grid has caught up without a pill: what left is not in it,
  and it is shown at the item last viewed.
- **The Trash** is a flat grid, most recently trashed first, searched as a place from
  M3 ([Search](#search)).
  Its viewer is the same viewer; what is offered follows the item, so an item in the
  Trash offers Restore and deleting, and no other does. Its details only show, for
  everyone: an item is restored before it is edited.
- **Emptying is the library's work**, a batch at a time
  ([server.md](server.md#trash)). Its progress shows in the Trash, on every device that
  shows the Trash, whichever asked. It cannot be cancelled, and an item restored before
  its batch is kept.
- **A failure** leaves the item where it was and says what could not be done, with a
  way to try again where that can help. **Nothing is tried again by itself**, and
  nothing waits for the library to come back.

### A selection

The rules every app shares for acting on many items (owner, 2026-12-28, decisions
[0108](../decisions/0108-a-selection-is-made-of-items.md) to
[0115](../decisions/0115-a-tile-shows-that-its-item-is-sensitive.md)). Designed by
`design-gnome-selection`. On GNOME the mode is built, with marking as triaged, moving to
the Trash, restoring, deleting for good, marking sensitive and their Undo
([gnome-screens.md](gnome-screens.md#selecting)); Android's and Windows' are M4's design
slices, which start from these. What it asks of the library and of the core is in
[server.md](server.md#many-items-at-once) and [core.md](core.md#a-selection).

- **Who.** Selecting is offered to someone whose role allows at least one of a
  selection's actions. As designed here those need the right to triage, the right to
  edit items, the right to reshape (for [combining](#combining)), or an admin, and a
  role has the first two together; the slices that add playing may widen it.
  For anyone else
  nothing of it shows ([below](#what-a-role-cannot-do-is-not-shown)).
- **What can be selected.** The items of one grid: a place, or a search's result. A
  selection never spans two grids. A tag's folder tile is not selected; collections
  are selected among themselves, never with items ([Collections](#collections)).
- **Selecting is a mode** ([decision
  0113](../decisions/0113-a-plain-click-toggles-a-tile-while-items-are-selected.md)).
  While it lasts, a plain click or tap on a tile selects it or takes it out again, the
  screen says how many are selected, and the actions are within reach. A click does not
  open an item meanwhile; an app keeps another way to look at one. The mode can
  begin with nothing selected, by a button that begins it, and then offers nothing to do
  but select.
- **What it is made of.** Items, not positions: either the items picked, or
  **everything in the result** less the items taken out again, which is what Select All
  makes ([decision 0108](../decisions/0108-a-selection-is-made-of-items.md)). So an
  action reaches what was picked, whatever the grid has become since. Select All over
  100,000 items is as quick as over ten, and loads none of them.
- **A range made by hand** (from one tile to another, or swept over) may cover tiles
  that are not loaded. They show as selected at once; the app learns which items they
  are in the background, and an action taken meanwhile waits for that. If the result
  moved meanwhile, so that the app cannot tell which items the range covered, the
  part it had not loaded is dropped from the selection and the app says so.
- **The count** is the number of items picked, or the result's total less those taken
  out. It is what the person selected, and can be a little more than the library then
  changes: the message afterwards gives the number changed.
- **It lasts** through a reload, the grid's own or the person's, through a new order,
  a new tile size and a resized window, and under a viewer opened from it.
- **It ends** when the mode is left, when the last selected item is taken out again
  ([decision 0213](../decisions/0213-selecting-ends-with-the-last-item-taken-out.md)), when
  an action of the table below is taken, with a new search (its text or its scope), and with leaving the place. An
  [edit](#edits-over-a-selection) does not end it. Nothing asks first: a selection is
  cheap to make again, and nothing was done.
- **An item this device takes out of the result by acting on that one item** (moved
  to the Trash from the viewer, say) leaves the selection. What another device takes
  out stays picked until the library is asked, which skips it. What an edit over the
  selection takes out stays picked too ([below](#edits-over-a-selection)).
- **Everything in the result means the result as it was read.** Items added to the
  library since the grid was last loaded are not acted on, since nobody saw them
  selected ([server.md](server.md#many-items-at-once)).

**The actions** of a selection, as designed here:

| Action | Where | Who |
|---|---|---|
| Move to Trash | Every grid but the Trash's | May triage |
| Mark as triaged | The Inbox, and a search of it | May triage |
| Mark as sensitive, and as not sensitive | Every grid but the Trash's | May triage, and sees sensitive items on this device ([Marking sensitive](#marking-sensitive)) |
| Restore | The Trash | May triage |
| Delete for good | The Trash | An admin |
| Combine into one item ([Combining](#combining)) | Every grid but the Trash's, with two items or more selected | May reshape |

Adding and removing tags and setting a field's value are
[edits over a selection](#edits-over-a-selection), below. Filing into a collection
and taking out of one are under [Collections](#collections). Playing as a slideshow
is under [A slideshow](#a-slideshow). Each has its
place among the actions.

- **One action, one change.** The library takes a selection's change of state whole or
  not at all ([decision
  0110](../decisions/0110-a-change-over-many-items-is-one-request-and-one-write.md)).
  An item already in the state asked for, and one that is gone or no longer seen, is
  passed over and is no failure.
- **It shows at once.** The mode ends and the selected tiles on screen are marked as
  on their way. When the library has answered the grid reloads in place, without a
  pill, and a message says what was done to how many: the number the library changed.
  When it changed nothing, the message says that.
- **Only what cannot be taken back asks first.** Deleting for good asks, with the
  count, and says that it cannot be undone. So does any action on more items than have
  an Undo (below). Nothing else asks.
- **More items than one request can name** (a number the library sets, not under
  100,000; owner, 2026-12-28, [decision
  0119](../decisions/0119-a-change-of-more-items-than-a-request-can-name-asks-first-and-has-no-undo.md)).
  Everything in a result of more items than that can still be acted on: the app asks
  first, saying that it cannot be undone from the app, and the message afterwards
  offers no Undo. A selection picked by hand of more items than that cannot be acted
  on: the app says so, the selection stays, and Select All or fewer items is the way.
- **Everything in a smart collection is what its query matched when it was read.** If
  another device has changed the query since, nothing is changed, and the app says
  that the collection changed.
- **Deleting a selection for good is the library's work in the background**, as
  emptying the Trash is: a batch at a time, with its progress in the Trash on every
  device that shows it, not to be cancelled, and an item restored before its batch is
  kept.
- **A failure** leaves every item where it was and says what could not be done, with a
  way to try again where that can help, which acts on the same selection though the
  mode is over.

**Undo** ([decision
0112](../decisions/0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md)):

- **Every action of a selection that destroys nothing can be undone**, Restore
  included: its message offers Undo, and stays until it is dismissed or another
  message takes its place, whatever that message is about. A slip over four hundred
  items is not given five seconds. The one exception is an action on more items than
  one request can name, which asked first (above).
- **An Undo that fails keeps its offer**: the message that says so stays as the first
  did, with a way to try again. An Undo that changed nothing, because the items have
  changed since, says that.
- **Undo reverses exactly what the action changed** ([decision
  0111](../decisions/0111-the-library-answers-what-it-changed-and-undo-reverses-exactly-that.md)):
  the library says which items it changed, and Undo puts those back and no others. An
  item that was already triaged before Mark as triaged is not returned to the Inbox.
- **Only the latest action has its undo**, for one item and for many alike. It is not
  a history, and nothing is redone. It is the app's, held in memory: it does not
  outlive the window it was offered in.
- **The undo's key** (Ctrl+Z on a desktop) does what the message's Undo does, while
  the message shows, except in a text entry, for one item's message too.
- **One item, outside the mode, is as it was:** a message for a few seconds after Move
  to Trash and Mark as triaged, and none after Restore
  ([above](#acting-on-an-items-state)).
- **An edit in one item's details has no undo**: each saves itself and shows what it
  saved, and the value before is typed or picked again. An edit over a selection has
  one ([below](#edits-over-a-selection)).
- **What destroys has none**: deleting for good, of one item, of a selection and of
  the whole Trash.

#### Edits over a selection

Designed by `design-gnome-selection-edits` (owner, 2026-12-28, decisions
[0120](../decisions/0120-a-selection-is-edited-in-a-details-pane-beside-the-grid.md) to
[0123](../decisions/0123-title-and-description-are-not-edited-over-a-selection.md)). The
core's part is built ([core.md](core.md#a-selection)). GNOME shows the tags
([gnome-screens.md](gnome-screens.md#the-details-of-a-selection)) and not yet the fields;
no other app shows either.

- **Who.** Someone who may edit items. Not in the Trash: an item there is not edited,
  one or many.
- **Where.** The details of the selection: a form like one item's details, shown
  with the grid while items are selected. Opening it does not end
  the mode, and neither does an edit: the selection stays, to be edited again or
  acted on.
- **What can be edited.** Tags, and the fields a person sets: the built-in ones
  (rating, artist, album, source, created), but those the library [hides](#fields),
  and every custom field. Not the title and
  not the description, which are one item's
  ([decision 0123](../decisions/0123-title-and-description-are-not-edited-over-a-selection.md)).
- **It tells apart the tags every selected item carries and those only some do**
  ([decision 0217](../decisions/0217-the-details-of-a-selection-name-the-tags-only-some-items-carry.md)),
  each of the second with how many carry it. Those most items carry come first, and
  there is a limit to how many are named, so what is shown stays small however many
  items are selected. A field shows its value where all hold the same; one they differ in
  shows no value and says only that they differ. The library works this out; an app loads
  no item for it. Not built: the tags only some carry (`summary-some-tags`,
  `gnome-selection-tags`); until then the app lists only those every item carries, and
  removes any other by its name.
- **Four edits.** Add a tag to every selected item. Remove a tag from every selected
  item that carries it. A tag only some carry can be given to the rest or taken off
  those that have it, each in one press. Set a
  field's value on every selected item. Clear a field on every one.
- **Each edit is one change, saved when it is made**, as in one item's details, and
  taken by the library whole or not at all, as a selection's every change is. Text
  that is typed is the exception: it is saved by a Save button that its row shows
  once it is typed in, or by the key that enters it, and never by leaving the row,
  which puts back what was there (owner, 2026-12-28, [decision
  0124](../decisions/0124-typed-text-over-a-selection-is-saved-by-a-button-on-its-row.md)). A click on a tile leaves the
  row, and a half-typed value must not reach four hundred items by that.
- **Each edit has an Undo** ([decision
  0122](../decisions/0122-an-edit-over-a-selection-has-an-undo.md)), by the rules of
  [Undo](#a-selection) above: the message says what was done to how many items and
  stays; only the latest has it. Undoing a tag takes it off, or gives it back to,
  exactly the items the edit changed. Undoing a field puts back on each item the
  value it held before, which the library answered with the edit.
- **More items than one request can name** is as for any action of a selection: the
  edit asks first and has no Undo.
- **An item that an edit takes out of the result** (a tag removed in that tag's own
  place; a search that no longer matches) leaves the grid when it reloads. Picked by
  hand, it stays in the selection until the mode ends and is still counted, so the
  next edit and an Undo still reach it; an app cannot tell which items an edit took
  out of a search. Everything in the result is always the result as it stands.
- **An Undo that can no longer be done** (the tag was deleted since, the field or its
  choice is no more) changes nothing and says so, with no way to try again.

#### Marking sensitive

Sensitive keeps an item out of sight of everyone who has not been granted it and
turned it on for the device in hand ([auth.md](auth.md#sensitive-items)). The grant is
an admin's, in Library settings; the device's switch is in App settings.

- **Who marks.** Someone who may triage and to whom sensitive items are shown on the
  device in hand. Nobody else is offered it, so nobody hides items from themselves
  ([decision
  0215](../decisions/0215-marking-sensitive-is-offered-only-where-sensitive-items-show.md)).
  The library itself accepts the change from anyone who may triage.
- **What is marked.** One item from its place in a grid and from the viewer, or a
  selection. Nothing is asked. The items stay where they are, a message says what was done and offers Undo, and each sensitive item's
  tile carries a small mark, so the grid shows what is marked
  ([decision 0115](../decisions/0115-a-tile-shows-that-its-item-is-sensitive.md)).
  What is offered follows what is selected: marking unless every item is already
  marked, unmarking unless none is, and both for a selection whose items the app does
  not all know.
- **In the Trash** neither is offered: an item is restored first.
- **The device's switch** shows only to someone who has been granted sensitive items.
  The library's owner is, from the start ([auth.md](auth.md#sensitive-items)). Turning
  it on or off reloads what is shown. When they stop being shown, a message about
  marking that still offers Undo or Try Again is taken down, and one that comes later
  offers neither.
- **A Trash that holds what its admin does not see** says so, and can still be emptied
  ([decision
  0117](../decisions/0117-the-library-tells-an-admin-of-a-trash-they-do-not-see-all-of.md)):
  the library tells someone who may empty the Trash whether it holds anything hidden
  from them, never which or how many.

GNOME has all of this but the granting, which waits for its Library settings.

### Collections

The rules every app shares for filling and arranging collections (owner, 2026-12-28,
decisions [0129](../decisions/0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md)
to [0143](../decisions/0143-what-takes-no-drop.md)). Designed by
`design-gnome-collections` and not built, but for making a collection, which GNOME
has from M2, and the core's filing ([core.md](core.md#collections)), with no screen
yet. GNOME's screens are in [gnome-screens.md](gnome-screens.md#collections);
Android's and Windows' are M4's design slices, which start from these. What it asks
of the library and of the core is in [server.md](server.md#collections) and
[core.md](core.md#collections).

- **Who.** Someone who may edit items files them into a regular collection, takes
  them out and reorders them. Someone who may arrange collections renames, moves,
  nests, reorders and deletes them. Making one has its own right. Today an editor and
  an admin have all three ([auth.md](auth.md#users-and-roles)); for anyone else none
  of it shows ([below](#what-a-role-cannot-do-is-not-shown)).
- **Filing adds.** An item filed into a collection is added there, at its end, and
  stays wherever else it was. One already there is passed over. Taking it out of a
  collection leaves it in the library and in every other collection.
- **Only a regular collection is filed into.** A smart collection is a saved search:
  nothing is put into it or taken out of it by hand, and an item's details never list
  one.
- **One item** is filed and taken out from its details, each change saved as it is
  made, with no undo, as its tags are; and from its tile, with a message that offers
  to undo for a few seconds.
- **A selection** is filed through a chooser of collections, which can make a new
  one, and is taken out of the collection being shown. Adding keeps the selection and
  the mode, as an [edit](#edits-over-a-selection) does; taking out ends the mode, as
  an action does. Each is one change, whole or not at all, and has an
  [Undo](#a-selection) by the rules of a selection: the message stays, and more items
  than one request can name asks first and has none.
- **Undo puts back exactly.** The undo of an add takes out the items the library
  added and no others. The undo of a removal puts each item back where it was in the
  collection's order.
- **Dragging** is for a pointer. A drag that begins on a tile selects it and carries
  the selection. Dropped on a regular collection, the items are added to it; with the
  platform's key for a move (Shift on a desktop), and dragged out of a regular
  collection's own grid, they are also taken out of that one, as one change with one
  Undo. Dropped on the Trash they are moved to it. One item dragged is a selection
  of one, with everything that follows for a selection. A drag that rests on a collection
  for half a second opens it, so that a collection inside it can be dropped on.
  Nothing is dragged out of the app.
- **What takes no drop shows none.** The collection whose grid the items were
  dragged out of, the collection a dragged collection is directly inside already, a
  collection dragged onto itself or into what it holds, and a smart collection, are
  no targets. Nothing is dragged out of the Trash.
- **Everything a drag does has another way**: the chooser, the keys and the menus.
- **Files dragged in from outside** and dropped on a regular collection are added to
  the library and filed there; dropped anywhere else they go to the place shown, as
  in M2.
- **An order is changed by hand only where it is shown.** A regular collection's
  items are reordered in its grid while that shows the collection's own order and no
  search; collections are reordered among their siblings wherever they show. Several
  things moved together end up side by side, in the order they had. A drop that
  reorders has an Undo; a key that moves something one place has none, since the
  opposite key is its way back.
- **The top level of collections is a place to arrange them in**, though it has no
  items and a search there looks everywhere: its folder tiles are dragged and
  selected like any others.
- **A collection's own actions** are Rename, Move To, a new collection inside it and
  Delete, wherever the collection shows: in the list of places, on its folder tile,
  and for the one being shown, beside its name.
- **Moving** puts a collection, with everything in it, inside another regular
  collection or at the top level, at the end of its new siblings. It has an Undo that
  puts it back where it was. A collection is never copied.
- **A name is unique among its siblings.** A rename or a move the library refuses for
  the name says so, where the name was typed or in a message, and changes nothing.
  Renaming or moving a collection breaks a saved search that names it, which then
  says so itself ([search-and-viewing.md](search-and-viewing.md#values)).
- **Deleting asks first and has no undo.** The question says that the collections
  inside it go too, how many they are, and that their items stay in the library. The
  app then shows the parent of what was deleted, when it was showing something that
  is gone.
- **Collections can be selected**, among themselves, to be dragged, moved or deleted
  together. A selection holds items or collections, never both; a tag's folder tile
  is not selected.
- **It shows at once**, and a failure puts everything back where it was and says what
  could not be done, with a way to try again where that can help. Nothing is tried
  again by itself.
- **What another device does to collections** shows as [any change
  does](#a-library-that-changes): the list of places follows at once, and a grid it
  touches shows its pill.

### Tags

The rules every app shares for managing tags (owner, 2026-12-28, decisions
[0144](../decisions/0144-a-tags-actions-are-in-the-manager-and-on-its-tile.md) to
[0153](../decisions/0153-a-tag-is-not-merged-into-a-tag-beneath-it.md)). Designed by
`design-gnome-tags` and not built. GNOME's screens are in
[gnome-screens.md](gnome-screens.md#tags); Android's and Windows' are M4's design
slices, which start from these. What it asks of the library and of the core is in
[server.md](server.md#managing-tags) and [core.md](core.md#tags). Putting tags on
items is [the details'](#editing-in-the-details).

- **Who.** Someone who may create tags makes one, anywhere in the tree. Someone who
  may manage tags renames them, gives them other names, moves, merges and deletes
  them. Today the first is an editor's and an admin's and the second an admin's
  ([auth.md](auth.md#users-and-roles)); for anyone else none of it shows
  ([below](#what-a-role-cannot-do-is-not-shown)).
- **The tag manager** shows the whole tree and no items: each tag with its other
  names and how many items carry it or a tag beneath it. A tag nobody uses is found
  there. It can be searched by name and other name. It is a screen of its own, and
  leaves the Tags place what it was: the way to items by their tags.
- **A tag's own actions** are a new tag inside it, Rename, Other Names, Move To,
  Merge Into and Delete, wherever the tag shows: in the manager, on its folder tile,
  and for the one being shown, beside its name.
- **A name and the other names are edited together** and saved as one change. A name
  that another tag has, as its name or as another name, is refused, saying which tag
  has it, with an offer to merge the two where that is what was meant.
- **Moving** puts a tag, with everything beneath it, inside another tag or at the top
  level, by a drag on a platform with a pointer and by a chooser everywhere. A tag
  moved together with a tag above it stays inside that one. It has
  an Undo that puts it back. Tags are in name order: nothing reorders them. A tag
  implies the tags above it, so a move changes what a search for either parent finds.
- **Merging** puts one tag, or several, into another: every item that carried a
  merged tag carries the tag it went into, the merged tag's name and other names
  become other names of that tag, the tags inside it move inside that tag, and the
  merged tag is gone. A tag is not merged into a tag beneath it. It asks first,
  saying how many items, and has no undo.
- **Deleting** takes the tag off every item and moves the tags inside it up. It asks
  first, saying how many items carry it, and has no undo. A tag that no item carries
  and that holds no tags is deleted without the question.
- **Several at once.** In the manager several tags can be chosen and moved, merged
  or deleted together, each as one change. A tag's folder tile is never selected.
- **Items are not tagged by a drop** on a tag (issue #398).

### An item of several pages

The rules every app shares for an item whose content is more than one
[page](data-model.md#items-and-their-files) (owner, 2026-12-28, decisions
[0163](../decisions/0163-left-and-right-turn-pages-and-then-go-on-to-the-next-item.md) to
[0170](../decisions/0170-a-page-leaves-its-item-by-the-trash.md)). Designed by
`design-gnome-pages` and not built. GNOME's screens are in
[gnome-screens.md](gnome-screens.md#pages); Android's and Windows' are M4's design
slices, which start from these. What it asks of the library and of the core is in
[server.md](server.md#pages) and [core.md](core.md#an-items-pages).
[Attachments](#attachments) and [a page's versions](#a-pages-versions) follow.

- **Who.** Everyone who views an item sees all its pages. Putting pages in order,
  adding pages to an item, splitting pages out, moving a page to the Trash and
  combining items are **reshaping**, for someone whose role may reshape
  ([auth.md](auth.md)); for anyone else none of it shows
  ([below](#what-a-role-cannot-do-is-not-shown)). An item in the Trash is not
  reshaped: it is restored first.
- **In a grid** an item of several pages is one tile, which shows its first page and
  a badge with how many it has. A page is never a tile of a place or a search.
- **In the viewer** one page fills the window at a time, and the viewer says which
  page of how many it is. An item opened from a grid shows its first page.
- **Turning.** What steps through a run of single items (the keys for previous and
  next, the scroll wheel, the buttons at the sides) turns the pages of an item of
  several, and from its last page goes on to the next item; back from an item's first
  page it lands on the last page of the item before
  ([decision 0163](../decisions/0163-left-and-right-turn-pages-and-then-go-on-to-the-next-item.md)).
  So going forward through a run shows every page of everything in it. A second pair
  of keys goes from item to item at once, wherever in an item the viewer is, and
  arrives at an item's first page: it is how a long item is passed over, and what
  going through a run to tag it uses.
- **A page is shown as an item of its kind is**: a picture zooms and pans, a video or
  a sound plays with its controls, and starts when its page is shown and stops when
  the page is turned. Each page starts fitted to the window. The page's thumbnail
  shows at once, enlarged, until its file has loaded.
- **What is the page's and what is the item's.** Copying, handing the file to another
  app, the original where the library converted the file, and what the details say of
  the file are the shown page's. The title, the tags, the collections, the fields and
  the item's state are the item's, whichever page shows: a page carries none of its
  own.
- **The pages together** are a grid of their own, reached from the viewer's page
  count: a tile for each page, in order, with its number
  ([decision 0164](../decisions/0164-an-items-pages-are-a-grid-of-their-own.md)).
  Opening a tile shows that page in the viewer. It is where an item is reshaped, and
  it selects as any grid does ([A selection](#a-selection)): a mode, a plain click
  that toggles, a range, everything.
- **Order.** Someone who may reshape moves a page, or the pages selected, to another
  position, by dragging and without. The order is saved when the move is made and
  shows at once; a move that fails goes back and says so. It has no undo, like any
  edit of one item: the page is moved back. The item's kind and its tile follow its
  first page, so a move to the front can change both.
- **Adding pages to an item** that is in the library sends files as any add does,
  and each is in the upload list. A page joins the item, at its end and in the order
  the files were given, only once its file is read, converted if its format is
  outside the [set](server.md#formats) and its thumbnail made; until then the item is
  as it was and only the upload list shows the file
  ([decision 0168](../decisions/0168-a-page-joins-its-item-once-it-is-ready.md)).
  A file the library does not take never joins: its row says why, and the files added
  with it that are fine still join. No match is looked for: a file the library
  already holds becomes a page all the same.
- **Splitting.** Selected pages leave the item in one of two ways
  ([decision 0166](../decisions/0166-pages-are-split-out-as-separate-items-or-as-one.md)):
  each as an item of its own, or all of them together as one new item, in their
  order. An item keeps at least one page: with every page selected, splitting into
  separate items leaves the first where it is, and moving them to one new item is not
  offered.
- **A new item made by a split** takes from the item it left its tags, its
  collections (it is filed straight after that item in each), the values of its
  fields, whether it is sensitive and whether it is in the Inbox, and when and by
  whom it was added. It takes neither the title nor the description. It is ready at
  once: its files were read when they were added.
- **A page is taken out for good by moving it to the Trash**
  ([decision 0170](../decisions/0170-a-page-leaves-its-item-by-the-trash.md)): it
  becomes an item of its own, as a split makes one, in the Trash, and from there it
  is restored as an item or deleted for good as any item is. Nothing deletes a page
  directly, so nothing here asks first.
- **A split and a move to the Trash have an Undo**, by the rules of
  [Undo](#a-selection): the message says what was done to how many pages and stays
  until it is dismissed or replaced. Undo puts the pages back and
  removes the items the action made, with whatever was done to them since. The pages
  return to the places they had; when the item's pages have been put in another
  order since, that order is kept and they return to its end. It
  returns only an item that still holds exactly the pages it was made with; one that
  was reshaped or deleted for good since is left, and the message says how many
  pages came back.
- **The item shown changes in place.** A page that joins, leaves or moves, by this
  device or another, shows where the item is shown: the count on its tile, the page
  count in the viewer, the tiles of its pages. The viewer stays on the page it shows;
  when that page has left the item, it shows the page now at that position, or the
  last.
- **How many pages an item holds** has a limit the library sets, not under 1,000.
  Adding pages, combining, and putting pages back by an Undo are refused beyond it,
  with nothing changed, and the app says how many an item holds.

#### Adding files as one item

- Adding with options can make **one item of everything gathered**: every file, and
  every file inside every folder, is a page of it
  ([decision 0167](../decisions/0167-add-as-one-item-makes-one-item-of-everything-gathered.md)).
  Tags and collections chosen there are the one item's.
- **The pages are in the order of the files' names**, with numbers read as numbers
  ("page 2" before "page 10") and without regard to case, a folder's files staying
  together where the folder's own name falls. The list of what was gathered shows
  that order and can change it before anything is sent.
- **The item is made of the files that are fine**
  ([decision 0169](../decisions/0169-a-new-item-is-made-of-the-files-that-are-fine.md)).
  A file the library does not take is left out, its row in the upload list says why,
  and the rest are the item's pages in their order. When no file is fine there is no
  item. Until the library has judged every file the item is
  [processing](data-model.md#state), as any new item is.
- No match is looked for among several files
  ([data-model.md](data-model.md#duplicates)): they always make a new item.

#### Combining

- **A selection of two items or more becomes one item**
  ([decision 0165](../decisions/0165-combining-keeps-the-first-item-and-moves-the-others-to-the-trash.md)).
  The first selected item, in the grid's order, is the one that stays. It gains the
  pages of the others after its own, item after item in the grid's order, each
  item's pages in their own; the tags the others carry; and a place at the end of
  every regular collection the others are in.
- **It keeps what is its own**: its title, its description, the values of its
  fields, when it was added, whether it is in the Inbox. It becomes sensitive if any
  of the others is, so that nothing hidden comes into view.
- **The others move to the Trash as they were**, with their titles, fields, tags,
  collections, attachments and pages. A file is held once however many items show
  it, so this costs no room. Restoring one brings it back as the item it was, beside
  the combined one.
- **Nothing is destroyed, so nothing asks first.** Combining acts at once, as a
  selection's other actions do: the mode ends, a message says how many items were
  combined, and it offers Undo, which restores the others, takes the pages gained from each out of
  the item that stayed, with the gained tags and places, and makes it not sensitive
  again if combining made it so. The pages of an item that is no longer in the Trash
  stay, and so does enough for the item to keep a page: an Undo deletes no file's
  last holder.
- **More pages than one item holds** cannot be combined: nothing is changed and the
  app says so, without asking the library where it already knows.
- Everything [a selection's action](#a-selection) says of one change, of what is
  passed over, of a smart collection whose query changed and of a failure holds. An
  item of the selection that is gone or no longer seen is passed over; when fewer
  than two are left, nothing is changed and the message says that.

### Attachments

The rules every app shares for the files attached to an item (owner, 2026-12-28,
decisions [0171](../decisions/0171-attachments-are-managed-in-the-details.md) to
[0174](../decisions/0174-subtitles-and-a-cover-belong-to-a-page.md)). Designed by
`design-gnome-files` and not built. GNOME's screens are in
[gnome-screens.md](gnome-screens.md#attachments); what it asks of the library and
the core is in [server.md](server.md#attachments-and-versions) and
[core.md](core.md#attachments-and-versions).

- **What one is.** Any file kept with an item: subtitles, a cover, lyrics, notes, or
  anything else. Hoard keeps it as it is and never shows it as media; it is listed,
  handed to another app and saved as a copy. Two kinds do more: subtitles play, and
  a sound's cover is drawn.
- **Who.** Everyone who views an item sees its attachments, opens them in another
  app and saves copies. Attaching, renaming, changing the kind and removing are for
  someone who may edit items.
- **Where.** In the details, a section that lists them
  ([decision 0171](../decisions/0171-attachments-are-managed-in-the-details.md)):
  each with its kind, its name and its size.
- **Attaching** is choosing files, or dropping them on that section. They are files
  being added and show in the upload list; they are the item's once the files given
  together are sent and the library has taken them, with no waiting to be read.
  Nothing is refused for what it is, and no match with a file the library holds is
  looked for.
- **The kind is guessed** from the file and can be changed afterwards: a SubRip,
  WebVTT or ASS file attached while a video or a sound is shown is that page's
  subtitles; a picture attached while a sound is shown is that sound's cover; an LRC file is lyrics; plain text and Markdown are notes; the rest is
  other.
- **Whose.** In an item of several pages, subtitles and a cover are for the page
  shown when they are attached, and the list shows that page's with the item's
  ([decision 0174](../decisions/0174-subtitles-and-a-cover-belong-to-a-page.md)).
  They go with the page when it is split out, moved to the Trash or copied by a
  combine. Every other kind is the item's, whichever page shows.
- **Subtitles play**
  ([decision 0172](../decisions/0172-attached-subtitles-play.md)): the player's
  subtitles list offers each of the page's attached subtitles the library can read,
  SubRip, WebVTT and ASS, after the tracks the file carries, named by its language
  when its name says one ("film.en.srt" is English) and by its name otherwise. One
  the library cannot read is kept, and its row says that it cannot be played.
- **A cover** is drawn for its sound wherever the sound's picture is: in the
  viewer, on its tile, in the grid of pages. A sound has one: attaching another
  makes the earlier one an other file of the item, and removing it brings back the
  one the file carried, when the item still has it.
- **Removing acts at once and can be undone**
  ([decision 0173](../decisions/0173-a-removed-attachment-is-kept-thirty-days.md)):
  the row goes, a message names the file and offers Undo, by the rules of
  [Undo](#a-selection). The library keeps a removed attachment for 30 days, in which
  only that Undo reaches it, and then deletes it. An attachment whose page has left
  the item meanwhile comes back as the item's.
- **Changes elsewhere** show in place, as any change to an item does.

### A page's versions

The rules every app shares for a page that has more than one
[version](data-model.md#items-and-their-files) (owner, 2026-12-28, decisions
[0175](../decisions/0175-a-pages-versions-are-switched-over-the-media-and-managed-in-the-details.md) to
[0178](../decisions/0178-a-version-leaves-its-page-by-the-trash.md)). Designed by
`design-gnome-files` and not built; GNOME's screens are in
[gnome-screens.md](gnome-screens.md#versions).

- **What they are.** Other renditions of the same page: another resolution, an edit,
  another format. One is the default, which is what a grid, a search and the viewer
  show. A page's original, the file as it was added before the library converted
  it, is not among them: it is never shown and never switched to.
- **Who.** Everyone who views an item can look at any version of the page shown.
  Adding a version, changing the default and moving a version to the Trash are
  reshaping, for someone whose role may reshape; adding one also needs the right to
  edit items, as adding any file does.
- **Switching** is offered only for a page with more than one version, in two
  places
  ([decision 0175](../decisions/0175-a-pages-versions-are-switched-over-the-media-and-managed-in-the-details.md)):
  a control over the media that says which version of how many is shown and lists
  them, and a list in the details where they are also managed. A version is named by
  what tells it from the others: its size in pixels or its length, its format and
  its size on disk; the default is marked.
- **Looking is only looking**
  ([decision 0176](../decisions/0176-looking-at-a-version-does-not-change-the-default.md)).
  The version chosen shows in place of the default while the viewer stays on that
  page; turning the page, stepping to another item or closing the viewer ends it, and
  nothing is changed for anyone. What the app says of the file, and what it copies
  or hands to another app, is the version shown.
- **Making a version the default** is its own action. It acts at once, a message
  says so and offers Undo, and the page then shows it everywhere, as the item's
  thumbnail and kind do when the page is the first.
- **Adding a version** is choosing one file for the page shown and saying whether it
  becomes the default, which it does not unless asked
  ([decision 0177](../decisions/0177-adding-a-version-asks-whether-it-becomes-the-default.md)).
  It is a file being added, in the upload list. Nothing of it shows on the page
  until the library has read it, converted it if need be and made its thumbnail;
  then it joins. A file the library refuses, or one of another kind than the page (a
  video for a picture), never joins, and its row says why.
- **A version leaves by the Trash**
  ([decision 0178](../decisions/0178-a-version-leaves-its-page-by-the-trash.md)): it
  becomes an item of its own in the Trash, as [a page does](#an-item-of-several-pages),
  with Undo. The default is never moved there: another version is made the default
  first, and a page's only version leaves as the page. The original goes only with
  its page.
- **An edit** makes a version and makes it the default
  ([Editing a picture](#editing-a-picture)).

### Editing a picture

The rules every app shares for turning and cropping a picture (owner, 2026-12-28,
decisions [0179](../decisions/0179-a-picture-is-edited-in-a-mode-of-the-viewer.md) to [0185](../decisions/0185-a-saved-edit-is-made-as-a-pending-version.md)). Designed by `design-gnome-image-edits` and not built. GNOME's
screens are in [gnome-screens.md](gnome-screens.md#editing-a-picture); what it asks
of the library and the core is in [server.md](server.md#editing-a-picture) and
[core.md](core.md#editing-a-picture).

- **Which pages.** A page whose version shown is a still picture ([0182](../decisions/0182-only-still-pictures-are-edited.md)). An
  animation, a video and a sound are not edited, and neither is a page's original.
  A picture of more pixels than the library edits has no editor, and the app says
  so.
- **Who.** Someone whose role may reshape, outside the Trash.
- **It is a mode** of the viewer ([0179](../decisions/0179-a-picture-is-edited-in-a-mode-of-the-viewer.md)): entered from the item's menu, left by saving
  or by cancelling. While it lasts the viewer shows only the picture and the
  editor's tools: no turning of pages, no step to another item, no details.
- **It starts from the version shown**, the default or one being looked at, as it
  is.
- **The tools** ([0181](../decisions/0181-the-editor-turns-flips-straightens-and-crops.md)): a quarter turn to the left or the right; a flip, side to side
  or top to bottom; straightening, a turn of up to 45 degrees either way in tenths
  of a degree; and a crop, a frame drawn over the picture that is free or held to a
  ratio: the picture's own, square, 5:4, 4:3, 3:2 or 16:9, either way up.
- **The frame stays inside the picture.** However the picture is straightened, the
  frame never takes in a corner that the picture does not cover: it shrinks to fit
  as the angle grows. Straightening without cropping is therefore a crop too.
- **Nothing changes before Save.** Every tool shows its result at once, in the
  editor alone; Reset puts the picture back as it was when the editor opened.
- **Save** makes one version from everything done, however many steps it took,
  written as the library writes a picture it converts
  ([0183](../decisions/0183-an-edited-picture-is-written-as-a-conversion-writes.md)), and
  makes it the default ([0180](../decisions/0180-a-saved-edit-is-a-new-default-version.md)). The version it started from stays among the page's
  versions.
- **The library makes it as it makes a version that was added**
  ([0185](../decisions/0185-a-saved-edit-is-made-as-a-pending-version.md)): Save is
  answered at once and the editor closes on the picture as it was, which says that
  the edit is being saved. A large photograph takes a minute. When the edit is
  ready it becomes the default wherever the page is shown, and a message says the
  edit was saved and offers Undo, by the rules of [Undo](#a-selection). Until then
  the page takes no other edit. Closing the app does not stop it.
- **Undo** makes the earlier default the default again and deletes the version the
  edit made
  ([0184](../decisions/0184-undoing-an-edit-deletes-the-version-it-made.md)). The
  library takes it only from the person who saved the edit, for a day, while the
  edit is still the default and nothing has been made from it. Otherwise, and once
  the message is gone, the edit is a version like any other:
  [Use as Default](#a-pages-versions) on the earlier one brings that back, and the
  edit leaves by the Trash.
- **Leaving with changes** asks first; leaving with none does not.
- **A picture already edited** is edited again from the edit, and that makes another
  version. A page that holds as many versions as it can has no editor until one has
  left.
- **Changes elsewhere** do not disturb the editor while it is open. A Save the
  library refuses, because the version, the page or the item has left or the role
  has changed, says so, and the viewer it returns to shows what
  [a library that changes](#a-library-that-changes) left.

### A slideshow

The rules every app shares for playing items one after another by themselves (owner,
2026-12-29, decisions
[0186](../decisions/0186-a-slideshow-is-a-thing-of-its-own.md) and
[0190](../decisions/0190-a-slideshow-plays-on-a-page-of-its-own.md) to
[0195](../decisions/0195-a-smart-collection-can-be-a-soundtrack.md)). Designed
by `design-gnome-slideshow-playing` and not built. This is an **unsaved slideshow** of
one view; [a saved one](#a-saved-slideshow) and [a layout](#a-layout) of several
views follow. GNOME's screens are in
[gnome-screens.md](gnome-screens.md#a-slideshow); what it asks of the core is in
[core.md](core.md#a-slideshow), and of the library nothing new
([server.md](server.md#grids)).

- **What can be played**, each at once and with nothing asked first:
  - the place or the search a grid shows, from its first item;
  - a selection, while items are being selected;
  - a collection, from its menu, without going to it;
  - from the viewer, the grid the viewer steps through, beginning at the item shown.

  The Trash is not played, nor a search of it, nor an item opened by itself.
- **What it plays** is the source's items as its grid has them for this person:
  ready items, through the sensitive filter, a place's own items and not those of
  the folders in it. A collection played from its menu is its grid in the order kept
  for it. A selection is its items in the order the grid had them when they were
  picked.
- **A slide is a page.** An item of several pages plays every page in order, then
  the next item
  ([0192](../decisions/0192-a-slideshow-plays-every-page-of-an-item.md)). Each page
  shows its default version.
- **Who.** Anyone who may view. Playing changes nothing in the library. A selection
  is played by whoever can make one; a selection of any size can be played, since
  nothing of it is sent to the library.
- **It is a page of its own**
  ([0190](../decisions/0190-a-slideshow-plays-on-a-page-of-its-own.md)), over what it
  was started from, and leaving it returns there. A viewer it was started from
  stops playing, as when its item is left. It shows the slide and a few
  controls that hide; it has no details, no zoom, no item menu and nothing that
  edits. It starts fullscreen on a desktop.
- **The settings** are the show's, changed while it plays, each change applying at
  once. An unsaved slideshow starts with the settings last used on the device, and in
  a new install with these:

  | Setting | Starts as | Is |
  |---|---|---|
  | Interval | 5 seconds | How long a still slide shows: 1 second to 10 minutes |
  | Shuffle | Off | Off, the source's order; on, a new random order each time through |
  | Repeat | On | On, the show starts again after its last slide; off, it ends there and the app leaves the page |
  | Transition | Crossfade | None, Crossfade or Slide ([0193](../decisions/0193-a-slideshows-transitions-are-none-crossfade-and-slide.md)) |
  | Item sound | On | Whether a video's and a sound's own sound is heard |
  | Longest video or sound | No limit | No limit, or 30 seconds, 1 minute or 5 minutes, after which the show moves on |
  | Soundtrack | None | A collection of the library, regular or smart, whose sounds play behind the show |

  All but the soundtrack are the device's, whatever library is open; the soundtrack is
  kept for each library, since it names a collection.
- **Timing.**
  - A still picture shows for the interval, counted from when it is shown whole:
    when its transition has ended and its file shows.
  - An animation plays whole loops until the interval has passed, and ends at the
    end of the loop it is in, whatever its own count of loops says.
  - A video plays from its start to its end, or to the limit when one is set and it
    is longer. With item sound off it is silent.
  - A sound plays to its end or the limit, showing its cover or its kind's picture
    with its title. With item sound off it is passed over.
  - A slide that cannot be shown (its file will not load or decode, its item has
    left) is passed over. After three in a row, or when the source cannot be read,
    the show pauses and says why.
  - A source that has been gone through with no slide shown, because it is empty
    or everything in it was passed over, has nothing to play, and the show says so
    and does not go round again.
  - The picture that follows is fetched while a slide shows, so the interval is
    kept.
- **Pausing** stops the count, a video or sound where it is, and the soundtrack.
  Resuming goes on from there; a still slide's interval begins again.
- **Stepping** to the next or the previous slide works playing or paused, and the
  count begins again on the slide arrived at. Without Repeat there is no step past
  the source's last slide or before its first. A video or a sound is
  not sought within: the viewer is for that.
- **Shuffle** orders the items, not the pages: an item's pages stay together and in
  order. Turning it on keeps the slide shown and shuffles what follows; turning it
  off keeps the slide shown and goes on from the first item of the source's order.
  Either way the show counts anew from the slide shown, and items shown before may
  come again.
- **A show started from the viewer** begins at the item shown and goes on to the
  source's end; stepping back from it reaches the items before, and the count says
  where in the source it is. Shuffled, the item shown is first.
- **The end.** With Repeat on, the source is read afresh and played again, shuffled
  anew when Shuffle is on, so items that arrived meanwhile join then. With Repeat off
  the show ends after its last slide and the app returns to where it was started.
- **The soundtrack** is the sounds in one collection, regular or smart
  ([0195](../decisions/0195-a-smart-collection-can-be-a-soundtrack.md)), in the
  collection's default order (a regular one's own order, a smart one's saved sort,
  whatever order its grid was last given), one after another and round again; what else the collection holds is
  passed over, as is a sound that will not play. It fades in as the show starts,
  goes on from slide to slide, and fades out as the show is left.
  - While a slide's own sound is heard (a video that has sound, or a sound, with
    item sound on) the soundtrack **ducks**: it plays on at a fifth of its volume,
    and comes back up when that slide ends
    ([0194](../decisions/0194-the-soundtrack-ducks-under-an-items-own-sound.md)).
  - There is one volume, with a mute, for everything the show plays.
  - A collection that has no sounds, or has been deleted, is no
    soundtrack: the show plays without one and the setting says None.
- **A library that changes** does not disturb a show. A show of a grid, or from a
  viewer, plays that grid as it was read, and reads the source anew at each repeat; an item that has left by the time
  its turn comes is passed over. A person who loses the right to view is taken out
  of the show as out of everything.
- **Leaving** returns to where the show was started. While it played the grid's
  own order and has not yet gone round, the grid is scrolled to the item last shown,
  and a viewer it was started from shows that item; shuffled, or after a repeat,
  both are as they were. A selection is still
  selected.
- **The screen stays awake** while a show plays, and not while it is paused.

#### A saved slideshow

The rules every app shares for a slideshow kept on purpose (owner, 2026-12-29,
decisions [0186](../decisions/0186-a-slideshow-is-a-thing-of-its-own.md) and
[0196](../decisions/0196-a-saved-slideshow-is-the-librarys.md) to
[0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)).
Designed by `design-gnome-saved-slideshows` and not built. What one is and holds is in
[data-model.md](data-model.md#slideshows); GNOME's screens are in
[gnome-screens.md](gnome-screens.md#saved-slideshows); what it asks of the library
and the core is in [server.md](server.md#slideshows) and
[core.md](core.md#saved-slideshows).

- **Whose.** The library's: everyone who may view sees the same slideshows and may
  play any. Someone who may manage slideshows saves, changes, renames and deletes
  them; for anyone else nothing that does so is shown.
- **Saving is a deliberate step, taken from a show that plays.** The show's settings
  hold a way to save it, which asks for a name and nothing else. What is saved is
  what plays: the source, the order and the settings as they stand.
  - A place, a tag, a collection and a search are saved as references. A show
    started from the viewer saves the grid it plays, not where it began.
  - The order saved is shuffled when the show is; the grid's sort when the person
    had given the grid one; otherwise the source's own.
  - **A selection** is not a reference, so it is saved through a collection: saving
    files the selected items into a new collection of the slideshow's name, at the
    top level, and the slideshow plays that collection. The app says so before it
    saves. It needs the rights to make a collection and to file into it as well.
  - A name that a slideshow already has is refused: saving never replaces a
    slideshow.
- **The list** is flat and in order of name, with the other places of the app. It
  shows while the library has a slideshow.
- **Opening one shows its page**: what it plays, with the first items of it as it
  stands, how it plays, and a way to play it. Playing needs no visit to the page:
  the list plays one directly too
  ([0198](../decisions/0198-a-saved-slideshow-has-a-page-and-a-double-click-plays-it.md)).
- **Playing one** is [a slideshow](#a-slideshow) like any other, begun with the
  saved order and settings in place of the device's last. Its source is read as it
  stands, for the person playing.
- **A change while it plays is that playing's alone**
  ([0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)):
  the settings changed in a show do not alter the saved slideshow, for anyone, and
  are not kept as the device's last either. Such a change is kept by making it on
  the slideshow's page; saving from that show makes another slideshow.
- **Changing one** is done on its page, by someone who may manage slideshows: the
  source, the order and each setting, every change saving itself as edits do
  everywhere. A slideshow of several views has its views changed in
  [Edit Layout](#a-layout) and the rest on its page. The source is chosen from the places, the tags, the collections and a
  search that is typed.
- **Renaming and deleting** are in its menu. Deleting asks first, has no undo, and
  deletes the slideshow alone: what it played stays.
- **A source that is gone** (its tag or collection was deleted), or a search whose
  query no longer holds, leaves a slideshow that plays nothing. Its page says why.
  A soundtrack that is gone is no soundtrack.
- **A library that changes:** the list and an open page follow slideshows saved,
  changed, renamed and deleted on any device, at once. A slideshow deleted while its
  page is open leaves for All; one changed while it plays does not disturb the
  playing.

#### A layout

Designed by `design-gnome-slideshow-layouts` on 2026-12-29 and not built; built
after slideshows of one view
([data-model.md](data-model.md#slideshows), decisions
[0200](../decisions/0200-a-layout-is-views-split-in-two-with-overlays.md) to
[0203](../decisions/0203-an-overlays-opacity-is-its-own.md)). GNOME's screens are in
[gnome-screens.md](gnome-screens.md#layouts).

- **Every show has a layout**, which is one view until it is changed. Any show can
  be given more, saved or not.
- **It is changed while it plays**, in a mode of the show's page, Edit Layout
  ([0202](../decisions/0202-a-layout-is-changed-while-it-plays.md)). The views go on
  playing under it. In the mode one view is picked, and the picked view is: split in
  two, side by side or one above the other; removed, its neighbour taking its room;
  given an overlay, over itself or over the whole; given another source, order,
  time, fit and sound; and, an overlay, another opacity. The line between two halves
  is dragged.
- **Views are numbered** through the layout: a split's first half, and all within
  it, before its second; then the overlays as added. The first half is at the start
  or on top.
- **A new view** starts as a copy of the picked one, source and settings, from that
  source's start. An overlay starts at 50 percent.
- **Leaving the mode** is Done or Cancel. Cancel puts the layout back as it was when
  the mode was entered. Done keeps it: for a saved slideshow played by someone who
  may manage slideshows it is written to that slideshow, layout and views as they stand in the show; for any
  other show it lasts for that playing, and Save Slideshow… keeps it.
- **Each view plays on its own**: its own source read as a show of one view reads
  it, its own order, its own time. A video in one view holds no other view. With
  Repeat off a view that reaches its end stays on its last slide, and the show ends
  when every view has; a view with nothing to play counts as ended. A show does not
  end while its layout is being edited.
- **Pause, next, previous and first act on every view at once.** The transition is
  the slideshow's, used in each view.
- **Every view may be heard**
  ([0201](../decisions/0201-every-view-of-a-layout-may-be-heard.md)): each has its
  own Play Item Sound, and all that are on are mixed at the show's one volume. The
  soundtrack ducks while any view's own sound is heard.
- **A view with nothing to play** (its source gone, empty, or all passed over) says
  so in its own room, and the others go on. A show whose every view has nothing is
  a show with nothing to play.
- **Saving** a show with a layout saves every view as a reference. Views that play
  a selection share the one collection the saving makes.
- **Where it started.** A show whose layout has more than one view when it is left
  returns to the grid or the viewer as it was when the show began.
- **The limits:** eight views; a view is not split when a half would be too small to
  pick.

### Library settings

The rules every app shares for what belongs to a library as a whole (owner,
2026-12-30, decisions
[0206](../decisions/0206-an-admin-sees-a-sign-of-failed-jobs-outside-library-settings.md) to
[0208](../decisions/0208-every-admin-sees-the-invites-that-are-waiting.md)). Designed by
`design-gnome-library-settings` and not built, but for sharing and adding a device,
which M2 built in a dialog of their own. GNOME's screens are in
[gnome-screens.md](gnome-screens.md#library-settings); Android's and Windows' are M4's
design slices, which start from these. What it asks of the library and of the core is
in [auth.md](auth.md), [server.md](server.md#library-settings) and
[core.md](core.md#library-settings). Defining fields is there too, by rules of
[its own](#fields). The libraries a device is paired with, and
leaving one, are [Libraries](#every-area-of-v1)' (`design-gnome-libraries`).

- **One screen for everyone, cut to the role.** Library settings are of the library
  being shown. Everyone sees the library's name, who they are there (their name and
  role), and their own devices. Someone who may administer sees the rest: the name's
  editing, sharing, people, invites and problems. What a role does not allow is absent
  ([below](#what-a-role-cannot-do-is-not-shown)), and comes and goes at once when the
  role changes.
- **The library's name** is what a person recognises the library by, on every device
  and in a pairing code. An admin changes it; every device shows the new name when it
  next hears from the library.
- **Your devices.** A person sees each device paired as them: its name, when the
  library last heard from it, and which one is this. They name this device, remove
  any other, and add one. The computer that holds the library is never removed.
  Leaving a library from the device in hand is [Libraries](#every-area-of-v1)'.
- **Adding a device** shows a code as a picture to scan and as a link. It pairs one
  new device to the same person, works once and for a short time, and is replaced
  when used or run out; the screen stays and names the device that used it. A code
  can be made only while the library is shared.
- **Sharing** is whether the library can be reached from the network, and at which
  addresses. An admin turns it on and off on the computer that holds the library, and
  nowhere else: from any other device, turning it off would cut that device off with
  no way back (owner, 2026-12-30). Other devices of an admin see the addresses. Off, paired devices stay
  paired and work again when it is back on.
- **People.** An admin sees everyone in the library, the owner first: name and role.
  For each they change the name, change the role, say whether the
  person may see sensitive items, see and remove the person's devices, and remove the
  person. Each change applies at once, from the person's next request, and is changed
  back the same way; none has an Undo.
- **The owner** of the library is always an admin and is never removed
  ([auth.md](auth.md#the-owner)). Their role is shown, not offered.
- **An admin who gives up their own admin role is asked first**: the settings they
  are looking at go with it, and only another admin can give it back.
- **Removing a person asks first**, saying how many devices stop working, and has no
  undo. What they added and changed stays in the library. Removing a device asks
  first too: it must be added again to come back.
- **Inviting** makes a person: an admin gives a name and a role and gets a code, as a
  picture and a link, that works once, for a day. Whoever opens it joins under that
  name with the device in their hand. The screen stays, and says who joined. An invite
  needs the library shared, as any code does.
- **Invites that are waiting** are listed with the people, to every admin: the name,
  the role and when it runs out. Any admin withdraws one. Its link is not shown
  again, since the library does not keep it: withdraw it and invite again
  ([decision 0208](../decisions/0208-every-admin-sees-the-invites-that-are-waiting.md)).
- **Sensitive items** are seen by a person an admin has allowed, on the devices where
  that person turned them on ([auth.md](auth.md#sensitive-items)). The first is here,
  with the person; the second is in each app's own settings.
- **Problems** are the library's jobs that failed for good: a thumbnail that could not
  be made, a file that could not be converted or read, an emptying of the Trash that
  stopped. An admin sees each with what it was doing, the item it was for where that
  is still there and they may see it, when, and the error in the library's words.
  **Try Again** runs the job again, where that can still help: mostly a thumbnail,
  a reading of an item that is there, or a deletion that stopped. A file the library
  refused is gone with its item, and its problem is only dismissed. **Dismiss**
  forgets it; all can be dismissed at once. The library forgets a problem by itself
  30 days after it failed. Nothing here shows work that is waiting or running.
- **A sign outside.** While any problem is not dismissed, an admin sees a small sign
  on the way to library settings, in the main window, so a failure is noticed without
  being looked for
  ([decision 0206](../decisions/0206-an-admin-sees-a-sign-of-failed-jobs-outside-library-settings.md)).
  It says nothing of which, and goes when the last problem is dismissed, tried again
  or forgotten. Nobody else sees it.
- **Changes from elsewhere** show at once: another admin's change to people, invites
  and problems, a device added or removed, the library renamed. Someone who stops
  being an admin while they look loses the admin's parts at once and is told; someone
  whose device is removed, or who is removed, has the screen closed.

### Fields

The rules every app shares for defining fields (owner, 2026-12-30,
[decision 0209](../decisions/0209-a-hidden-built-in-field-keeps-its-values.md)).
Designed by `design-gnome-fields` and not built, but for the library's side of
defining a custom field, which is. GNOME's screens are in
[gnome-screens.md](gnome-screens.md#fields); what it asks of the library and the core
is in [server.md](server.md#managing-fields) and [core.md](core.md#fields). Giving an
item its values is [the details'](#editing-in-the-details).

- **Who.** Someone who may define fields, today an admin
  ([auth.md](auth.md#users-and-roles)), in [library settings](#library-settings). For
  anyone else none of it shows.
- **Five built-in fields can be hidden**: rating, artist, album, source and the
  content date. A library that never rates hides Rating. The title, the description
  and what the library or the file says of an item (added, changed, kind, size and the
  rest) are always there.
- **A hidden field is out of sight on every device**: it has no row in the details of
  an item or of a selection, is not offered as an order, and is not suggested in
  search. Nothing is lost by hiding: the values stay, a file that carries one still
  fills it, and a search or a saved search that names the field by hand still finds
  by it. A place or a slideshow that is in a hidden field's order stays so, on this
  visit and the next, and shows that order until another is chosen. Shown again, it is as it was.
- **A custom field** has a name, a type and, for a single choice, its choices. The
  types are text, number, date, web address, single choice and yes or no
  ([data-model.md](data-model.md#fields)).
- **Its name in searches**, the key, is made from the name as it is typed (lowercase,
  with `_` for what a query cannot write) and can be set by hand. Renaming the field
  later leaves it alone, so searches keep working; changing it rewrites the saved
  searches and orders that name it.
- **The type is chosen when the field is made** and changes only while no item has a
  value for it. Where items have, the type is shown, not offered, with how many. A
  field that becomes a single choice is given its first choice in the same change,
  and one that stops being one loses its choices.
- **How many** items have a value, or a choice, counts every item of the library,
  those in the Trash and those the admin does not see included, and says so: it is
  what stands in the way, and whoever may define fields may know it.
- **Choices** are added, renamed, put in order and removed. A rename shows on every
  item that has the choice. One that items have cannot be removed until they have
  another or none; the refusal says how many. A choice field keeps at least one.
- **The order of custom fields is the admin's**: a new field goes last, and any is
  moved. The details, a selection's details, the orders a place offers and the
  suggestions all list custom fields in it, after the built-in ones. So do the
  fields a slideshow can be sorted by.
- **Deleting a field** takes its value off every item. It asks first, saying how many
  items have one, and has no undo. A field no item has a value for is deleted without
  the question. A saved search that names it says so where it is shown, as one that
  names a deleted tag does.
- **Changes show at once** on every device: a form that is open gains, loses or
  reorders its rows in place.

### Adding from an address

Designed by `design-gnome-moving-in` on 2026-12-30
([gnome-screens.md](gnome-screens.md#add-from-an-address),
[server.md](server.md#fetching-from-an-address)), not built.

- **One file, by its address.** The person gives the web address of one picture,
  video or sound, and the library fetches it. A page that shows the file is not the
  file, and is refused as that.
- **The library fetches, not the device**: from where the library is, with no sign-in
  and no cookie. An address only the device can reach is downloaded there and added
  as a file.
- **It is added as a file is**: to the place being shown as [adding files](#adding-files)
  goes there, with the same tags and collections on offer, the same progress in the
  list of files being added, the same end. It can be stopped while it is fetched.
- **The item's source is the address without what follows a "?"**, since everyone
  who sees the item reads it and a link's key is there.
- **Addresses at home** (the home network, a tailnet) are fetched only for an admin,
  and the library's own computer for nobody; a public address that redirects to one
  at home is not followed
  ([decision 0211](../decisions/0211-the-library-fetches-private-addresses-only-for-an-admin.md)).
- **No limit of size**, as for a file. A fetch ends when the address stops sending or
  the library's disk is nearly full.

### Export and import

Designed by `design-gnome-moving-in` on 2026-12-30
([gnome-screens.md](gnome-screens.md#export-and-import),
[server.md](server.md#export-and-import-from-the-app)), not built.

- **Where:** in Library settings, for an admin, in the app on the computer that holds
  the library, and nowhere else.
- **An export is a folder** at a place the admin chooses, holding the whole library:
  every item, sensitive ones and the Trash included, unencrypted. The app says so,
  and how large it will be, before it starts. The library stays in use meanwhile.
- **People and devices are a choice**, off to start: with them a library that moves
  keeps its people and its paired devices; whoever holds such an export can act as
  them, and the app says that too.
- **An import is taken only by an empty library**: a new one, with no item, nobody
  but its owner and no device paired. The app shows what an export holds (the
  library's name, when it was made, how many items, how large, whether it has people
  and devices) before anything is taken.
- **While an import runs the library is not used**: the app shows the import alone.
  Stopping it empties the library again.
- **Neither is resumed.** One that was cut short is said to have been, and is done
  again.
- **The wtag import has no screen**: it is a command
  ([server.md](server.md#wtag-import)).

### Several libraries

A device can be paired with more than one library, and a desktop app may have its
own beside them (GNOME's always has; a Windows app may only connect). Android's is [the account list](#browsing) and Windows'
[its list](#getting-in-and-libraries). GNOME's was designed by `design-gnome-libraries` on 2026-12-30
([gnome-screens.md](gnome-screens.md#libraries)) and is not built.

- **One window shows one library.** The places, a search, the viewer, a slideshow,
  Library settings and the sign of problems are all of the library the window names,
  and its name is on screen wherever the places are listed. Nothing spans libraries:
  no search, collection or slideshow reaches into another.
- **Switching** starts from that name. It lists the libraries, the one on this device
  first where there is one, then the paired ones in the order they were paired, each
  with who this device is there, and marks the one shown; GNOME and Android also
  mark one that needs pairing again. Choosing
  one shows it at the place it was left. What a device keeps per place, it keeps per
  library.
- **A switch leaves nothing open** on the library left: a selection, a search being
  typed and Back's history end with it, without a question.
- **Adding goes on.** Files being added to one library go on being added while
  another is shown, and when the window is closed as before. Each library's files
  are counted by themselves: their progress, their summary and their cancelling. Where the app shows that
  files are being added, it names the library when that is not the one shown, and
  leads to it.
- **The app opens on the library last shown.** One that cannot be reached says so,
  with the list of libraries still in reach.
- **Pairing on a desktop is by link**, pasted or opened from another app, never
  scanned or typed. The app asks the library what the code carries without using it
  up, shows the library, the address and who this device will be, takes the device's
  name, and Pair uses the code. The new library is then the one shown, at All.
  Pairing with a library already paired replaces that pairing.
- **Managing** a paired library shows who this device is there and at which address,
  changes the name the library has for this device, and forgets it.
- **Forgetting** asks first. It tells the library to stop accepting this device when
  the library can be reached, and says so afterwards when it could not. Nothing in the
  library is deleted, and files still being added to it are given up. Forgetting the
  library being shown shows the one on this device, or where there is none the first
  paired, or with none left the app's first screen. A desktop's own library cannot
  be forgotten.
- **A library that no longer accepts this device**, or whose token this device no
  longer holds, offers forgetting and, on GNOME and Android, pairing again. A store
  of tokens that cannot be read is said as that, and is not a pairing lost.

### A library that changes

A grid can be open while another device adds files or an upload finishes.

- Changes to what is already on screen (a title, a badge) appear in place. A tile's
  thumbnail never arrives later: an item enters a grid with its thumbnail made, or with
  none to make, when the tile shows its kind's icon. The one exception is a thumbnail
  that failed and that an admin had [made again](#library-settings): it appears in
  place.
- When the grid's contents or order may have changed and the grid is scrolled to its
  top, it reloads quietly.
- Scrolled down, or with the viewer open, nothing moves. A "New Items" pill appears
  over the grid; using it reloads the place and goes to the top
  ([gnome/collection](mockups/gnome/collection.png) (5),
  [android/collections](mockups/android/collections.png) (7)).
- A change to the tag tree, to collections, to field definitions or to the user's own
  account, made on another device, counts as a change that may have changed a grid it
  touches: the pill appears. The shell's collections, role and abilities follow at once.
- What the user did themselves shows at once, without the pill, and what is on screen
  keeps its place.
- An item that disappears while it is open in the viewer says so and offers the next.
  One that another device moves to the Trash says that, and offers Restore to someone
  who may.

### Waiting, nothing, and trouble

The same rules in every app; the pictures are
[gnome/grid-states](mockups/gnome/grid-states.png),
[android/grid-states](mockups/android/grid-states.png),
[gnome/viewer-states](mockups/gnome/viewer-states.png) and
[android/viewer-states](mockups/android/viewer-states.png).

- **Loading a grid:** as soon as the count is known the grid has its full size and
  shows empty tiles, which fill as thumbnails load, the ones on screen first; a tile
  whose item has no thumbnail shows its kind's icon. Jumping
  anywhere shows empty tiles at once. A spinner appears only when the count itself
  takes more than a second.
- **Nothing to show** is said in the words of the case: an empty library (with how
  items get in), an empty place, a search with no matches (inside a place, with a
  button that widens it to everywhere).
- **The library cannot be reached:** with nothing on screen yet, a full page says so
  with a button to try again. With a grid already shown, the grid stays and a banner
  sits across its top until the connection is back; the app keeps trying by itself.
- **The library no longer accepts this device:** the app says so in place of the grid. It
  tries again only when the network changes or the library is paired again.
- **A file that will not decode**, though its format is in the set (a damaged file, a
  video too heavy for the device, a desktop without its codecs), says so, names the
  format where it knows it, and offers the file to another app. It is a failure, not an
  expected state: every item in a grid is meant to show. A file that failed to load
  offers one retry. Previous and next keep working in every such state.
- **A file Hoard does not take** (one that is not media, or that the library cannot
  convert) never becomes an item: its row in the upload list says why.

### What a role cannot do is not shown

A control a user's role does not allow is absent, not greyed. The Trash place, adding,
and every administrative area appear only for those who can use them
([auth.md](auth.md)).

## Every area of v1

The maps: [map/gnome](mockups/map/gnome.png), [map/android](mockups/map/android.png),
[map/windows](mockups/map/windows.png). M2 is detailed below, and the basic Windows
app; the rest is the starting point of M3's and M4's design slices. In the Windows
column "M3" is the basic app, built alongside M3, and "M4" is its parity with GNOME.

| Area | What it is for | GNOME | Android | Windows |
|---|---|---|---|---|
| Getting in | Reaching a library | The bundled library needs nothing. M2 | Pairing: scan or link, confirm. M2 | A new install asks: start a library on this PC, or pair by link. M3 |
| Places | Moving between All, Inbox, Tags, collections, Trash | Sidebar; deeper levels in the content under a path bar. M2 | Navigation bar; back goes up. M2 (Trash, from the account list: M4) | Navigation pane; deeper levels in the content under a path bar. M3 |
| Grid | Looking through a place | M2 | M2 | M3 |
| Search | Finding by query | Text, scope, suggestions: M2. Suggested values, saving, the Trash: M3 | Text, scope, suggestions: M2. Suggested values, saving, the Trash: M4 | Text, scope, suggestions: M3. Suggested values, saving, the Trash: M4 |
| Viewer | Looking at or playing one item | Image, video, sound: M2. Pages ([An item of several pages](#an-item-of-several-pages)), versions, attachments, [editing a picture](#editing-a-picture): M3 | Image, video, sound: M2. The rest: M4 | Image, video, sound: M3. The rest: M4 |
| Details | Reading and editing what an item carries | Read, and editing tags, the title, the description and field values: M2. Filing into collections: M3 | Read: M2. Edit: M4 | Read, and editing tags, the title, the description and field values: M3. Filing into collections: M4 |
| Adding | Getting files into the library | Choosers for files and folders, drop, paste, options, the upload list: M2. By address, several files as one item: M3 | Share to Hoard, pick files, by address, the upload list: M4 | Pickers for files and folders, drop, paste, options, the upload list: M3. By address, several files as one item: M4 |
| Selection | Acting on many items ([A selection](#a-selection)) | A mode with an action bar: M3 ([gnome-screens.md](gnome-screens.md#selecting)) | Long press starts it: M4 | M4 |
| Reshaping | Combining items into one, ordering and splitting an item's pages, adding pages, adding a version; with it, attaching a file, which needs only the right to edit items | Combining from a selection; pages from the grid of an item's pages ([An item of several pages](#an-item-of-several-pages)); [attachments](#attachments) from the details, [versions](#a-pages-versions) from the viewer and the details: M3 | M4 | M4 |
| Triage | Emptying the Inbox | Marking one item triaged, from the viewer and the grid: M2. Over a selection: M3 | M4 | Marking one item triaged: M3. Over a selection: M4 |
| Trash | Moving to it; restoring; deleting for good, one item or all of it (admin) | One item at a time, and Empty: M2. Over a selection: M3 | M4 | One item at a time, and Empty: M3. Over a selection: M4 |
| Collections | Creating, nesting and ordering collections; filing items into them; editing a smart collection | New Collection, at the top level or inside another: M2. Filing, renaming, moving, ordering, deleting, drag and drop: M3 ([Collections](#collections), [gnome-screens.md](gnome-screens.md#collections)). Smart collections: M3 | M4 | New collection: M3. The rest: M4 |
| Tag manager | Adding, renaming, aliasing, moving, merging and deleting tags, with no items in the way | A page from the main menu, and a tag's own menu: M3 ([Tags](#tags)) | From the account list: M4 | M4 |
| Slideshow | Playing a place, a search or a selection ([A slideshow](#a-slideshow)), and [saved slideshows](#a-saved-slideshow) with their layouts ([decision 0186](../decisions/0186-a-slideshow-is-a-thing-of-its-own.md)) | A page of its own, started from the header, the action bar, the viewer and a collection's menu; saved ones in the sidebar, each with a page: M3 ([gnome-screens.md](gnome-screens.md#a-slideshow)); layouts of several views after the rest | M4 | M4 |
| Sharing | Opening the library to the network; adding a device | A switch and a code, in a dialog of their own: M2. Both in [library settings](#library-settings), and invites: M3 | Add a Device: M4 | A switch and a code, for the library on this PC: M3. Invites: M4 |
| Libraries | Pairing with more than one library and switching ([Several libraries](#several-libraries)) | The library button at the head of the sidebar, pairing by link and a Libraries dialog: M3 | The account list: M2 | The list at the head of the navigation pane, and Settings: M3 |
| Library settings | The library's name, people and roles, invites, devices, who may see sensitive items, sharing, problems ([Library settings](#library-settings)); custom fields ([Fields](#fields)); export and import, on the library's computer ([Export and import](#export-and-import)); the wtag import is a command | A dialog from the main menu, for everyone, cut to the role: M3 ([gnome-screens.md](gnome-screens.md#library-settings)) | What an admin needs away from the desk: M4 | M4 |
| App settings | This device: background running and start at login (GNOME, Windows); the device's name and forgetting a library (Android); showing sensitive items here | Preferences: M2; sensitive items: M3, built | Settings: M2 (sensitive M4) | Settings: the background, start at sign-in, keeping the PC awake, the paired libraries. M3 (sensitive M4) |

### Collections and the tag manager

Making a collection is M2's. Filling and arranging, and the tag manager, are designed
([Collections](#collections), [Tags](#tags)).

**Making a collection** is in the GNOME app from M2, so that M2 has collections to
show ([decision 0031](../decisions/0031-gnome-design-changes-three-points.md),
[gnome/new-collection](mockups/gnome/new-collection.png)); its detail is in
[gnome-screens.md](gnome-screens.md#making-a-collection).

- A plus on the sidebar's Collections heading makes a top-level collection.
- **New Collection** in the add button's menu makes one inside the collection being
  shown, or at the top level from anywhere else. The add button is where everything
  new begins: files, a collection, and from M3 an address.
- Either way a small dialog asks for the name, and the app then shows the new, empty
  collection, whose empty state invites a drop.
- A smart collection is made by saving a search (M3, `design-gnome-search-building`).

**Filling and arranging** are detailed: the rules are [Collections](#collections)
above, and GNOME's screens are in [gnome-screens.md](gnome-screens.md#collections).

**The tag manager** is detailed: the rules are [Tags](#tags) above, and GNOME's
screens are in [gnome-screens.md](gnome-screens.md#tags).

## GNOME: the M2 flows

One window ([gnome/library](mockups/gnome/library.png)). Nothing but dialogs opens over
it. It follows the GNOME Human Interface Guidelines. Each screen's widgets, its layout
from the narrowest window to the widest, its states and its copy are in
[gnome-screens.md](gnome-screens.md).

### The window

- **Sidebar:** All, Inbox with its count, Tags, the Trash for someone who may see it
  ([gnome/trash](mockups/gnome/trash.png) (1)), then the library's top-level
  collections, regular and smart told apart by icon (1, 2). It is flat: what is inside
  a collection or tag is reached in the content, so the sidebar never becomes a tree.
  The row of the top-level place stays selected while the content goes deeper. A plus
  on the Collections heading makes a collection (9).
- **Sidebar header:** the main menu (3): Share With Other Devices, Preferences,
  Keyboard Shortcuts, About Hoard. M3 adds Manage Tags, Library Settings and Libraries
  to it, and Share With Other Devices then opens
  [Library Settings](gnome-screens.md#library-settings).
- **Content header:** the add button (4), the search entry, always visible in a
  window wide enough for it (5), and view options (6), under the stock sort icon (`view-sort-descending-symbolic`), not
  one that reads as a filter.
- **Foot of the sidebar:** the progress of uploads, only while there are any.
- **A narrow window** hides the sidebar until it is asked for, and under 500 sp turns
  the search entry into a button ([gnome/narrow](mockups/gnome/narrow.png)).

### Browsing a grid

Purpose: look through a place and open something.

- Choosing a sidebar row shows that place. In a collection or tag, a **path bar** names
  the way from the top-level place, each part a button
  ([gnome/collection](mockups/gnome/collection.png) (2)); folder tiles come first (3),
  then items (4), with a count of each at the end of the path bar's row.
- Back and forward walk the places and searches visited, each restored at its scroll
  position. The viewer is not one of them: going back from the viewer closes it.
- **A click opens the item.** Selecting is a mode
  ([A selection](#a-selection); Ctrl+click, Shift+click, a rubber band, and more in
  [gnome-screens.md](gnome-screens.md#selecting)); the gaps between tiles are wide
  enough to start a rubber band in.
- **A tile's menu** has Open, Details, Copy, Open in Another App, Open Original in Another
  App where there is one, and what acts on the item's state; a folder's has Open.
- View options ([gnome/view-options](mockups/gnome/view-options.png)): the sort field,
  its direction, tile size.

| Do this | With |
|---|---|
| Open the focused item or folder | Enter, or a click |
| Open it with the details shown; copy it; its menu | Alt+Enter; Ctrl+C; Menu or Shift+F10, or a right click |
| Move focus | Arrow keys, Home, End, Page Up, Page Down |
| Up to the parent place | Alt+Up, or the path bar |
| Back, forward | Alt+Left, Alt+Right, the mouse's back and forward buttons |
| Search | Ctrl+F, or simply typing |
| Reload | F5 or Ctrl+R. From M3 Ctrl+R alone: F5 plays a slideshow ([A slideshow](#a-slideshow), [decision 0191](../decisions/0191-f5-plays-a-slideshow-and-reload-keeps-ctrl-r.md)) |
| Larger, smaller tiles | Ctrl+Plus, Ctrl+Minus |
| Add files; with options; a new collection | Ctrl+O; Shift+Ctrl+O; Shift+Ctrl+N |
| Paste files or a picture | Ctrl+V, with focus anywhere but a text field |
| Move the focused item to the Trash; mark it as triaged, in the Inbox | Delete; Ctrl+M |
| Delete the focused item for good, in the Trash (asks first) | Delete |
| Main menu; shortcuts; preferences | F10; Ctrl+?; Ctrl+comma |

States: [gnome/grid-states](mockups/gnome/grid-states.png). The one that is GNOME's
own is the bundled server having stopped and not come back by itself: "The Library
Stopped", with Start Again (6).

### Search

Purpose: narrow to what a query matches, from wherever one is.

- Ctrl+F or typing in the grid puts the cursor in the entry
  ([gnome/search-typing](mockups/gnome/search-typing.png) (1)). Suggestions appear
  beneath it; Up and Down choose, Tab completes, Enter completes, searches and puts
  focus in the grid (2). Tab moves focus as usual when no suggestions are shown.
- The grid follows the query after a short pause in typing (3).
- Inside a place, the scope switch sits beside the entry
  ([gnome/search](mockups/gnome/search.png) (2)): the place's name, or Everywhere.
  Ctrl+F searches in the place, Shift+Ctrl+F everywhere.
- A line above the grid gives the count, the scope and the order in force (4, 5).
  While the query is wrong, it gives the reason instead
  ([gnome/search-mistake](mockups/gnome/search-mistake.png)).
- Escape, or the entry's clear button, ends the search and returns to the place. A
  search is an entry in back and forward like a place.
- A search with no matches offers Search Everywhere when it was scoped
  ([gnome/grid-states](mockups/gnome/grid-states.png) (4)).

### Viewing

Purpose: see one item properly, and go through its neighbours.

The viewer replaces the grid and the sidebar in the same window
([gnome/viewer-image](mockups/gnome/viewer-image.png)). Its header has back (1), the
title or file name and the position in the grid (2), details (3) and the item menu (4):
Copy, Open in Another App, Open Original in Another App (only for an item whose file
the library converted), Fullscreen. For someone who may triage, the header also has
Move to Trash and, while the item is in the Inbox, Mark as Triaged, and the menu ends
with both ([gnome/item-actions](mockups/gnome/item-actions.png) (5 to 7);
[Inbox and Trash](#inbox-and-trash)).

| Do this | With |
|---|---|
| Back to the grid | Escape (first leaves fullscreen), the back button, Alt+Left |
| Previous, next | Page Up, Page Down, with the focus anywhere, the details included; the buttons at the sides; also Left, Right wherever there is no seek bar; the scroll wheel, unless Preferences gives it to zoom |
| First, last | Home, End |
| Details | F9 |
| Add tags | Ctrl+T: the details open and the focus is in their tag entry |
| Move to Trash; for an item in the Trash, delete for good (asks first) | Delete, with the focus outside the details |
| Copy the item | Ctrl+C |
| Mark as triaged | Ctrl+M, with the focus anywhere, the details included |
| Fullscreen | F11; a double-click on the media; on a video also F |
| Zoom a picture | Ctrl+scroll or pinch at the pointer, or the wheel alone when Preferences gives it to zoom; Ctrl+Plus, Ctrl+Minus; Ctrl+0 fits; Ctrl+1 shows it at full size; dragging pans |
| Play, pause a video, a sound or an animation | Space, a click on the picture |
| Seek | Left, Right: ten seconds; dragging the bar |
| Volume | Up, Down; M mutes |

- Header and controls fade while the pointer rests and return when it moves; while a
  video plays the pointer hides too
  ([gnome-screens.md](gnome-screens.md#controls-over-the-media)).
- **Video** ([gnome/viewer-video](mockups/gnome/viewer-video.png)): play, seek, volume,
  then subtitles when the item has any, speed, audio track, fullscreen. It stops at
  its end unless Repeat is on.
- **Sound** ([gnome/viewer-audio](mockups/gnome/viewer-audio.png)): the same controls
  under the item's cover attachment, or a placeholder, with its title and description.
- A sound's embedded cover becomes its cover attachment when it is added. A sound
  without a cover shows the placeholder. In M2 the subtitles menu lists only the
  tracks the video file itself carries; [attaching a file by hand](#attachments) is
  M3's.
- An item of several pages shows its first page in M2, and its details say how many it has.
  M3 pages through it ([An item of several pages](#an-item-of-several-pages)).
- Closing the window stops playback.
- **Details** ([gnome/viewer-details](mockups/gnome/viewer-details.png)): a side pane
  with title and description (2), tags and collections (3), fields and files (4). It
  stays as it was left, from item to item and from one session to the next (1, 5). In
  a narrow window it is a sheet from the bottom
  ([gnome/viewer-narrow](mockups/gnome/viewer-narrow.png)). Someone who may edit sees
  it as rows that take the change
  ([gnome/details-edit](mockups/gnome/details-edit.png)): the tags in an entry with
  suggestions ([gnome/details-tags](mockups/gnome/details-tags.png)), a row for every
  field by its type ([gnome/details-fields](mockups/gnome/details-fields.png)), and
  what an edit that is not saved looks like
  ([gnome/details-states](mockups/gnome/details-states.png)).
- States: [gnome/viewer-states](mockups/gnome/viewer-states.png).

### Inbox and Trash

Purpose: clear the Inbox, and get rid of what should not be kept, one item at a time
([Acting on an item's state](#acting-on-an-items-state); each part's detail is in
[gnome-screens.md](gnome-screens.md#an-items-state)).

- **On a tile**, its menu has Move to Trash, and in the Inbox Mark as Triaged
  ([gnome/item-actions](mockups/gnome/item-actions.png) (1, 2)); Delete and Ctrl+M do
  the same for the focused tile. M2 has no selection: M3's uses the same menu and keys.
- **In the viewer**, two buttons in the header, the item menu and the same keys (5 to
  7). The viewer shows the next item; Ctrl+T, tags, Ctrl+M goes through an Inbox with
  the keyboard alone.
- **A toast** says what was done, with Undo (3, 8).
- **An item in the Trash**, stepped back to, says so and offers Restore
  ([gnome/viewer-trashed](mockups/gnome/viewer-trashed.png)).
- **The Trash** ([gnome/trash](mockups/gnome/trash.png)) is the fourth row of the
  sidebar. Its header has its name where the search is elsewhere (2); a row above its
  grid has the count and, for an admin, Empty Trash (3, 4); a tile's menu has Restore
  and, for an admin, Delete Permanently (5). Its viewer has Restore in the header and
  details that only show ([gnome/trash-viewer](mockups/gnome/trash-viewer.png)).
- **Delete Permanently and Empty Trash ask first**
  ([gnome/trash-states](mockups/gnome/trash-states.png) (3, 4)). While the Trash is
  emptied, the row above its grid shows how far it is (2).

### Adding files

Purpose: get files in with as little ceremony as possible; sorting them out is what the
Inbox is for.

- Three ways in, one behaviour: the add button's file chooser
  ([gnome/add-menu](mockups/gnome/add-menu.png) (1)), dropping files or folders
  anywhere on the window ([gnome/add-drop](mockups/gnome/add-drop.png)), and pasting
  files or a copied picture. **The files start uploading at once.** Nothing asks first.
  The add menu has Add Folder beside Add Files (3), because the system's chooser picks
  files or folders, never both.
- Hoard takes pictures, animations, video and sound. The file chooser offers those by
  default, and the library judges each file by what it holds: one in a format outside
  the [set](server.md#formats) is converted while its row says Processing, and one the
  library does not take ends as a failed row that says so, with no Try Again.
- Every new item arrives in the Inbox. Added while a regular collection is shown, the
  items join that collection too.
- **Add With Options** ([gnome/add-menu](mockups/gnome/add-menu.png) (4)) is the way to
  decide beforehand: one dialog ([gnome/add-dialog](mockups/gnome/add-dialog.png)) that
  opens first and gathers the files and folders itself (1), with tags (4) and
  collections (6) for all of them. A tag named there that does not exist yet is made
  with the add (5). Adding several files as the pages of one item joins the dialog in
  M3 ([Adding files as one item](#adding-files-as-one-item)).
- **New Collection** is in the add menu too
  ([gnome/add-menu](mockups/gnome/add-menu.png) (5)).
- **Progress** ([gnome/add-progress](mockups/gnome/add-progress.png)): one line at the
  foot of the sidebar for everything being added (1). A click opens the list, a row a
  file, with Cancel All (2). The line goes away when everything finished without
  trouble; a failure keeps it there until it is looked at (4).
- A file the library already holds makes no new item. Its row says "Already in the
  library" with Show, and the collection and options of this add are applied to the
  existing item (3).
- A new item appears in the Inbox, and in every place shown that it belongs to, once
  it is ready; until then its row in the list says Processing. When a
  batch finishes, a toast says how many items were added, with Show, which opens the Inbox;
  when the window is not in front, a desktop notification says it
  ([gnome/add-finished](mockups/gnome/add-finished.png)).
- Show on a file that was already in the library opens that item by itself in the
  viewer. A file held by an item in the Trash brings that item back; one held by an
  item the user cannot see has no Show
  ([data-model.md](data-model.md#duplicates)).
- Uploads continue when the window is closed, where the app stays in the background
  ([gnome.md](gnome.md#the-bundled-servers-lifetime)). Where closing quits the app, it
  asks first ([gnome/add-close](mockups/gnome/add-close.png)). Nothing unfinished is
  resumed after the app was quit.

### Sharing, and adding a device

Purpose: let the Android app pair with the desktop's library ([decision
0024](../decisions/0024-gnome-m2-gains-search-and-sharing.md)).

Share With Other Devices, from the main menu
([gnome/share](mockups/gnome/share.png)):

- **Share on the Network**, off in a new library (1). On, the bundled server opens its
  network listener and a row says where it can be reached (2, 3). Off closes it again;
  paired devices stay paired. If the listener cannot be opened, the switch returns to
  off and a row says why (7). Each address the library can be reached at is shown,
  Tailscale's first, and the code holds them all ([server.md](server.md#listening)).
- **Add a Device**, shown while sharing is on: a code as a QR and, by Copy Link, as a
  link (4, 5). It pairs one new device to the same user, works once and for a short
  time, and is replaced when used or expired. The dialog stays open and names the
  device that used it (6).

Inviting another person, the list of devices and revoking one are M3's, designed in
[Library settings](#library-settings), which takes the switch and the code into its own
screen ([decision 0207](../decisions/0207-sharing-and-adding-a-device-are-in-library-settings.md)):
the dialog described here is what M2 built and stays until `gnome-settings-devices`
replaces it. Its detail is in
[gnome-screens.md](gnome-screens.md#share-with-other-devices).

## Android: the M2 flows

Compose with Material 3, edge to edge, with the system's predictive back. The screens
are taken to the level a slice builds from in [android-screens.md](android-screens.md):
the components, every width from a phone held upright to a wide window, the states and
the copy. Android's labels are in sentence case, as Material asks
([decision 0043](../decisions/0043-android-design-settles-three-points.md)).

### Pairing

Purpose: reach a library without typing anything. It is the whole app until it has
succeeded once ([android/pairing](mockups/android/pairing.png)).

1. **Start:** Scan a code, or Paste a link instead (1, 2). Pair with a link shows one
   field and a Paste button (5). A pairing link tapped in another app opens Hoard at
   step 3.
2. **Scanner:** asks for the camera when it opens, not before; reads the code as soon
   as it is in view (3). Camera refused: the screen says so and offers the link and the
   system's settings
   ([android/pairing-permissions](mockups/android/pairing-permissions.png) (4)).
3. **Checking the code:** the app asks the library what the code carries (4), at
   every address in the code at once, and goes on with the one that answers
   ([auth.md](auth.md#choosing-an-address)). This is the first time the phone reaches
   the library, so when the only addresses left to try are on the local network,
   Android's local-network prompt comes up here
   ([android.md](android.md#network),
   [android/pairing-permissions](mockups/android/pairing-permissions.png) (1)). A
   progress indicator shows over the screen the code came from. Asking does not use the
   code up.
4. **Confirmation:** the library's name and address, and who this phone will be (6). A
   field for the device's name, filled in with the model (7). **Pair** uses the code
   (8) and shows progress on the button.
5. On success the app opens the library at All.

What can go wrong ([android/pairing-errors](mockups/android/pairing-errors.png)), at
step 3 or, for the first, at Pair as well:

- A code that was used, has expired or is not Hoard's (1).
- No answer from any of the code's addresses. The code is not used up, so Try again
  can succeed (2).
- The local-network permission missing, which Android makes look like a timeout, so the
  app does not try a local address without it, and says so when nothing else answered
  ([android/pairing-permissions](mockups/android/pairing-permissions.png) (2, 3)).

### Browsing

Purpose: look through a place and open something.

- **Top level** ([android/library](mockups/android/library.png)): a search bar with
  view options and the account avatar (1 to 3), the grid, and a navigation bar: All,
  Inbox, Collections, Tags (5). From 600 dp wide the bar is a rail at the side (8).
  Each of the four keeps where it was when another is chosen. Tapping the one already
  shown goes to its top level, and at the top level scrolls to the top.
- **Collections** and **Tags** show their top level as folder tiles
  ([android/collections](mockups/android/collections.png) (1, 3)). Inside one, the bar
  names the place and its parent, with back, search and view options (4, 5); folder
  tiles first, then items (6). The navigation bar stays.
- **The account list** ([android/account](mockups/android/account.png)): who you are
  here and what this device is called (1), the paired libraries and which is shown (2),
  Pair with another library (3), Settings and About (4). Switching library opens it
  where it was left.

| Do this | With |
|---|---|
| Open an item or folder | Tap |
| Go up a level, leave a search, close the viewer | Back: the gesture or the bar's arrow |
| From the top of Inbox, Collections or Tags | Back goes to All; from All it leaves the app |
| Jump through a long grid | Drag the scroll handle, which shows where it is ([android/library](mockups/android/library.png) (7)) |
| Reload | Pull down at the top |
| Top of the place | Tap its item in the navigation bar again, twice from deep inside it |

A long press does nothing in M2. It starts a selection in M4.

States: [android/grid-states](mockups/android/grid-states.png). An empty library says
where files come from, since the phone cannot add any in M2 (5).

### Search

Purpose: the same as on the desktop, shaped for a keyboard that covers half the screen
([android/search](mockups/android/search.png)).

- Tapping the search bar, or the search button inside a place, opens search over the
  whole screen with the keyboard up (1). In a wide window it opens as a panel under the
  bar (10).
- Scope chips appear when it was opened inside a place (2). Suggestions fill the screen
  under them; a tap completes the word (3). With nothing typed the list is the recent
  searches (4).
- Submitting shows the results as a flat grid under the query (5), with scope still
  changeable (6) and the order beside it (7). Tapping the query edits it again.
- Back returns to where the search started.
- A mistake is underlined with its reason beneath (8).

### Viewing

Purpose: see one item properly, and go through its neighbours with a thumb.

The viewer is a screen of its own, edge to edge
([android/viewer-image](mockups/android/viewer-image.png)).

| Do this | With |
|---|---|
| Previous, next | Swipe right, left |
| Back to the grid | Back, or swipe the picture down |
| Details | Swipe up, or the button |
| Hide or show the bars | Tap |
| Zoom, pan | Pinch or double-tap; drag |
| Play, pause | The button; a tap shows or hides the controls |
| Ten seconds back or forward | The buttons; a double tap on the left or right half |
| Seek | Drag the bar |

- **Details** are a sheet over the picture
  ([android/viewer-details](mockups/android/viewer-details.png) (1 to 4)), and a pane
  beside it in a wide window (5): the same sections as on the desktop. Swiping sideways
  still changes item with the sheet open. A tag or collection in it goes to that place;
  back from there returns to the viewer.
- While a picture is zoomed in, a drag only pans: it does not change item, close the
  viewer or open details. With the sheet open, swiping down closes the sheet, not the
  viewer.
- The menu in the bar holds Open in another app and, for an item whose file the library
  converted, Open original in another app.
- **Video** ([android/viewer-media](mockups/android/viewer-media.png)): the menu holds
  subtitles, speed, audio track (6) and Repeat. Turning the phone turns the video, and a
  button
  turns it without turning the phone (4).
- **Sound:** cover or placeholder, title, the same controls (10).
- A sound, and a video's sound, keep playing with the screen off or the app in the
  background as long as the viewer is the open screen, and stop when the viewer moves
  on or closes (12). Android requires a media session and its notification for that; it
  does not make a mini-player.
- States: [android/viewer-states](mockups/android/viewer-states.png).

## Windows: the basic flows

One window ([windows/library](mockups/windows/library.png)), in WinUI 3, following
Windows' design guidance. Designed and not built: nothing of it has been seen on
Windows. Each screen's controls, its layout, its states and its copy are in
[windows-screens.md](windows-screens.md), by reference to the GNOME app's; the flows
under [GNOME: the M2 flows](#gnome-the-m2-flows) are the Windows app's too, with what
follows in place of what they say of the window, of getting in and of the background
([decision 0093](../decisions/0093-the-frame-of-the-windows-app.md),
[decision 0094](../decisions/0094-the-windows-app-draws-three-controls-itself.md),
[decision 0095](../decisions/0095-what-the-windows-app-shows-outside-its-window.md)).
Its labels are in sentence case.

### Getting in and libraries

Purpose: reach a library, on this PC or someone else's, and move between them.

- **A new install asks** ([windows/first-run](mockups/windows/first-run.png)): Start a
  library on this PC, or Connect to a library. Nothing runs until one is chosen. The
  first warns that the library is removed with the app.
- **Pairing is by link** ([windows/pairing](mockups/windows/pairing.png)), pasted or
  opened from another app: nothing is scanned and nothing is typed. The app asks the
  library what the code carries, shows the library's name and address and who this PC
  will be, takes the PC's name, and Pair uses the code. What can go wrong is what can
  on [Android](#pairing).
- **The library shown** is named at the head of the navigation pane, and a click there
  lists the others ([windows/library](mockups/windows/library.png) (3, 4)): the one on
  this PC first, then each paired library with who this PC is signed in as there. One
  window shows one library at a time.
- **An app with a library on this PC** stays in the notification area when its window
  is closed, can start at sign-in, and can share its library with other devices
  ([windows/share](mockups/windows/share.png),
  [windows/tray](mockups/windows/tray.png)). **An app that only connects** does none of
  it: closing its window quits it.

### The window

- **Title bar:** back, the button that narrows or opens the navigation pane, the search
  box, always visible outside the Trash, and Add files at its end with a menu of the
  other ways to add ([windows/library](mockups/windows/library.png) (1, 2, 8)).
- **Navigation pane:** the library, then All, Inbox with its count, Tags, the Trash for
  someone who may see it, then the top-level collections under a heading with a plus
  (5, 6). At its foot, Share with other devices, for the library on this PC, and
  Settings (7), and above them the progress of uploads while there are any.
- **There is no main menu.** Settings is a page of the window
  ([windows/settings](mockups/windows/settings.png)) and holds what GNOME's Preferences
  holds, the paired libraries, the keyboard shortcuts and About.
- **The window goes no smaller than 640 × 480 px.** Under 1008 px the pane is a strip
  of icons that opens over the grid; nothing else changes with width
  ([windows/search](mockups/windows/search.png) (7, 8)).
- **The row above the grid** holds the path bar or the place's name, the counts, and
  Sort and view (9): the order, its direction, the tile size.

### Browsing, search, viewing, the Inbox and the Trash, adding, sharing

As on GNOME ([browsing](#browsing-a-grid), [search](#search-1), [viewing](#viewing),
[Inbox and Trash](#inbox-and-trash), [adding](#adding-files),
[sharing](#sharing-and-adding-a-device)), with these differences:

- **The grid** waits on `spike-windows-grid`
  ([windows-screens.md](windows-screens.md#what-the-spikes-may-change)).
- **The viewer's buttons are in the window's title bar**
  ([windows/viewer](mockups/windows/viewer.png)). The details are a pane beside the
  media at every width.
- **What plays keeps playing while the window is minimised or behind another**, shows
  in Windows' media controls with play and pause, and stops when the viewer moves on
  or the window is closed
  ([windows/viewer-video](mockups/windows/viewer-video.png) (6)).
- **A message at the window's foot**, the app's own, says what was done, with Undo or
  Show, where GNOME has a toast ([windows/trash](mockups/windows/trash.png) (8)).
- **A question that destroys** (Delete permanently, Empty Trash, Stop adding files)
  has the button that acts at the left and Cancel as the default.
- **Adding** also shows on Hoard's taskbar button, and a batch that finishes out of
  sight is a Windows notification ([windows/adding](mockups/windows/adding.png)
  (8, 9)).
- **Sharing** says that the library is reachable only while the user is signed in and
  the PC is awake, and has a switch, off at first, that keeps the PC awake while
  sharing and plugged in ([windows/share](mockups/windows/share.png) (1, 3)).

The keys are GNOME's, in every table above, with these changes:

| Do this | On Windows |
|---|---|
| Search here | Ctrl+E as well as Ctrl+F and typing |
| Details | Alt+Enter or Ctrl+I, in the grid and in the viewer; not F9 |
| Undo a move to the Trash or a mark, while its message shows | Ctrl+Z |
| Move between the title bar, the pane, the content and the details | F6, Shift+F6 |
| Keyboard shortcuts | F1 as well as Ctrl+? |
| The main menu, and the sidebar in a narrow window | None: there is neither |

## What each screen needs from the core

The core owns the state below; each app draws it and owns navigation: which screen is
up, the stack of places visited, focus and scrolling
([core.md](core.md#what-lives-in-the-core)). Anything named "the platform's" stays in
the app.

### The shell

For the sidebar or navigation bar, and for anything that is true of the whole library.

- The library's name; the user's name and role; what the role can do (add, edit an
  item's tags and fields, make a tag, make a collection, see the Trash, triage, delete
  for good, administer), so that absent controls are absent.
- The Inbox's count. The top-level collections: id, name, regular or smart.
- The connection: connecting, connected, lost and retrying, or ended, because the library
  no longer accepts this device (tried again when the network changes) or refused it for
  another reason. One fact, shown by every screen in
  its own way. While retrying, which of the library's addresses the platform held back.
  That the bundled server has stopped is the desktop app's to know, since
  the app supervises it ([gnome.md](gnome.md#the-bundled-servers-lifetime),
  [windows.md](windows.md#the-bundled-servers-lifetime)).
- A command that makes a regular collection, from a name and the collection it goes
  inside or none, answering with the new collection or why it was refused (GNOME M2).
- For [an item's state](#acting-on-an-items-state) (GNOME M2, Android M4; built by
  `vm-item-states`, [core.md](core.md#an-items-state)):
  - Commands, each naming its item: move to the Trash, restore, mark triaged, put back
    in the Inbox (the undo of the mark), delete for good. They belong to the library
    and not to a screen, since a tile has no viewer and a selection will have neither.
    Each answers once the library has, and says why when it failed: the library did
    not answer, which may pass; the role does not allow it; the item is gone; the item
    is not in the Trash, for a delete. One already taken is carried through whatever
    the app shows next.
  - A command that asks the library to empty the Trash, answering when the library has
    taken the request.
  - Whether the Trash is being emptied, by whichever device, and how far: how many of
    how many, once the library has counted; and that the last emptying failed.

### A grid

One per grid on screen or in the back stack.

Given by the app:

- The place: All, Inbox, Trash, a collection, a tag, the top level of collections, the
  top level of tags.
- A search, if there is one: the query text and the scope (this place, or everywhere).
  Only the Inbox, a collection and a tag have a scope to choose; elsewhere a search is
  of the whole library, and in the Trash, from M3, of the Trash.
- The order: field, direction, and for a random order the seed. The core remembers the
  order per place on this device. Every place offers every field sort and random, a
  regular collection also its own order, the Trash also when trashed: the sortable
  fields are the built-in keys and the custom fields of `GET /api/fields`, and each
  range the server answers carries the sort in force and the place's default
  ([server.md](server.md#grids)). A search's order lasts for that search and is not
  kept, and a collection's own order is not offered during one.
- Which positions are on screen. This is what drives loading, the visible ones first.

Given back:

- The place's name and the path to it from its top-level place (ids and names).
- The children: id, name, kind (regular collection, smart collection or tag), item
  count. A collection's are few, but the top level of tags can hold thousands after an
  import, so children are loaded by position as items are.
- The item count, or that it is not known yet.
- Per loaded position: the item's id, its kind, where its thumbnail loads from (the
  platform's image loader fetches it, with the headers the core supplies; every item
  given has its thumbnail made, so one not found means it has none; given again, as a
  viewer's files are, when the library is reached at another address), what its
  badge needs (duration, page count, animated), a title for accessibility, and the
  value it is sorted by, which the scroll handle shows while it is dragged.
- The state: loading; ready; empty, with which kind of empty; failed, with whether
  trying again can help; and whether a reload is under way, from `reload()` until its reads have
  answered or one failed. The app shows its pull indicator for the reload the user asked
  for only; the quiet reloads (at the top, the pill's, Try again) show none.
- The query's state: good; incomplete; wrong, with the span and the reason. The last
  good result stays loaded while the query is not good.
- How far the search's text has been answered: not read (the text is not good, so
  nothing was asked), being read (its first read is out), its results shown, refused (the
  library found mistakes the core's own check did not; the mistakes are in the query's
  state), or failed (the first read failed; the status says why). A failure of the
  place's own reads while the search is out leaves it being read, and the results still
  install when it answers. Apart from that, whether the tiles and counts are a search's
  results (this text's or an earlier one's on the same grid) or the place's, which they
  are until the first results install. An app tells a search that has answered from one
  that has not by these, never by the reload flag.
- Suggestions for a query text and cursor position: what to show, a second line (a
  tag's parent, how many items carry it), what it replaces, whether it matched an
  alias. Search keys are suggested too, and nothing where a value is typed. The same
  suggestions, tags only, serve the tag field of Add With Options.
- "May have changed": set when the event stream says the result could differ through
  another device's doing. The app reloads at once when at the top, and shows the pill
  otherwise. When the change touches only items already loaded, they refresh in place
  and the flag is set only if something moved. A change this device made (an item it
  added becoming ready) reloads the grid at once, keeping what is on screen in place, except
  while a viewer is open, when the flag is set instead.
- While a viewer is open, an item this device took out of the grid (moved to the Trash,
  restored or deleted from the Trash, marked triaged in the Inbox) keeps its position
  and the count stays, and what is loaded later is laid around it, with nothing skipped
  or shown twice. When the viewer closes, the grid drops those items and reloads at
  once, keeping its place, and the flag is not set for them.

Commands: reload; change query, scope or order.

Kept from one use to the next, in a per-device store that holds nothing secret: the
place and scroll position last shown, per library (the app asks for them at start and
says when to keep them); the order per place; the ten most recent searches per library,
kept when the app asks, newest first, offered with their place and scope (Android). The
store is a platform seam beside secure
storage ([core.md](core.md#platform-seams)).

Selection is not here in M2. M3 adds it to the grid: what the grid then holds and
takes is in [core.md](core.md#a-selection).

### Collections (M3)

For [Collections](#collections); the core has all of it ([core.md](core.md#collections)).

- The regular collections as a tree to pick from, as Add With Options has it, for the
  chooser and for the details.
- For a collection: its name, kind and path, and how many collections are inside it,
  for the question before it is deleted.
- Commands that belong to the library and not to a screen, each answering once the
  library has and saying why when it failed: file a selection into a collection, and
  with it take it out of another; take a selection out of a collection; file one item
  and take it out; rename a collection; move collections into another or to the top
  level, at a place among their siblings or at the end; delete collections. Filing,
  taking out and moving answer what an undo needs, and one command undoes any of
  them.
- In a grid: moving the selected items, or one, to a place in a regular collection's
  own order, and by one step or to either end; the same for the collections among a
  place's children. A selection that holds collections in place of items, with what
  a platform's list needs to draw it.
- What a drag carries is a selection the core has named, which outlives the grid it
  was made in: an app hands it back with where it was dropped.

### Tags (M3)

For [Tags](#tags) ([core.md](core.md#tags)). Built, in the
core: the lists, the two abilities, what is shown of one tag and the commands.

- A tag's children, and the top level, as a list read whole, each tag with its other
  names, its count and whether it holds tags; and the tags a typed text finds
  anywhere in the tree, each with its path and the name that matched.
- For a tag: its name, other names and path, how many items carry it itself as the
  person sees them, whether any item at all does, and how many tags are directly
  inside it, for the questions before a merge and a deletion.
- Commands that belong to the library, each answering once the library has and
  saying why when it failed: make a tag; change a tag's name and other names
  together, a refusal naming the tag that has the name; move tags into another or
  to the top level, with what an undo needs, and that undo; merge tags into
  another; delete tags.
- Whether this person may manage tags, and may arrange collections. That the tag manager
  is a stop in Back, though it is no place, is the app's, which keeps the history.

### Search (M3)

For [Search](#search); designed, not built ([core.md](core.md#search-m3)).

- Suggestions that complete a value after a key: each with what it writes, what it
  shows, and a second part where it has one.
- Making a regular collection of a search's results, as it stands.
- For the search in force: the query as it would be saved, with its scope written
  in, and whether it can be saved; and the command that saves it under a name, in a
  collection or at the top level, answering the collection made.
- Changing a saved search: a command that starts it for a collection; in the
  search's state, which collection is being changed and whether anything differs;
  commands that save it and that end it, and one that brings back an edit just ended.
- A search in the Trash, for those who see it: no scope to choose, and the Trash's
  default order.

### The viewer

- Made from a grid and a position. It follows that grid's items, so previous and next
  need no list of their own, and it reports its current position back so the grid can
  be shown there. It can also be made from one item's id, with no previous or next:
  that is what Show on an upload uses.
- For the current item: id, kind, title or file name, the thumbnail the grid already
  has, where to load or stream the file from (address and headers; the bytes are the
  platform's to fetch), its type and size, and for video and sound the subtitle and
  cover attachments ([Attachments and versions](#attachments-and-versions) below for
  those attached by hand). The file is the default version of the first page, always in the
  set. When that page has an original, the same for it (address and headers, file name,
  type and size), for Open Original in Another App and the details.
- Details: title, description, tags and collections (each with its path and id, so it
  can be navigated to), fields with their values, and a summary of the item's files
  (type, size, pages, versions, attachments).
- For the current item, once it is read: whether it is in the Inbox, and whether it
  is in the Trash, so that the app offers what fits it.
- State: loading; ready; failed; in the Trash (and not viewed from the Trash), for
  someone who may triage; gone (deleted, or no longer seen). A file that will not decode is found by the platform's decoder, not
  the core, and is the platform's failure to show. An item that changes elsewhere is read again in place.
- Playback (position, volume, speed, track, fullscreen) is the platform's. Whether the
  details pane is open is the app's, remembered by the app.
- For [an edit](#editing-in-the-details) (GNOME M2, Android M4; built by
  `vm-item-editing`, [core.md](core.md#editing-an-item)):
  - The fields as a list of every field the library has, not only those with a value:
    each with its type, whether it can be edited, a choice field's choices, the
    item's value or none, and the address the value opens when it is a web address. The built-in fields a person sets come first, then the custom
    ones, then who added and last changed the item.
  - Commands, each naming the item it edits: add a tag, one that exists or
    by a name (the tag of that name or alias, made if there is none); remove a tag; set
    a field's value; clear it. The title and the description are fields here.
  - Each command answers once the library has, and says why when it failed: the value
    is not valid, found before anything is sent; the library did not answer, which may
    pass; the role does not allow it; the library refused it; the item is gone.
  - What is edited shows at once, except a tag added, which shows when the library has
    answered and it is known which tag a name was. Edits to one item are sent in the
    order made. After each the item is read again, so what shows is what the library
    holds. An edit that fails shows the library's value again.
  - An edit already given is carried through when the viewer steps to another item or
    is closed, and still answers.
  - The suggestions for a tag's name are the query editor's, tags only, as for Add With
    Options.
  - The text being typed, the text that was not saved and its mark, and the mark for a
    value changed elsewhere are the app's: they are a row's state, like focus.

### An item's pages

For [an item of several pages](#an-item-of-several-pages) (GNOME M3, Android and
Windows M4; designed and not built, [core.md](core.md#an-items-pages)).

- **In the viewer**, for the current item once it is read: its pages in order, each
  with an id, its kind, where its thumbnail and its file load from, its type, size
  and length, and its original where it has one; which page is shown; and how many
  pages an item may hold. From the grid's tile, before the read, the page count.
- Previous and next know of pages: a step forward shows the next page, or the first
  page of the next item after the last; a step back the page before, or the last
  page of the item before. A second pair steps from item to item. A command shows a
  page by its position.
- What the viewer gives for the current item's file (for showing, copying and
  another app, and in the details) is the shown page's.
- **The grid of an item's pages** is drawn from the same list: it is read whole with
  the item, so it has no ranges, no snapshot and no count to wait for. Which pages
  are selected there is the app's.
- Commands, each naming its item, that belong to the library as
  [an item's state](#the-shell) does, and answer once the library has, saying why
  when they failed (the library did not answer, which may pass; the role does not
  allow it; the item or a page is gone; too many pages for one item):
  - put the pages in an order;
  - split pages out, as separate items or as one, or to the Trash, answering what
    was made, and its undo, answering how many pages came back;
  - combine a selection, answering what was combined, and its undo.
- An item whose pages change, by any device, is read again in place; the page shown
  stays the page shown.

### Attachments and versions

For [attachments](#attachments) and [a page's versions](#a-pages-versions) (GNOME M3,
Android and Windows M4; designed, not built, [core.md](core.md#attachments-and-versions)):

- For the item shown: its attachments, each with its id, kind, name, type, size,
  where it loads from, and the page it is for when it is a page's. For the page
  shown: its attached subtitles the library can read, each with a name, a language
  when one is known and where its track loads from, after the file's own; its cover;
  and its versions, each with what names it, its thumbnail, where it loads from, and
  whether it is the default.
- Which version is shown, and a command that shows another. It ends with the page:
  the core goes back to the default on a turn or a step.
- Commands that name their item: attach files and add a version, through the upload
  list; rename an attachment; change its kind; remove it; put a removed one back;
  make a version the default, and put the earlier default back; move a version to
  the Trash, and bring it back. Each answers once the library has, with why it
  failed, and what the app keeps for an Undo.
- Whether the person may do each: the abilities the shell gives.
- The upload list says, for a file attached or added as a version, which item it
  went to, and for a version when it has joined or why it never will.

### The editor

For [editing a picture](#editing-a-picture) (GNOME M3; designed, not built,
[core.md](core.md#editing-a-picture)):

- Whether the version shown can be edited, and when not, why: not a still picture,
  too large, the page full of versions, an edit of it being saved, the role, the
  Trash.
- The arithmetic every app must agree on with the library, as functions that hold no
  state: the size of the picture after its flips and quarter turns; the largest
  frame of a ratio that fits a picture turned by an angle; a frame moved or resized
  by a drag, held inside the picture and to its ratio; the size in pixels of what an
  edit will make.
- A command that saves an edit, naming the item, the page and the version it starts
  from, which answers once the library has taken it, with what the app keeps to
  learn when the edit has joined or failed and for an Undo; whether a page's edit
  is being saved; and the command that undoes it.
- The frame, the angle, the tools' state and the question on leaving are the app's.

### A slideshow

For [a slideshow](#a-slideshow) (GNOME M3, Android and Windows M4; designed, not
built, [core.md](core.md#a-slideshow)):

- Made from a grid, with a position to begin at or none; from what a selection
  named; from a collection's id; or from a viewer, which gives its grid and the item
  and page it shows. It reads its source itself and does not move the grid it was
  made from.
- The slide to show: its item and page, its kind, the thumbnail the grid has, where
  its file loads or streams from, its length, its title, and for a sound its cover.
  With it, the slide that follows, so that the app can fetch a picture ahead; the
  item's place in the show and how many items the show has.
- How the slide is timed, as a rule the core works out from its kind, its length and
  the settings: for the interval; in whole loops for at least the interval; or to its
  end or to a limit. What is not played at all is never given. The clock, the players and the transition are
  the platform's: the app tells the core when a slide is over, and when one could
  not be shown.
- Commands: the next slide, the one before; the settings, each change taking effect
  as [the shared rules](#a-slideshow) say; whether it is paused is the app's.
- State: reading its source; showing a slide; ended; nothing to play; paused by
  trouble, with the reason; and, as everywhere, the right to view gone.
- The soundtrack: the collection chosen for this library and its name, kept by the
  core; the track to play and where it streams from; commands that say a track
  ended or would not play, and that choose a collection or none. Its volume, its
  fades and the ducking are the app's.
- The settings but the soundtrack are kept by each app with its own settings.

For [a saved slideshow](#a-saved-slideshow) (GNOME M3; designed, not built,
[core.md](core.md#saved-slideshows)):

- The shell's list of slideshows, each with its id and name, in order of name, kept
  current; and whether the person may manage slideshows.
- One slideshow by id, for its page: its name, its source (what kind, its name and
  path, whether it is gone or its query has mistakes), its order, its settings, its
  transition, its soundtrack's name; a grid of what it plays, for the first items
  and the count; state loading, ready, failed, gone.
- Commands that answer once the library has, saying why when they failed (no
  answer; the role; a name taken; a name not valid; the slideshow or what it names
  gone; as many slideshows as the library holds): save the show that plays under a
  name, making a collection of a selection first; change the source, the
  order or a setting; rename; delete.
- A show made from a saved slideshow, which begins with its order and settings.
  Changes to that show's settings stay in the show.
- For [a layout](#a-layout): the show's layout as a tree of splits and its views,
  each with what it shows now, its own state and its settings; the mode's commands
  (enter, pick nothing: the app keeps the pick; split, set a ratio, add an overlay,
  remove, change a view's source or settings or opacity, done, cancel), done
  answering once a saved slideshow has taken it; whether another view can be added.

### The upload list (GNOME M2)

- Accepts files, and folders read through to their files, in any mix, with: the
  collection being shown if it is a regular one, and the options of Add With Options
  (tags, some of which may not exist yet; collections; as one item from M3). A pasted
  picture has no name; the app gives it one. A folder's files are taken by name: names
  starting with a dot and symlinked folders are left out, and a file whose extension is
  not a picture's, a video's or a sound's is passed over and counted. A file given on its
  own is always sent.
- For Add With Options: the regular collections as a tree to choose from.
- Per file: name, size, and a state: waiting; uploading, with progress; being
  processed, from its commit until its item is ready (a new item, or one already in
  the library that is still processing); added, with the item's id, once the item is
  ready; already in the library, with the existing item's id, or none when the user
  cannot see that item, once that item is ready; failed, with the reason and whether
  trying again can help. A file the library refused (not media Hoard takes, or one it
  could not read or convert) is failed with that reason, and trying again cannot help.
  While a file is converted, being processed says so and carries the conversion's
  progress.
- For the whole: how many of how many, overall progress (of bytes only), whether every
  byte is sent while files are still being processed, the time left when it can be
  estimated, whether anything failed, and whether anything is waiting or uploading (the
  app warns before a quit; a file being processed is committed and finishes on the
  server). A file is finished when its item is ready, or the add ended otherwise
  (failed, or refused); the list learns that an item is ready, or was refused, from the
  library's event stream.
- Commands: cancel all, cancel one, try one again, forget the finished ones. Only a
  waiting or uploading file can be cancelled; one tried again goes to the end of the
  queue.
- M3, designed and not built ([An item of several pages](#an-item-of-several-pages)):
  - Files given **as one item** are sent one after another and committed together,
    in the order given, which the app may set before they are sent. Each keeps its
    row. All are being processed until the library has judged every one; then each
    is added, with the item's id and its page, or failed with its own reason, and
    when none is fine there is no item.
  - Files given **as pages of an item** that exists: the same rows, each added once
    its page has joined the item, or failed with its reason. A file is never
    "already in the library" in either case.
  - The batch's event counts pages apart from items, and names the item when every
    page of the batch went to one.
- An event per finished batch (how many were added) for the toast. A batch is
  everything added while anything was waiting, uploading or being processed: files
  added while a batch runs join it, and it ends when nothing is left unfinished
  (owner, 2026-12-09, with `vm-upload-queue`).
- Files go up one at a time, in the order they were added (owner, 2026-12-09).
- Cancelling a file that has started uploading deletes what the library holds of it at
  once (owner, 2026-12-09).

Nothing of the list is kept on disk. An upload interrupted by the app being quit is
not resumed when it is next opened (owner, 2026-12-08); the app warns before a quit
that would interrupt one.

### Fields (M3)

Designed by `design-gnome-fields`, not built ([core.md](core.md#fields)).

- The custom fields in the library's order (name, key, type) and which built-in
  fields are hidden; both follow the library.
- One field in full: its choices, how many items have a value for it and for each
  choice, read again when fields change and when a command is refused.
- The key a name would be given, as it is typed.
- Commands: make a field (name, key, type, choices); rename it; change its key; change
  its type, with the first choice when it becomes a single choice; move it before
  another or last; delete it, either only if no item has a value or whatever has;
  add, rename, order and remove a choice; hide or show a built-in field. Each says
  why when it fails: no answer, not allowed, gone, which of the name, the key or a
  choice is taken or refused, or in use by how many items.
- The core leaves hidden fields out of the details, the orders and the suggestions.

### Library settings (M3)

Designed by `design-gnome-library-settings`, not built
([core.md](core.md#library-settings)). All of it is of the library being shown.

- Who the person is there: name, role, and whether they may administer, which the
  shell has already, and whether they are the library's owner, which it gains.
- Their devices: name, when last seen, which is this one and which is the computer
  that holds the library; commands to name this device and to remove another. The
  list follows the library.
- An add-a-device code for the library shown, kept ready while a screen watches, as
  sharing keeps one today, and whether one can be made (the library is shared).
- For an admin: the people (name, role, whether the owner, whether this person,
  whether they may see sensitive items), a person's devices, and
  the invites that are waiting (name, role, when each runs out, who made it); that an
  invite being shown was used, withdrawn or ran out; commands
  to rename the library, to rename a person, change their role, allow or stop
  sensitive items, remove them, remove a device of theirs, make an invite (answering
  with its link and when it runs out, and then who used it) and withdraw one. Each
  answers once the library has, or says why not: no answer, not allowed any more, a
  name that is taken or not valid, gone already, an invite used meanwhile, the
  library not shared.
- For an admin: how many problems there are, for the sign outside, which the shell
  holds; the list of them (what the job was doing, the item it was for and its title
  where the person may see it, when it failed, the library's error, whether it can
  be tried again); commands to try one again, dismiss one, and dismiss all.
- On the computer that holds the library, for an admin: the switch of sharing and the
  addresses, as built. On another device of an admin: the addresses alone.

### Libraries and pairing

- The paired libraries: name, the address in use and all that are kept, the user and
  device names there; which is active; switch; rename this device; forget, which also revokes this device's token
  when the library can be reached. On a desktop the bundled library is the first and
  needs no pairing. The list may hold no bundled library, as on a Windows app that only
  connects, and gain one later. It marks a library whose token this device no longer
  holds. The connection's state is known only for the library shown; the Windows app asks
  for the others' too
  ([windows-screens.md](windows-screens.md#what-this-adds-to-what-the-core-and-the-server-are-asked-for)),
  which is not built.
- Pairing (Android M2; Windows, and GNOME in M3, by link alone): take a scanned code or a link; **look at it without using it**,
  which asks the library (library name, user, role, whether it adds a user or a device,
  when it runs out; the addresses are in the code, the look says which answered, and
  which paired library pairing would replace, if any);
  pair with a device name. Looking and
  pairing each end well or as one of: used, expired, not a Hoard code, no answer, the
  app or the library too old; pairing also: device name taken or not valid. Whether the
  local-network permission is missing is the platform's to find out: it tells the core
  which addresses not to ask meanwhile, and the core says which were left out. The
  platform also says when the network changed, so the core chooses an address again
  ([core.md](core.md#addresses)).
- Sharing (GNOME M2, Windows): whether the bundled server's network listener is on, and where it
  can be reached, or why it could not be turned on; turn it on and off. While sharing
  is on and the screen is watching, an add-a-device code is kept ready (as a link; the
  app draws the QR) with the time it runs out; a new one replaces it when it is used or
  runs out, or when asked for. The screen learns which device used a code.

- Several libraries on a desktop (GNOME M3, designed, not built;
  [core.md](core.md#libraries-on-gnome)): the libraries are listed, and paired ones
  shown, before the library on this device has answered; a library whose token cannot
  be read is told from one whose token is gone, and from one that stopped accepting
  this device, which stays marked; forgetting needs no token and gives up the files
  still being added to that library; a link of the device's own library is known as
  that; and [the upload list](#the-upload-list-gnome-m2) counts each library's files
  by themselves.

- Moving in (M3, designed, not built; [core.md](core.md#moving-in)): add a file by
  its address, which is then a row of [the upload list](#the-upload-list-gnome-m2)
  like any other, with what it has received, its end and its stopping; for an admin
  on the library's computer, how large an export would be, start one into a folder
  with or without people and devices, its progress and end, stop it; look at an
  export, start its import, its progress and end, stop it; and that the library is
  importing, told to every screen.

## Findings that bear on this

Read on 2026-12-08, for libadwaita 1.10 (GNOME 51) and Compose Material 3 1.5. Each is a
fact a design slice starts from, not a decision. What the GNOME app's design
found beyond these is in [gnome-screens.md](gnome-screens.md#findings-this-rests-on).

**GNOME**

- libadwaita has `AdwSidebar` (1.9) for a flat sidebar with sections and drop targets;
  it has no tree rows. `AdwNavigationSplitView` collapses sidebar and content for
  narrow windows; `AdwOverlaySplitView` is the utility pane the HIG gives F9.
- The HIG puts the primary menu at the end of the sidebar's header: Preferences,
  Keyboard Shortcuts, About, and no Quit. It allows a search entry that is always
  visible where search is central, and asks the app to bind Ctrl+F and type-to-search
  itself.
- Selection mode is still the HIG's pattern for acting on many items: a header with
  Cancel and a count, and an action bar. It advises against double-click as the only
  way to open.
- The HIG prefers an undo toast to a confirmation, banners for a state that persists,
  toasts for events, and a spinner only for waits over a few seconds. It has no
  guidance for drag and drop, paste or background apps.
- `AdwDialog` (1.5) with Cancel at the start and the suggested action at the end is the
  form of an action dialog. `AdwShortcutsDialog` (1.8), `AdwSpinner` (1.6),
  `AdwToggleGroup` (1.7) exist.
- Files shows operations in progress at the foot of its sidebar, with a popover. Loupe
  and Showtime set the keys people expect in a viewer and a player; the tables above
  follow them, except that Left and Right seek in a video, so Page Up and Page Down
  step between items in every kind.

**Windows**

What the Windows app's design read, on 2026-12-23, is in
[windows-screens.md](windows-screens.md#findings-this-rests-on).

**Android**

- Verified App Links need a domain with an asset-links file the project controls, so
  they cannot point at a self-hosted server. A custom scheme is what can open the app
  from a link.
- `ACCESS_LOCAL_NETWORK` gates local addresses, the 100.64/10 range included by the
  documentation as read on 2026-12-07; a refusal looks like a timeout
  ([android.md](android.md#network)). The pages read on 2026-12-09 gave no list of
  ranges ([android-screens.md](android-screens.md#findings-this-rests-on)).
- Android 17 removes the opt-out from resizing on large screens. Edge-to-edge and
  predictive back are the norm for `targetSdk` 37.
- Background playback needs a `MediaSessionService` since the background-audio
  hardening. Media3's Compose UI module is not stable.
- Material 3: a navigation bar takes three to five destinations; the navigation drawer
  is being retired in favour of a rail on wide windows. `SearchBar` with its state
  holder is stable; `AppBarWithSearch` and `LoadingIndicator` are experimental. There
  is no official fast scroller or drag-to-select. Shared-element transitions are stable
  but do not pass through a dialog or a bottom sheet.
- Navigation 3 is stable and handles deep links.
- material.io could not be read directly on that date; the Material points above come
  from the Android developer documentation and release notes.

## Open

- Everything in the table of areas marked M3 or M4: those milestones' design slices.
