//! The window's sidebar: the places, and the library's top-level collections beside
//! them (docs/design/gnome-screens.md, The sidebar).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;
use hoard_core::shell::{self, ShellCollectionKind, ShellState};

use crate::navigation::Top;
use crate::strings;

/// A place the content can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    All,
    Inbox,
    Tags,
    Trash,
    Collection { id: i64, name: String },
}

impl Place {
    /// The place's name, the content header's title.
    pub fn title(&self) -> String {
        match self {
            Place::All => strings::place_all().to_owned(),
            Place::Inbox => strings::place_inbox().to_owned(),
            Place::Tags => strings::place_tags().to_owned(),
            Place::Trash => strings::place_trash().to_owned(),
            Place::Collection { name, .. } => name.clone(),
        }
    }

    /// The row of the places that this one is.
    pub fn top(&self) -> Top {
        match self {
            Place::All => Top::All,
            Place::Inbox => Top::Inbox,
            Place::Tags => Top::Tags,
            Place::Trash => Top::Trash,
            Place::Collection { id, .. } => Top::Collection(*id),
        }
    }
}

/// The core's place for the sidebar's, as the shell keeps it.
pub fn core_place(place: &Place) -> shell::Place {
    match place {
        Place::All => shell::Place::All,
        Place::Inbox => shell::Place::Inbox,
        Place::Tags => shell::Place::Tags,
        Place::Trash => shell::Place::Trash,
        Place::Collection { id, .. } => shell::Place::Collection { id: *id },
    }
}

/// The place to show for one the shell kept, and the sidebar's row to choose for it now:
/// a tag's is Tags; a collection's is left to `Sidebar::follow` once its path is read, and
/// the Trash's once the role gives its row; the collections' top level, which the app
/// never shows, gives All.
pub fn restore(place: shell::Place) -> (shell::Place, Option<Place>) {
    match place {
        shell::Place::Inbox => (place, Some(Place::Inbox)),
        shell::Place::Tags | shell::Place::Tag { .. } => (place, Some(Place::Tags)),
        shell::Place::Collection { .. } | shell::Place::Trash => (place, None),
        shell::Place::All | shell::Place::Collections => (shell::Place::All, Some(Place::All)),
    }
}

/// One top-level collection's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionRow {
    pub id: i64,
    pub name: String,
    pub icon: &'static str,
}

/// What the sidebar shows of the shell's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// The Inbox's count, only above zero.
    pub inbox_count: Option<u64>,
    /// Whether the role can see the Trash: its row ends the first section.
    pub trash: bool,
    /// The collections in the state's order; none while they are unread.
    pub collections: Vec<CollectionRow>,
    /// Whether the role can make a collection: the Collections heading has its plus.
    pub can_make: bool,
    /// The row "New Collection" that stands in the Collections section while the
    /// collections are read, there are none and the role can make one: without an item
    /// the section draws no heading, and so no plus (issue #142).
    pub placeholder: bool,
}

/// The rows `state` gives.
pub fn rows(state: &ShellState) -> Rows {
    let can_make = state.abilities.make_collection;
    Rows {
        can_make,
        trash: state.abilities.see_trash,
        placeholder: can_make && state.collections.as_ref().is_some_and(Vec::is_empty),
        inbox_count: state.inbox_count.filter(|count| *count > 0),
        collections: state
            .collections
            .iter()
            .flatten()
            .map(|collection| CollectionRow {
                id: collection.id,
                name: collection.name.clone(),
                icon: match collection.kind {
                    ShellCollectionKind::Smart => "folder-loupe-symbolic",
                    ShellCollectionKind::Regular | ShellCollectionKind::Other => {
                        "collection-symbolic"
                    }
                },
            })
            .collect(),
    }
}

/// The place of each item of the sidebar, by its index: the fixed places, the placeholder
/// (no place) when there is one, then the collections.
pub fn places(rows: &Rows) -> Vec<Option<Place>> {
    let mut places: Vec<Option<Place>> = FIXED.iter().cloned().map(Some).collect();
    places.extend(rows.trash.then_some(Some(Place::Trash)));
    places.extend(rows.placeholder.then_some(None));
    places.extend(rows.collections.iter().map(|row| {
        Some(Place::Collection {
            id: row.id,
            name: row.name.clone(),
        })
    }));
    places
}

