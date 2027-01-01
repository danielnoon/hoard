# Slice: vm-tag-commands

- Track: core-tags, milestone M3
- Design areas: [core.md, Tags](../design/core.md#tags), [interaction.md, Tags (M3)](../design/interaction.md#tags-m3)
- Issues taken: none
- Model: medium; hardest decision left: none in the design, each command follows `shell/collections.rs`

## Goal

An app can read one tag, and make, edit, move, merge and delete tags through the core,
take a move back, and say exactly why the library refused.

## Acceptance checks

Each test is against a real `hoard-server`, in `crates/hoard-core/tests/tag_commands.rs`,
unless it says otherwise.

- [x] `tag` answers the name, other names, path, `own_items` (without those of a tag
  beneath), `in_use` (true for a trashed item alone, with `own_items` 0) and `children`;
  `Gone` for no tag.
- [x] `make_tag` makes a tag at the top level and inside another, with its name trimmed, and
  answers its ID; inside a tag that is no more it is `Gone`.
- [x] `edit_tag` changes the name and the other names in one request, all or none; giving the
  tag one of its other names as its name, and its old name as another, swaps them. With
  nothing to change nothing is sent.
- [x] A name that is blank or holds a control character, as a name or another name, is
  `InvalidName` with nothing sent; one of 129 characters is `InvalidName { TooLong }` from
  the library's refusal; "a/b" is a good name; a name of U+200B alone is `Refused`, inside
  another tag too.
- [x] `NameTaken` says the name refused, as sent, and who has it: by its name (`alias` none)
  and by another name, with the path; from `make_tag`, and from `edit_tag` for the name and
  for an added name.
- [x] `move_tags` moves several under a tag and to the top level; `undo_move_tags` puts each
  back under the parent it had. Of a move that changed nothing it sends nothing. The undo of
  a tag whose old parent is deleted is `Gone` and changes nothing. The undo goes to the
  library the move was made in, though another is shown.
- [x] A move of a tag beneath itself is `Refused`; to or of a tag that is no more, `Gone`.
- [x] `merge_tags` leaves the items of the merged tags carrying the other, and their names as
  its other names; into a tag beneath one of them is `Refused`, into no tag `Gone`.
- [x] `delete_tags` with `only_unused` deletes unused tags; with one in use it deletes none
  and is `InUse` with `items`, `more` and `children` as the library counts them; without it
  it deletes them. A tag that is no more is passed over.
- [x] More than 100,000 tags to move, merge or delete is `TooMany` with nothing sent.
- [x] An editor's move is `NotAllowed`; with no library each is `NoLibrary`; a request that
  gets no answer is `NoAnswer`.
- [x] The commands wait their turn with the library's others: an edit that is out holds back a
  deletion taken after it.
- [x] After a move, a list of tags held (`tag_list`) shows it with no `reload`.
- [x] `ClientError::Refused` carries `taken_by` with `refused`, and `in_use`: unit test of
  `refusal` in `api/tests.rs`.
- [x] The developer client has a command for each: `tag`, `tag-make`, `tag-change`,
  `tags-move`, `tags-merge` and `tags-delete`, built by `manage-tags`, `merge-tags` and the
  slices before; nothing to build, shown by `--help`.

## Out of scope

- Dialogs, questions, toasts, the offer to merge: `gnome-tag-actions`.
- A server code that tells a refused name from a refused parent: issue #413.
- Any change to the server or to `hoard-api`.
- Showing anything before the library answers: lists and grids follow its notices.

## Plan

1. **The client's refusal** (`crates/hoard-core/src/api/mod.rs`): `ClientError::Refused`
   gains `tag: Option<Box<TagRefusal>>`, for `name_taken` of a tag and `tags_in_use`:

   ```rust
   pub enum TagRefusal {
       /// `refused` is the name or alias refused, as the request gave it.
       Taken { by: TakenBy, refused: String },
       InUse(TagsInUse),
   }
   ```

   Made in `refusal` from `ApiError`'s `taken_by` with `refused`, and `in_use`. Boxed, to
   keep the error small. `None` in every other literal (`hoard-dev/src/main.rs` two,
   `grid/records.rs`, `uploads/tests.rs`, `route.rs`, `states.rs`, `api/tests.rs`).
2. **The commands**, a new module `crates/hoard-core/src/shell/tags.rs`, on the pattern of
   `shell/collections.rs`, `in_turn` included (made generic or repeated, whichever is less):

   ```rust
   #[derive(uniffi::Record)] pub struct TagInfo {
       pub id: i64, pub name: String, pub aliases: Vec<String>, pub path: Vec<PathStep>,
       pub own_items: u64, pub in_use: bool, pub children: u64,
   }
   #[derive(uniffi::Record)] pub struct TagHolder {
       pub tag: i64, pub name: String, pub alias: Option<String>, pub path: Vec<PathStep>,
   }
   #[derive(uniffi::Object)] pub struct MovedTags { library, client, was: Vec<TagPlace> }
   #[derive(uniffi::Error)] pub enum TagError {
       NoLibrary, NoAnswer { detail: String }, NotAllowed,
       InvalidName { problem: NameProblem },
       NameTaken { refused: String, by: TagHolder },
       Gone, Refused { detail: String }, TooMany,
       InUse { items: u64, more: bool, children: u64 },
       Failed { detail: String },
   }
   #[uniffi::export] impl ShellModel {
       pub async fn tag(&self, id: i64) -> Result<TagInfo, TagError>;
       pub async fn make_tag(&self, name: String, parent: Option<i64>) -> Result<i64, TagError>;
       pub async fn edit_tag(&self, id: i64, name: Option<String>, add_aliases: Vec<String>,
           remove_aliases: Vec<String>) -> Result<(), TagError>;
       pub async fn move_tags(&self, tags: Vec<i64>, into: Option<i64>)
           -> Result<Arc<MovedTags>, TagError>;
       pub async fn undo_move_tags(&self, moved: Arc<MovedTags>) -> Result<(), TagError>;
       pub async fn merge_tags(&self, tags: Vec<i64>, into: i64) -> Result<(), TagError>;
       pub async fn delete_tags(&self, tags: Vec<i64>, only_unused: bool)
           -> Result<(), TagError>;
   }
   ```

   `TagHolder` is the design's `TakenBy`, renamed so as not to share `hoard_api`'s name.
   The `detail`s are as `CollectionError` has them.
3. **Names** are checked before anything is sent by `viewer`'s `check_tag_name` (a slash is
   allowed), its `ValueProblem` turned into `NameProblem`; names and added names are sent
   trimmed, so `refused` is the trimmed text. Removed names are sent as given.
