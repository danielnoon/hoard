//! A tag read, made, edited, moved, merged and deleted, against a real `hoard-server`.

use std::sync::{Arc, Mutex};
use std::task::Poll;

use hoard_api::{
    InviteRequest, ItemId, ItemStateChange, ItemTagsChange, NewTag, Role, Tag, TagChange,
    TagChoice, TagId,
};
use hoard_core::api::ApiClient;
use hoard_core::grid::PathStep;
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{
    NameProblem, ShellModel, TagError, TagHolder, TagInfo, TagListListener, TagListState,
};
use tokio::sync::watch;

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

const TAGS: &str = "/api/tags";

struct Desktop {
    core: Arc<HoardCore>,
    bodies: Arc<Mutex<Vec<String>>>,
    gate: Arc<GatedClient>,
    fail_once: Arc<Mutex<Option<String>>>,
    _dir: Scratch,
}

/// A core with `harness` as its bundled library, or with none.
async fn core_of(harness: &Harness, bundled: bool) -> Desktop {
    let dir = Scratch::new();
    let tap = Counting::new(&harness.socket);
    let (bodies, gate) = (tap.bodies.clone(), tap.gate.clone());
    let fail_once = tap.fail_once.clone();
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            bundled.then(|| Arc::new(tap) as _),
            None,
        )
        .expect("a core starts")
    });
    Desktop {
        core: core.await.unwrap(),
        bodies,
        gate,
        fail_once,
        _dir: dir,
    }
}

async fn desktop(harness: &Harness) -> Desktop {
    core_of(harness, true).await
}

impl Desktop {
    fn shell(&self) -> Arc<ShellModel> {
        self.core.shell()
    }

    /// How many requests had a body: those that change anything.
    fn changes_sent(&self) -> usize {
        self.bodies.lock().unwrap().len()
    }

    /// Whatever was to be sent by now was: a request made now is answered.
    async fn settled(&self) {
        self.core.active_client().unwrap().me().await.unwrap();
    }
}

async fn make(owner: &ApiClient, name: &str, parent: Option<TagId>) -> TagId {
    let new = NewTag {
        name: name.into(),
        parent,
    };
    owner.make_tag(new).await.unwrap().id
}

async fn alias(owner: &ApiClient, id: TagId, aliases: &[&str]) {
    let change = TagChange {
        add_aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        ..TagChange::default()
    };
    owner.change_tag(id, change).await.unwrap();
}

async fn read(owner: &ApiClient, id: TagId) -> Tag {
    owner.tag(id).await.unwrap()
}

/// The parent each of `ids` has.
async fn parents(owner: &ApiClient, ids: &[TagId]) -> Vec<Option<TagId>> {
    let mut parents = Vec::new();
    for id in ids {
        parents.push(read(owner, *id).await.parent);
    }
    parents
}

async fn tagged(harness: &Harness, tags: &[TagId]) -> ItemId {
    let item = harness.add_item().await;
    let change = ItemTagsChange {
        add: tags.iter().map(|tag| TagChoice::Id(*tag)).collect(),
        remove: vec![],
    };
    harness
        .owner()
        .change_item_tags(item, change)
        .await
        .unwrap();
    item
}

async fn trash(owner: &ApiClient, item: ItemId) {
    let change = ItemStateChange {
        trashed: Some(true),
        ..ItemStateChange::default()
    };
    owner.change_item(item, change).await.unwrap();
}

fn raw(ids: &[TagId]) -> Vec<i64> {
    ids.iter().map(|id| id.0).collect()
}

fn step(id: TagId, name: &str) -> PathStep {
    PathStep {
        id: id.0,
        name: name.into(),
    }
}