/// The place that stays chosen when the rows change: the same place, a collection by its
/// id under its present name, or All when the collection is gone, as it is while the
/// collections are unread (after the active library changes), or when the Trash's row is.
pub fn keep(chosen: &Place, rows: &Rows) -> Place {
    if *chosen == Place::Trash && !rows.trash {
        return Place::All;
    }
    let Place::Collection { id, .. } = chosen else {
        return chosen.clone();
    };
    match rows.collections.iter().find(|row| row.id == *id) {
        Some(row) => Place::Collection {
            id: row.id,
            name: row.name.clone(),
        },
        None => Place::All,
    }
}

/// What the sidebar does to follow the content to a top.
#[derive(Debug, PartialEq, Eq)]
pub enum Follow {
    /// Select this row.
    Select(Place),
    /// A row not there yet, a collection's because the collections are unread or the
    /// Trash's because the role is: wait for it.
    Pending(Top),
    /// A collection not among those read: the row stays, and no wait is left over.
    Keep,
}

/// The row that follows `top`, over the collections `shown`, which are `read` or not,
/// with the Trash's row there if `trash`.
pub fn follow_row(top: Top, shown: &[CollectionRow], read: bool, trash: bool) -> Follow {
    match top {
        Top::All => Follow::Select(Place::All),
        Top::Inbox => Follow::Select(Place::Inbox),
        Top::Tags => Follow::Select(Place::Tags),
        Top::Trash if trash => Follow::Select(Place::Trash),
        Top::Trash => Follow::Pending(top),
        Top::Collection(id) => match shown.iter().find(|row| row.id == id) {
            Some(row) => Follow::Select(Place::Collection {
                id,
                name: row.name.clone(),
            }),
            None if read => Follow::Keep,
            None => Follow::Pending(top),
        },
    }
}

/// The place to choose for the row waited for, now that the sidebar is to show `rows`,
/// the collections `read` or not; none while it must still wait.
pub fn waited_for(top: Top, rows: &Rows, read: bool) -> Option<Place> {
    match top {
        // The name comes from the row that `keep` finds.
        Top::Collection(id) if read => Some(Place::Collection {
            id,
            name: String::new(),
        }),
        Top::Trash if rows.trash => Some(Place::Trash),
        _ => None,
    }
}

/// The place to choose and the row still waited for, now that the sidebar is to show
/// `rows`, from the place `chosen`, the row `waited` for and the collection `awaiting` its
/// listing, which is the third to come back. A row waited for is forgotten when the place
/// moves by itself, so that it does not take the content somewhere later.
pub fn settle(
    chosen: &Place,
    waited: Option<Top>,
    awaiting: Option<i64>,
    rows: &Rows,
    read: bool,
) -> (Place, Option<Top>, Option<i64>) {
    let found = waited.and_then(|top| waited_for(top, rows, read));
    let waited = waited.filter(|_| found.is_none());
    let wanted = found.unwrap_or_else(|| chosen.clone());
    if let Place::Collection { id, .. } = wanted
        && awaiting == Some(id)
        && !rows.collections.iter().any(|row| row.id == id)
    {
        return (wanted, waited, awaiting);
    }
    let kept = keep(&wanted, rows);
    let waited = waited.filter(|_| kept.top() == wanted.top());
    (kept, waited, None)
}

/// The sidebar's places before the collections, in order.
const FIXED: [Place; 3] = [Place::All, Place::Inbox, Place::Tags];

/// What is told when the chosen place changes.
type ChosenChanged = Box<dyn Fn(&Place, bool)>;