4. **A 400.** For `edit_tag`: `InvalidName { TooLong }` when a name or added name sent is over
   128 characters, else `Refused`. For `make_tag` with a parent, the parent is read first:
   `Gone` when the library says 404 of it; then as `edit_tag`. For the others `Refused`. A
   404 is `Gone`, a 403 `NotAllowed`. `name_taken` with no `taken_by`, and `tags_in_use`
   with no `in_use`, which no library of this version answers, are `Failed`.
5. **Tests** first, `tests/tag_commands.rs`, on `support::{Harness, Counting}`, after
   `tests/collections.rs`; a test that counts requests waits for the connection first where a
   list is open.
6. **Documents**: core.md's Tags: **A tag's commands** and the status line as built, the
   developer client's line with the commands' true names; core.md's text on
   `ClientError::Refused` if it lists the fields; interaction.md's Tags (M3) status line.

## Decisions made here

None.

## State

Built, 2027-01-01: every step done, every check passing locally. Beyond the plan's list,
`ClientError::Refused` literals in `shell/filing.rs`, `upload_queue/records.rs` and
`upload_queue/wait.rs` tests took `tag: None`.

Checked by the orchestrator at b87358e9 (`finish-slice`): step 1, the 14 tests of
`tag_commands`, the unit test and `hoard-dev --help` all show their checks; step 3, every
changed file is the plan's or one of the three above; step 4, core.md and interaction.md
compared with the code and match. Step 5, one
review, no defect: (1) `TooLong` is judged on the text as sent, not in NFC: issue #413, as
for collections; (2) a failed read of the parent after a 400 keeps the library's refusal:
now said in core.md; (3) a refusal without its details had no test: added in `tags.rs`.
Open: step 2, CI on the head with these.

## Next step

Read CI, close.