fn refused<T: std::fmt::Debug>(result: Result<T, TagError>) {
    assert!(
        matches!(result, Err(TagError::Refused { .. })),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_tag_is_read_with_its_path_and_what_carries_it() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let animals = make(&owner, "Animals", None).await;
    let cats = make(&owner, "Cats", Some(animals)).await;
    alias(&owner, cats, &["felines", "Chats"]).await;
    let tabby = make(&owner, "Tabby", Some(cats)).await;
    make(&owner, "Manx", Some(cats)).await;
    tagged(&harness, &[cats]).await;
    tagged(&harness, &[tabby]).await;
    let binned = make(&owner, "Binned", None).await;
    trash(&owner, tagged(&harness, &[binned]).await).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    assert_eq!(
        shell.tag(cats.0).await,
        Ok(TagInfo {
            id: cats.0,
            name: "Cats".into(),
            aliases: vec!["Chats".into(), "felines".into()],
            path: vec![step(animals, "Animals")],
            own_items: 1,
            in_use: true,
            children: 2,
        })
    );
    let read = shell.tag(binned.0).await.unwrap();
    assert_eq!(
        (read.own_items, read.in_use, read.children, read.path.len()),
        (0, true, 0, 0)
    );
    assert!(!shell.tag(animals.0).await.unwrap().in_use);

    owner.delete_tag(binned).await.unwrap();
    assert_eq!(shell.tag(binned.0).await, Err(TagError::Gone));
    harness.stop().await;
}

#[tokio::test]
async fn a_tag_is_made_at_the_top_level_and_inside_another() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    let animals = TagId(shell.make_tag(" Animals ".into(), None).await.unwrap());
    let cats = shell.make_tag("Cats\u{a0}".into(), Some(animals.0)).await;
    let cats = TagId(cats.unwrap());
    for (id, name, parent) in [(animals, "Animals", None), (cats, "Cats", Some(animals))] {
        let made = read(&owner, id).await;
        assert_eq!((made.name.as_str(), made.parent), (name, parent));
    }

    owner.delete_tag(cats).await.unwrap();
    let gone = shell.make_tag("Tabby".into(), Some(cats.0)).await;
    assert_eq!(gone, Err(TagError::Gone));
    harness.stop().await;
}

#[tokio::test]
async fn an_edit_changes_the_name_and_the_other_names_together() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let cats = make(&owner, "Cats", None).await;
    alias(&owner, cats, &["Felines", "Moggies"]).await;
    make(&owner, "Dogs", None).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let names = async || {
        let tag = read(&owner, cats).await;
        (tag.name, tag.aliases)
    };
    let owned = |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).into()).collect() };

    // Its other name for its name, and its old name as another, in one request.
    let sent = desktop.changes_sent();
    let swapped = shell.edit_tag(
        cats.0,
        Some(" Felines ".into()),
        owned(&["Cats"]),
        owned(&["Moggies"]),
    );
    swapped.await.unwrap();
    assert_eq!(desktop.changes_sent(), sent + 1);
    assert_eq!(names().await, ("Felines".into(), owned(&["Cats"])));

    // All or none.
    let taken = shell.edit_tag(cats.0, Some("Pets".into()), owned(&["Dogs"]), vec![]);
    assert!(matches!(taken.await, Err(TagError::NameTaken { .. })));
    assert_eq!(names().await, ("Felines".into(), owned(&["Cats"])));

    let sent = desktop.changes_sent();
    let nothing = shell.edit_tag(cats.0, None, vec![], vec![]).await;
    assert_eq!(nothing, Ok(()));
    assert_eq!(desktop.changes_sent(), sent, "nothing is sent");

    owner.delete_tag(cats).await.unwrap();
    let gone = shell.edit_tag(cats.0, Some("Pets".into()), vec![], vec![]);
    assert_eq!(gone.await, Err(TagError::Gone));
    harness.stop().await;
}