/// The sidebar widget and what it shows.
pub struct Sidebar {
    view: adw::ToolbarView,
    sidebar: adw::Sidebar,
    /// The first section, which the Trash's item ends while the role can see it.
    fixed: adw::SidebarSection,
    trash_item: adw::SidebarItem,
    collections: adw::SidebarSection,
    inbox_count: gtk::Label,
    /// The place of each item, by its index in the sidebar; none for the placeholder.
    places: RefCell<Vec<Option<Place>>>,
    chosen: RefCell<Place>,
    /// Whether the collections have been read.
    read: Cell<bool>,
    /// A collection just made and chosen before the state lists it: it stays chosen
    /// until it is listed.
    awaiting: Cell<Option<i64>>,
    /// A row to choose once it can be: a collection's once the collections are read,
    /// the Trash's once it is there.
    pending: RefCell<Option<Top>>,
    /// Whether the Trash's row is shown.
    trash: Cell<bool>,
    /// Whether the person has chosen a place: the place kept from the last run is then
    /// not restored.
    person_chose: Cell<bool>,
    /// The collections' rows as shown.
    shown: RefCell<Vec<CollectionRow>>,
    /// Whether the placeholder row is shown.
    placeholder: Cell<bool>,
    /// The plus in the Collections heading.
    plus: gtk::Button,
    menu_button: gtk::MenuButton,
    /// Told the place and whether the person chose it (otherwise `update` replaced it).
    chosen_changed: ChosenChanged,
}

impl Sidebar {
    /// Builds the sidebar with the main menu `menu`. `chosen_changed` is called with the
    /// place when the person chooses one (true), and when the chosen place changes under
    /// them (false).
    pub fn new(
        menu: &gio::MenuModel,
        chosen_changed: impl Fn(&Place, bool) + 'static,
    ) -> Rc<Sidebar> {
        let header = adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new(strings::app_name(), ""))
            .build();
        // F10 is the window's `main-menu` action, which works in a narrow window too.
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text(strings::main_menu())
            .menu_model(menu)
            .build();
        header.pack_end(&menu_button);

        let inbox_count = gtk::Label::builder()
            .css_classes(["dim-label"])
            .visible(false)
            .build();
        let first = adw::SidebarSection::new();
        first.append(item(strings::place_all(), "view-grid-symbolic"));
        first.append(
            adw::SidebarItem::builder()
                .title(strings::place_inbox())
                .icon_name("inbox-symbolic")
                .suffix(&inbox_count)
                .drag_motion_activate(false)
                .build(),
        );
        first.append(item(strings::place_tags(), "tag-symbolic"));
        let collections = adw::SidebarSection::new();
        collections.set_title(Some(strings::collections_heading()));
        // The heading's suffix (libadwaita 1.10) has no binding yet, so it is set by name.
        let plus = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text(strings::new_collection())
            .action_name("win.new-collection-top")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .visible(false)
            .build();
        if collections.find_property("suffix").is_some() {
            collections.set_property("suffix", &plus);
        } else {
            eprintln!(
                "hoard-gnome: this libadwaita has no section suffix, so no plus in the heading"
            );
        }

        let sidebar = adw::Sidebar::new();
        sidebar.append(first.clone());
        sidebar.append(collections.clone());
        sidebar.set_selected(0);

        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&sidebar));

        let this = Rc::new(Sidebar {
            view,
            sidebar: sidebar.clone(),
            fixed: first,
            trash_item: item(strings::place_trash(), "user-trash-symbolic"),
            collections,
            inbox_count,
            places: RefCell::new(FIXED.iter().cloned().map(Some).collect()),
            chosen: RefCell::new(Place::All),
            read: Cell::new(false),
            awaiting: Cell::new(None),
            pending: RefCell::new(None),
            trash: Cell::new(false),
            person_chose: Cell::new(false),
            shown: RefCell::new(Vec::new()),
            placeholder: Cell::new(false),
            plus,
            menu_button,
            chosen_changed: Box::new(chosen_changed),
        });
        let weak = Rc::downgrade(&this);
        sidebar.connect_activated(move |_, index| {
            let Some(this) = weak.upgrade() else { return };
            let place = this.places.borrow().get(index as usize).cloned();
            match place {
                Some(Some(place)) => this.choose(place),
                // The placeholder is no place: the dialog opens, and the row that was
                // chosen stays so.
                Some(None) => {
                    let chosen = this.chosen.borrow().clone();
                    this.select(&chosen);
                    let _ = this.sidebar.activate_action("win.new-collection-top", None);
                }
                None => {}
            }
        });
        this
    }

    /// Chooses `place` as the person does by activating its row: the content goes there.
    pub fn choose(&self, place: Place) {
        self.person_chose.set(true);
        self.pending.borrow_mut().take();
        self.awaiting.set(None);
        self.select(&place);
        if let Place::Collection { id, .. } = &place
            && !self.places.borrow().contains(&Some(place.clone()))
        {
            self.awaiting.set(Some(*id));
        }
        (self.chosen_changed)(&place, true);
    }

    /// The main menu's button.
    pub fn menu_button(&self) -> &gtk::MenuButton {
        &self.menu_button
    }

    pub fn widget(&self) -> &adw::ToolbarView {
        &self.view
    }

    /// Chooses the row of the place kept from the last run, without telling, unless the
    /// person has chosen one; none leaves the row to `follow`. Whether it was restored.
    pub fn restore(&self, row: Option<Place>) -> bool {
        if self.person_chose.get() {
            return false;
        }
        self.pending.borrow_mut().take();
        if let Some(place) = row {
            self.select(&place);
        }
        true
    }

    /// Selects `place`'s row, without telling.
    fn select(&self, place: &Place) {
        if let Some(index) = self
            .places
            .borrow()
            .iter()
            .position(|p| p.as_ref() == Some(place))
        {
            self.sidebar.set_selected(index as u32);
        }
        *self.chosen.borrow_mut() = place.clone();
    }

    /// Selects the row of `top` without telling the content, which is already there: a
    /// row not there yet waits as pending.
    pub fn follow(&self, top: Top) {
        let follow = follow_row(top, &self.shown.borrow(), self.read.get(), self.trash.get());
        match follow {
            Follow::Select(place) => {
                self.pending.borrow_mut().take();
                self.select(&place);
            }
            Follow::Pending(top) => *self.pending.borrow_mut() = Some(top),
            Follow::Keep => {
                self.pending.borrow_mut().take();
            }
        }
    }

    /// Shows what `state` gives, keeping the chosen place, or choosing the collection
    /// kept from the last run once the collections are read.
    pub fn update(&self, state: &ShellState) {
        let rows = rows(state);
        match rows.inbox_count {
            Some(count) => {
                self.inbox_count.set_label(&count.to_string());
                self.inbox_count.set_visible(true);
            }
            None => self.inbox_count.set_visible(false),
        }

        if state.collections.is_some() {
            self.read.set(true);
        }
        let before = self.chosen.borrow().clone();
        let (chosen, pending, awaiting) = settle(
            &before,
            *self.pending.borrow(),
            self.awaiting.get(),
            &rows,
            state.collections.is_some(),
        );
        *self.pending.borrow_mut() = pending;
        self.awaiting.set(awaiting);
        self.plus.set_visible(rows.can_make);
        if self.trash.replace(rows.trash) != rows.trash {
            if rows.trash {
                self.fixed.append(self.trash_item.clone());
            } else {
                self.fixed.remove(&self.trash_item);
            }
        }
        // Rebuilt only when the collections differ, so that a row keeps its focus and
        // tooltip while the Inbox's count changes.
        if *self.shown.borrow() != rows.collections || self.placeholder.get() != rows.placeholder {
            self.collections.remove_all();
            if rows.placeholder {
                self.collections
                    .append(item(strings::new_collection(), "list-add-symbolic"));
            }
            self.placeholder.set(rows.placeholder);
            for row in &rows.collections {
                self.collections.append(
                    adw::SidebarItem::builder()
                        .title(&row.name)
                        .icon_name(row.icon)
                        .tooltip(&row.name)
                        .drag_motion_activate(false)
                        .build(),
                );
            }
            *self.shown.borrow_mut() = rows.collections.clone();
        }
        let places = places(&rows);
        let index = places
            .iter()
            .position(|place| place.as_ref() == Some(&chosen));
        *self.places.borrow_mut() = places;
        if let Some(index) = index {
            self.sidebar.set_selected(index as u32);
        }
        *self.chosen.borrow_mut() = chosen.clone();
        if chosen != before {
            (self.chosen_changed)(&chosen, false);
        }
    }
}