#[tokio::test]
async fn a_name_that_will_not_do_says_why() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let cats = make(&owner, "Cats", None).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    let sent = desktop.changes_sent();
    for (name, problem) in [
        ("  ", NameProblem::Empty),
        ("a\nb", NameProblem::ControlCharacter),
    ] {
        let invalid = Err(TagError::InvalidName { problem });
        let made = shell.make_tag(name.into(), None).await;
        assert_eq!(made.map(drop), invalid);
        let renamed = shell.edit_tag(cats.0, Some(name.into()), vec![], vec![]);
        assert_eq!(renamed.await, invalid);
        let added = shell.edit_tag(cats.0, None, vec!["ok".into(), name.into()], vec![]);
        assert_eq!(added.await, invalid);
    }
    assert_eq!(desktop.changes_sent(), sent, "nothing is sent");

    let long = "x".repeat(129);
    let too_long = Err(TagError::InvalidName {
        problem: NameProblem::TooLong,
    });
    for parent in [None, Some(cats.0)] {
        let made = shell.make_tag(long.clone(), parent).await;
        assert_eq!(made.map(drop), too_long);
        refused(shell.make_tag("\u{200B}".into(), parent).await);
    }
    let renamed = shell.edit_tag(cats.0, Some(long.clone()), vec![], vec![]);
    assert_eq!(renamed.await, too_long);
    let added = shell.edit_tag(cats.0, None, vec![long], vec![]);
    assert_eq!(added.await, too_long);
    refused(
        shell
            .edit_tag(cats.0, Some("\u{200B}".into()), vec![], vec![])
            .await,
    );

    let slash = shell.make_tag("a/b".into(), None).await.unwrap();
    assert_eq!(read(&owner, TagId(slash)).await.name, "a/b");
    harness.stop().await;
}

#[tokio::test]
async fn a_taken_name_says_which_tag_has_it() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let animals = make(&owner, "Animals", None).await;
    let cats = make(&owner, "Cats", Some(animals)).await;
    alias(&owner, cats, &["Felines"]).await;
    let dogs = make(&owner, "Dogs", None).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let taken = |refused: &str, alias: Option<&str>| {
        Err::<(), _>(TagError::NameTaken {
            refused: refused.into(),
            by: TagHolder {
                tag: cats.0,
                name: "Cats".into(),
                alias: alias.map(str::to_owned),
                path: vec![step(animals, "Animals")],
            },
        })
    };

    let made = shell.make_tag(" cats ".into(), None).await;
    assert_eq!(made.map(drop), taken("cats", None));
    let made = shell.make_tag("FELINES".into(), Some(dogs.0)).await;
    assert_eq!(made.map(drop), taken("FELINES", Some("Felines")));
    let renamed = shell.edit_tag(dogs.0, Some("felines ".into()), vec![], vec![]);
    assert_eq!(renamed.await, taken("felines", Some("Felines")));
    let added = shell.edit_tag(dogs.0, None, vec!["Hounds".into(), " Cats".into()], vec![]);
    assert_eq!(added.await, taken("Cats", None));
    harness.stop().await;
}

#[tokio::test]
async fn a_move_is_undone_to_the_parents_there_were() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;
    let feet = make(&owner, "Feet", None).await;
    let left = make(&owner, "Left", Some(hands)).await;
    let right = make(&owner, "Right", Some(feet)).await;
    let all = [hands, feet, left, right];
    let before = parents(&owner, &all).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    for into in [Some(feet), None] {
        let moved = shell.move_tags(raw(&[left, right]), into.map(|id| id.0));
        let moved = moved.await.unwrap();
        assert_eq!(parents(&owner, &[left, right]).await, [into, into]);
        shell.undo_move_tags(moved).await.unwrap();
        assert_eq!(parents(&owner, &all).await, before);
    }

    // One that changed nothing.
    let moved = shell.move_tags(raw(&[left]), Some(hands.0)).await.unwrap();
    let sent = desktop.changes_sent();
    shell.undo_move_tags(moved).await.unwrap();
    assert_eq!(desktop.changes_sent(), sent, "nothing is sent");

    // An old parent is deleted.
    let moved = shell.move_tags(raw(&[left, right]), None).await.unwrap();
    owner.delete_tag(feet).await.unwrap();
    assert_eq!(shell.undo_move_tags(moved).await, Err(TagError::Gone));
    assert_eq!(parents(&owner, &[left, right]).await, [None, None]);
    harness.stop().await;
}