/// A place's item.
fn item(title: &str, icon: &str) -> adw::SidebarItem {
    adw::SidebarItem::builder()
        .title(title)
        .icon_name(icon)
        .drag_motion_activate(false)
        .build()
}

#[cfg(test)]
mod tests {
    use hoard_core::shell::{Abilities, ShellCollection, ShellConnection, TrashEmptying};

    use super::*;

    fn state(inbox: Option<u64>, collections: Option<Vec<ShellCollection>>) -> ShellState {
        ShellState {
            library: Some("l".to_owned()),
            name: "Library".to_owned(),
            user_name: "me".to_owned(),
            server_version: None,
            role: None,
            abilities: Abilities {
                add: false,
                make_collection: false,
                see_trash: false,
                administer: false,
                edit: false,
                make_tags: false,
                triage: false,
                delete_for_good: false,
                manage_tags: false,
                arrange_collections: false,
            },
            sensitive_granted: false,
            shows_sensitive: false,
            inbox_count: inbox,
            collections,
            connection: ShellConnection::NoLibrary,
            emptying: TrashEmptying::No,
        }
    }

    fn collection(id: i64, name: &str, kind: ShellCollectionKind) -> ShellCollection {
        ShellCollection {
            id,
            name: name.to_owned(),
            kind,
        }
    }

    fn named(id: i64, name: &str) -> Place {
        Place::Collection {
            id,
            name: name.to_owned(),
        }
    }

    #[test]
    fn a_collection_unknown_once_the_collections_are_read_leaves_the_row() {
        let shown = vec![CollectionRow {
            id: 4,
            name: "Hands".to_owned(),
            icon: "collection-symbolic",
        }];
        assert_eq!(
            follow_row(Top::Collection(4), &shown, true, false),
            Follow::Select(named(4, "Hands"))
        );
        // Unread: wait for them.
        assert_eq!(
            follow_row(Top::Collection(9), &[], false, false),
            Follow::Pending(Top::Collection(9))
        );
        // Read, and not among them: nothing waits, so no row jumps later.
        assert_eq!(
            follow_row(Top::Collection(9), &shown, true, false),
            Follow::Keep
        );
        assert_eq!(
            follow_row(Top::Tags, &shown, true, false),
            Follow::Select(Place::Tags)
        );
    }

    #[test]
    fn the_inbox_count_shows_only_above_zero() {
        assert_eq!(rows(&state(None, None)).inbox_count, None);
        assert_eq!(rows(&state(Some(0), None)).inbox_count, None);
        assert_eq!(rows(&state(Some(3), None)).inbox_count, Some(3));
    }

    #[test]
    fn collections_come_in_order_with_their_kind_icon() {
        let rows = rows(&state(
            None,
            Some(vec![
                collection(7, "Trips", ShellCollectionKind::Regular),
                collection(2, "Recent", ShellCollectionKind::Smart),
                collection(9, "Odd", ShellCollectionKind::Other),
            ]),
        ));
        let seen: Vec<_> = rows
            .collections
            .iter()
            .map(|row| (row.id, row.name.as_str(), row.icon))
            .collect();
        assert_eq!(
            seen,
            [
                (7, "Trips", "collection-symbolic"),
                (2, "Recent", "folder-loupe-symbolic"),
                (9, "Odd", "collection-symbolic"),
            ]
        );
    }

    fn can_make(mut state: ShellState) -> ShellState {
        state.abilities.make_collection = true;
        state
    }

    #[test]
    fn the_plus_is_for_a_role_that_can_make_a_collection() {
        assert!(!rows(&state(None, Some(vec![]))).can_make);
        assert!(rows(&can_make(state(None, Some(vec![])))).can_make);
    }

    #[test]
    fn a_placeholder_stands_in_while_the_collections_read_are_none() {
        // Read and empty, for a role that can make one (#142).
        assert!(rows(&can_make(state(None, Some(vec![])))).placeholder);
        // Unread, so none is known to be missing.
        assert!(!rows(&can_make(state(None, None))).placeholder);
        // A role that cannot make one has nothing to open.
        assert!(!rows(&state(None, Some(vec![]))).placeholder);
        // It goes when the first collection exists.
        let first = vec![collection(7, "Trips", ShellCollectionKind::Regular)];
        assert!(!rows(&can_make(state(None, Some(first)))).placeholder);
    }

    #[test]
    fn the_items_places_follow_the_placeholder() {
        let none = rows(&can_make(state(None, Some(vec![]))));
        assert_eq!(
            places(&none),
            [
                Some(Place::All),
                Some(Place::Inbox),
                Some(Place::Tags),
                None
            ]
        );
        let some = rows(&can_make(state(
            None,
            Some(vec![collection(7, "Trips", ShellCollectionKind::Regular)]),
        )));
        // No placeholder: the first collection is the fourth item.
        assert_eq!(places(&some).len(), 4);
        assert_eq!(places(&some)[3], Some(named(7, "Trips")));
        // With none to show and none to make, only the fixed places.
        assert_eq!(places(&rows(&state(None, Some(vec![])))).len(), 3);
    }

    #[test]
    fn unread_collections_are_none() {
        let rows = rows(&state(Some(1), None));
        assert!(rows.collections.is_empty());
    }

    #[test]
    fn the_chosen_place_stays_when_the_collections_change() {
        let rows = rows(&state(
            None,
            Some(vec![
                collection(1, "Other", ShellCollectionKind::Regular),
                collection(7, "Trips 2026", ShellCollectionKind::Regular),
            ]),
        ));
        assert_eq!(keep(&Place::Inbox, &rows), Place::Inbox);
        assert_eq!(keep(&Place::Tags, &rows), Place::Tags);
        // A collection stays by its id, under the name it has now.
        assert_eq!(keep(&named(7, "Trips"), &rows), named(7, "Trips 2026"));
    }

    #[test]
    fn a_collection_that_is_gone_gives_all() {
        let gone = self::rows(&state(
            None,
            Some(vec![collection(1, "Other", ShellCollectionKind::Regular)]),
        ));
        assert_eq!(keep(&named(7, "Trips"), &gone), Place::All);
        let empty = self::rows(&state(None, Some(vec![])));
        assert_eq!(keep(&named(7, "Trips"), &empty), Place::All);
    }

    #[test]
    fn unread_collections_give_all_for_a_chosen_collection() {
        // After the active library changes, a collection of the old library, or one of
        // the new with the same id, is not the chosen place.
        let unread = rows(&state(None, None));
        assert_eq!(keep(&named(7, "Trips"), &unread), Place::All);
        assert_eq!(keep(&Place::Inbox, &unread), Place::Inbox);
    }

    #[test]
    fn the_core_keeps_the_sidebars_place_and_gives_it_back() {
        for place in [Place::All, Place::Inbox, Place::Tags] {
            let kept = core_place(&place);
            assert_eq!(restore(kept), (kept, Some(place)));
        }
        assert_eq!(
            core_place(&named(7, "Trips")),
            shell::Place::Collection { id: 7 }
        );
    }

    #[test]
    fn a_collection_is_restored_itself_and_its_row_follows_once_read() {
        let kept = shell::Place::Collection { id: 7 };
        assert_eq!(restore(kept), (kept, None));
    }

    #[test]
    fn a_tag_is_restored_itself_with_the_tags_row() {
        let kept = shell::Place::Tag { id: 3 };
        assert_eq!(restore(kept), (kept, Some(Place::Tags)));
    }

    #[test]
    fn a_place_the_app_never_shows_gives_all() {
        assert_eq!(
            restore(shell::Place::Collections),
            (shell::Place::All, Some(Place::All))
        );
    }

    fn triager(mut state: ShellState) -> ShellState {
        state.abilities.see_trash = true;
        state
    }

    #[test]
    fn the_trash_ends_the_first_section_for_someone_who_may_see_it() {
        let collections = vec![collection(7, "Trips", ShellCollectionKind::Regular)];
        let with = rows(&triager(state(None, Some(collections.clone()))));
        assert_eq!(
            places(&with),
            [
                Some(Place::All),
                Some(Place::Inbox),
                Some(Place::Tags),
                Some(Place::Trash),
                Some(named(7, "Trips")),
            ]
        );
        let without = rows(&state(None, Some(collections)));
        assert!(!places(&without).contains(&Some(Place::Trash)));
        assert_eq!(places(&without).len(), 4);
    }