#[tokio::test]
async fn a_move_is_undone_in_the_library_it_was_made_in() {
    let first = Harness::local_only(0).await;
    let second = Harness::start().await;
    let (one, two) = (first.owner(), second.owner());
    let hands = make(&one, "Hands", None).await;
    let feet = make(&one, "Feet", None).await;
    // The same IDs, which an undo sent here would move.
    let arms = make(&two, "Arms", None).await;
    let legs = make(&two, "Legs", None).await;
    assert_eq!((arms, legs), (hands, feet));
    let desktop = desktop(&first).await;
    let shell = desktop.shell();
    let moved = shell.move_tags(raw(&[hands]), Some(feet.0)).await.unwrap();

    let link = two.device_code().await.unwrap().link;
    desktop.core.pair(link, "Phone".into()).await.unwrap();
    let change = TagChange {
        parent: Some(Some(legs)),
        ..TagChange::default()
    };
    two.change_tag(arms, change).await.unwrap();
    shell.undo_move_tags(moved).await.unwrap();
    assert_eq!(parents(&one, &[hands]).await, [None]);
    assert_eq!(parents(&two, &[arms]).await, [Some(legs)]);
    first.stop().await;
    second.stop().await;
}

#[tokio::test]
async fn a_move_that_cannot_be_made_says_why() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;
    let left = make(&owner, "Left", Some(hands)).await;
    let gone = make(&owner, "Gone", None).await;
    owner.delete_tag(gone).await.unwrap();
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    for into in [hands, left] {
        refused(shell.move_tags(raw(&[hands]), Some(into.0)).await.map(drop));
    }
    for (moved, into) in [([left], Some(gone)), ([gone], Some(hands))] {
        let done = shell.move_tags(raw(&moved), into.map(|id| id.0)).await;
        assert_eq!(done.err(), Some(TagError::Gone));
    }
    assert_eq!(parents(&owner, &[hands, left]).await, [None, Some(hands)]);
    harness.stop().await;
}

#[tokio::test]
async fn merged_tags_leave_their_items_and_names_to_the_other() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let cats = make(&owner, "Cats", None).await;
    let felines = make(&owner, "Felines", None).await;
    alias(&owner, felines, &["Felids"]).await;
    let moggies = make(&owner, "Moggies", None).await;
    let tabby = make(&owner, "Tabby", Some(moggies)).await;
    let one = tagged(&harness, &[felines]).await;
    let two = tagged(&harness, &[moggies, cats]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    refused(shell.merge_tags(raw(&[moggies]), tabby.0).await);
    let gone = shell.merge_tags(raw(&[felines]), 9999).await;
    assert_eq!(gone, Err(TagError::Gone));
    assert_eq!(read(&owner, felines).await.name, "Felines");

    shell
        .merge_tags(raw(&[felines, moggies]), cats.0)
        .await
        .unwrap();
    for item in [one, two] {
        let tags = owner.item(item).await.unwrap().tags;
        assert_eq!(tags.iter().map(|tag| tag.id).collect::<Vec<_>>(), [cats]);
    }
    assert_eq!(
        read(&owner, cats).await.aliases,
        ["Felids", "Felines", "Moggies"]
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_deletion_of_unused_tags_says_what_uses_one() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let used = make(&owner, "Used", None).await;
    let inside = make(&owner, "Inside", Some(used)).await;
    let spare = make(&owner, "Spare", None).await;
    let other = make(&owner, "Other", None).await;
    tagged(&harness, &[used]).await;
    trash(&owner, tagged(&harness, &[used]).await).await;
    let gone = make(&owner, "Gone", None).await;
    owner.delete_tag(gone).await.unwrap();
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    shell.delete_tags(raw(&[gone, other]), true).await.unwrap();
    assert!(owner.tag(other).await.is_err());

    let in_use = shell.delete_tags(raw(&[used, spare]), true).await;
    assert_eq!(
        in_use,
        Err(TagError::InUse {
            items: 1,
            more: true,
            children: 1
        })
    );
    for kept in [used, spare] {
        owner.tag(kept).await.unwrap();
    }

    shell
        .delete_tags(raw(&[used, gone, spare]), false)
        .await
        .unwrap();
    for deleted in [used, spare] {
        assert!(owner.tag(deleted).await.is_err());
    }
    assert_eq!(parents(&owner, &[inside]).await, [None]);
    harness.stop().await;
}

#[tokio::test]
async fn more_tags_than_a_request_names_are_not_sent() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let many: Vec<i64> = (1..=100_001).collect();

    let moved = shell.move_tags(many.clone(), None).await;
    assert_eq!(moved.err(), Some(TagError::TooMany));
    let merged = shell.merge_tags(many.clone(), 1).await;
    assert_eq!(merged, Err(TagError::TooMany));
    let deleted = shell.delete_tags(many, false).await;
    assert_eq!(deleted, Err(TagError::TooMany));
    assert_eq!(desktop.changes_sent(), 0);
    harness.stop().await;
}