    #[test]
    fn a_trash_whose_row_goes_gives_all() {
        assert_eq!(
            keep(&Place::Trash, &rows(&triager(state(None, None)))),
            Place::Trash
        );
        assert_eq!(keep(&Place::Trash, &rows(&state(None, None))), Place::All);
    }

    #[test]
    fn a_trash_is_restored_itself_and_its_row_follows_once_there() {
        assert_eq!(core_place(&Place::Trash), shell::Place::Trash);
        assert_eq!(restore(shell::Place::Trash), (shell::Place::Trash, None));
        assert_eq!(
            follow_row(Top::Trash, &[], false, false),
            Follow::Pending(Top::Trash)
        );
        assert_eq!(
            follow_row(Top::Trash, &[], false, true),
            Follow::Select(Place::Trash)
        );
    }

    #[test]
    fn a_trash_waited_for_is_chosen_once_and_not_again_after_the_role_goes() {
        let without = rows(&state(None, None));
        let with = rows(&triager(state(None, None)));
        let step = |chosen: &Place, waited, rows: &Rows| {
            let (chosen, waited, _) = settle(chosen, waited, None, rows, false);
            (chosen, waited)
        };
        // The role is not read yet.
        let unread = step(&Place::All, Some(Top::Trash), &without);
        assert_eq!(unread, (Place::All, Some(Top::Trash)));
        let read = step(&unread.0, unread.1, &with);
        assert_eq!(read, (Place::Trash, None));
        let lost = step(&read.0, read.1, &without);
        assert_eq!(lost, (Place::All, None));
        assert_eq!(step(&lost.0, lost.1, &with), (Place::All, None));
    }

    #[test]
    fn a_row_waited_for_is_forgotten_when_the_chosen_place_moves_by_itself() {
        let gone = rows(&state(None, Some(vec![])));
        assert_eq!(
            settle(&named(7, "Trips"), Some(Top::Trash), None, &gone, true),
            (Place::All, None, None)
        );
        // A rename moves nothing.
        let renamed = rows(&state(
            None,
            Some(vec![collection(7, "Trips 2", ShellCollectionKind::Regular)]),
        ));
        assert_eq!(
            settle(&named(7, "Trips"), Some(Top::Trash), None, &renamed, true),
            (named(7, "Trips 2"), Some(Top::Trash), None)
        );
        // One just made, not listed yet, stays and is still awaited.
        assert_eq!(
            settle(&named(9, "New"), None, Some(9), &gone, true),
            (named(9, "New"), None, Some(9))
        );
    }

    #[test]
    fn what_is_waited_for_is_chosen_once_its_row_can_be() {
        let without = rows(&state(None, None));
        let with = rows(&triager(state(None, None)));
        assert_eq!(waited_for(Top::Trash, &without, false), None);
        assert_eq!(waited_for(Top::Trash, &with, false), Some(Place::Trash));
        assert_eq!(waited_for(Top::Collection(7), &with, false), None);
        assert_eq!(
            waited_for(Top::Collection(7), &without, true),
            Some(named(7, ""))
        );
    }

    #[test]
    fn each_row_is_its_own_top() {
        assert_eq!(Place::All.top(), Top::All);
        assert_eq!(Place::Inbox.top(), Top::Inbox);
        assert_eq!(Place::Tags.top(), Top::Tags);
        assert_eq!(Place::Trash.top(), Top::Trash);
        assert_eq!(named(7, "Trips").top(), Top::Collection(7));
    }

    #[test]
    fn each_place_is_titled_by_its_name() {
        assert_eq!(Place::All.title(), "All");
        assert_eq!(Place::Inbox.title(), "Inbox");
        assert_eq!(Place::Tags.title(), "Tags");
        assert_eq!(Place::Trash.title(), "Trash");
        assert_eq!(named(1, "Trips").title(), "Trips");
    }
}