#[tokio::test]
async fn a_command_says_why_the_library_was_not_changed() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;

    let none = core_of(&harness, false).await;
    let shell = none.shell();
    let no_library = Some(TagError::NoLibrary);
    assert_eq!(shell.tag(hands.0).await.err(), no_library);
    assert_eq!(shell.make_tag("a".into(), None).await.err(), no_library);
    let edited = shell.edit_tag(hands.0, Some("a".into()), vec![], vec![]);
    assert_eq!(edited.await.err(), no_library);
    assert_eq!(shell.move_tags(vec![hands.0], None).await.err(), no_library);
    assert_eq!(shell.merge_tags(vec![], hands.0).await.err(), no_library);
    assert_eq!(
        shell.delete_tags(vec![hands.0], false).await.err(),
        no_library
    );

    let invited = InviteRequest {
        name: "Ada".into(),
        role: Role::Editor,
    };
    let link = owner.invite(invited).await.unwrap().link;
    none.core.pair(link, "Phone".into()).await.unwrap();
    let moved = shell.move_tags(vec![hands.0], None).await;
    assert_eq!(moved.err(), Some(TagError::NotAllowed));

    let desktop = desktop(&harness).await;
    *desktop.fail_once.lock().unwrap() = Some(format!("PATCH {TAGS}"));
    let lost = desktop.shell().move_tags(vec![hands.0], None).await;
    assert!(
        matches!(lost, Err(TagError::NoAnswer { .. })),
        "{:?}",
        lost.err()
    );
    harness.stop().await;
}

#[tokio::test]
async fn commands_wait_their_turn() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let path = format!("{TAGS}/{}", hands.0);
    let held = desktop.gate.hold(HttpMethod::Patch, &path, At::Send);

    let editing = {
        let shell = shell.clone();
        taken(async move {
            shell
                .edit_tag(hands.0, Some("Feet".into()), vec![], vec![])
                .await
        })
        .await
    };
    let deleting = {
        let shell = shell.clone();
        taken(async move { shell.delete_tags(vec![hands.0], false).await }).await
    };
    held.reached(1).await;
    desktop.settled().await;
    assert_eq!(desktop.changes_sent(), 1, "the deletion waits its turn");
    held.open();
    assert_eq!(editing.await, Ok(()));
    assert_eq!(deleting.await, Ok(()));
    assert!(owner.tag(hands).await.is_err());
    harness.stop().await;
}

type Waiting<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// Polls `command` once, which takes its turn, and answers the rest of it.
async fn taken<T: Send + 'static>(command: impl Future<Output = T> + Send + 'static) -> Waiting<T> {
    let mut command: Waiting<T> = Box::pin(command);
    std::future::poll_fn(|context| {
        let first = command.as_mut().poll(context);
        assert!(first.is_pending(), "it waits");
        Poll::Ready(())
    })
    .await;
    command
}

/// Counts what a list tells, to wait on.
struct Told(watch::Sender<usize>);

impl TagListListener for Told {
    fn on_change(&self, _: TagListState) -> Result<(), ListenerError> {
        self.0.send_modify(|calls| *calls += 1);
        Ok(())
    }
}

#[tokio::test]
async fn a_list_held_shows_a_move_with_no_reload() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;
    let feet = make(&owner, "Feet", None).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let told = Arc::new(Told(watch::channel(0).0));
    let mut calls = told.0.subscribe();
    let list = shell.tag_list(None, told.clone()).unwrap();
    let mut named = async |names: &[&str]| {
        while !list.rows().iter().map(|row| &row.name).eq(names) {
            let called = tokio::time::timeout(HANG, calls.changed()).await;
            assert!(called.is_ok(), "never: the rows {names:?}");
        }
    };
    named(&["Feet", "Hands"]).await;

    shell.move_tags(vec![feet.0], Some(hands.0)).await.unwrap();
    named(&["Hands"]).await;
    harness.stop().await;
}
