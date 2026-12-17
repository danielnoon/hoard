//! Add With Options: a dialog that gathers files and folders by the choosers, a drop and a
//! paste, takes tags and regular collections, and adds with them (docs/design/
//! gnome-screens.md, Add With Options).
//!
//! The words and the counting, and the filter of the collections, have no widgets: they
//! are [`Gathered`] and [`filter_tree`].

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use hoard_core::query::QueryEditor;
use hoard_core::upload_queue::{CollectionNode, Measured, UploadQueue, measure_paths};

use crate::adding::Adding;
use crate::strings;
use crate::tag_entry::TagEntry;

/// How long the collections take to load before a spinner is shown.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// What the dialog is made with.
pub struct Setup {
    pub editor: Arc<QueryEditor>,
    pub uploads: Arc<UploadQueue>,
    /// Whether the role may make tags.
    pub can_make: bool,
    /// The regular collection shown: its id and its names from the top.
    pub shown: Option<(i64, Vec<String>)>,
}

/// One file or folder gathered.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    path: String,
    /// Known once counted.
    measured: Option<Measured>,
}

impl Entry {
    fn name(&self) -> String {
        Path::new(&self.path)
            .file_name()
            .unwrap_or(Path::new(&self.path).as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    /// Its size, or "Folder, 31 files", or "Counting…" until it is counted.
    fn subtitle(&self) -> String {
        match &self.measured {
            None => strings::counting().to_owned(),
            Some(measured) if measured.folder => strings::gathered_folder(measured.files),
            Some(measured) => glib::format_size(measured.bytes).to_string(),
        }
    }
}

/// What is gathered, in the order it came.
#[derive(Debug, Default, PartialEq, Eq)]
struct Gathered {
    entries: Vec<Entry>,
}

impl Gathered {
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn paths(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect()
    }

    /// Gathers `path`, unless it is gathered already.
    fn add(&mut self, path: String) -> bool {
        if self.entries.iter().any(|entry| entry.path == path) {
            return false;
        }
        self.entries.push(Entry {
            path,
            measured: None,
        });
        true
    }

    fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
        }
    }

    /// Records a count; one for a path no longer gathered is dropped.
    fn measured(&mut self, measured: Measured) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.path == measured.path)
        {
            entry.measured = Some(measured);
        }
    }

    /// The gathering row's title and subtitle: nothing chosen; else the number of files
    /// (a folder's included) and their size, each "…" until all are counted.
    fn row_text(&self) -> (String, String) {
        if self.entries.is_empty() {
            return (
                strings::no_files_chosen().to_owned(),
                strings::no_files_chosen_hint().to_owned(),
            );
        }
        let counted: Option<Vec<&Measured>> = self
            .entries
            .iter()
            .map(|entry| entry.measured.as_ref())
            .collect();
        match counted {
            Some(counted) => {
                let files = counted.iter().map(|measured| measured.files).sum();
                let bytes = counted.iter().map(|measured| measured.bytes).sum();
                (
                    strings::files_gathered(files),
                    glib::format_size(bytes).to_string(),
                )
            }
            None => ("…".to_owned(), strings::counting().to_owned()),
        }
    }
}

/// The indexes of `tree` to show for `query`: the collections whose name has it (case
/// ignored) and the ones above them; all for an empty query. `tree` is depth first.
fn filter_tree(tree: &[CollectionNode], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..tree.len()).collect();
    }
    let mut shown = vec![false; tree.len()];
    for (index, node) in tree.iter().enumerate() {
        if node.name.to_lowercase().contains(&query) {
            let mut at = Some(index);
            while let Some(i) = at {
                shown[i] = true;
                at = tree
                    .iter()
                    .position(|above| Some(above.id) == tree[i].parent);
            }
        }
    }
    (0..tree.len()).filter(|index| shown[*index]).collect()
}

/// A collection chosen.
#[derive(Clone)]
struct Chosen {
    id: i64,
    /// The names from the top, its own last.
    path: Vec<String>,
}

impl Chosen {
    /// "Reference › Anatomy"; "…" until the names are known.
    fn label(&self) -> String {
        if self.path.is_empty() {
            return "…".to_owned();
        }
        self.path.join(" › ")
    }
}

struct Dialog {
    adding: Rc<Adding>,
    dialog: adw::Dialog,
    nav: adw::NavigationView,
    uploads: Arc<UploadQueue>,
    gathered: RefCell<Gathered>,
    add_button: gtk::Button,
    gather_row: adw::ActionRow,
    thumbnails: gtk::Box,
    files_group: adw::PreferencesGroup,
    /// A row of the second page for each path gathered, in order.
    files_rows: RefCell<Vec<(String, adw::ActionRow)>>,
    /// The paths the thumbnails show.
    thumb_paths: RefCell<Vec<String>>,
    /// Numbers the changes of what is gathered, for the thumbnails.
    version: Cell<u64>,
    tags: TagEntry,
    chosen: RefCell<Vec<Chosen>>,
    collection_chips: adw::WrapBox,
    chip_widgets: RefCell<Vec<gtk::Widget>>,
    tree: RefCell<Vec<CollectionNode>>,
    tree_stack: gtk::Stack,
    tree_list: gtk::ListBox,
    tree_search: gtk::SearchEntry,
    /// Numbers the loads of the tree.
    loading: Cell<u64>,
}

/// Opens the dialog over `window`.
pub fn present(adding: &Rc<Adding>, window: &adw::ApplicationWindow, setup: Setup) {
    let dialog = Dialog::new(adding, setup);
    // The one strong owner: it lives until the dialog is closed, and every handler and
    // future holds the dialog weakly or only while it runs.
    let owner = RefCell::new(Some(dialog.clone()));
    dialog.dialog.connect_closed({
        let adding = Rc::downgrade(adding);
        move |_| {
            if let Some(adding) = adding.upgrade() {
                adding.follow_can_make(None);
            }
            owner.borrow_mut().take();
        }
    });
    adding.follow_can_make(Some(Box::new({
        let dialog = Rc::downgrade(&dialog);
        move |can_make| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.tags.set_may_make(can_make);
            }
        }
    })));
    dialog.dialog.present(Some(window));
}

fn flat_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build()
}

impl Dialog {
    fn new(adding: &Rc<Adding>, setup: Setup) -> Rc<Dialog> {
        let dialog = adw::Dialog::builder()
            .title(strings::add_with_options())
            .content_width(460)
            .build();
        let nav = adw::NavigationView::new();

        // The gathering row, with its thumbnails and buttons.
        let thumbnails = gtk::Box::builder()
            .spacing(4)
            .valign(gtk::Align::Center)
            .build();
        let files_button = flat_button(strings::choose_files_button());
        let folder_button = flat_button(strings::choose_folder_button());
        let buttons = gtk::Box::builder().spacing(4).build();
        buttons.append(&files_button);
        buttons.append(&folder_button);
        let gather_row = adw::ActionRow::builder().build();
        gather_row.add_prefix(&thumbnails);
        gather_row.add_suffix(&buttons);
        let gather_group = adw::PreferencesGroup::new();
        gather_group.add(&gather_row);

        let tags = TagEntry::new(setup.editor.clone(), setup.can_make);
        let tags_group = adw::PreferencesGroup::builder()
            .title(strings::place_tags())
            .build();
        tags_group.add(tags.widget());

        let collection_chips = adw::WrapBox::builder()
            .child_spacing(6)
            .line_spacing(6)
            .build();
        let (popover, tree_stack, tree_list, tree_search, try_again) = collections_popover();
        let collection_button = gtk::MenuButton::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text(strings::choose_collections())
            .css_classes(["flat", "circular"])
            .popover(&popover)
            .build();
        collection_chips.append(&collection_button);
        let collections_group = adw::PreferencesGroup::builder()
            .title(strings::collections_heading())
            .build();
        collections_group.add(&collection_chips);

        let inbox = gtk::Label::builder()
            .label(strings::new_items_arrive_in_inbox())
            .css_classes(["dim-label"])
            .xalign(0.0)
            .build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        for part in [
            gather_group.upcast_ref::<gtk::Widget>(),
            tags_group.upcast_ref(),
            collections_group.upcast_ref(),
            inbox.upcast_ref(),
        ] {
            content.append(part);
        }
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();

        let cancel = gtk::Button::with_label(strings::cancel());
        let add_button = gtk::Button::builder()
            .label(strings::add())
            .css_classes(["suggested-action"])
            .sensitive(false)
            .build();
        let header = adw::HeaderBar::builder()
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        header.pack_start(&cancel);
        header.pack_end(&add_button);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&scroll));
        let first = adw::NavigationPage::builder()
            .title(strings::add_with_options())
            .tag("main")
            .child(&toolbar)
            .build();

        let files_group = adw::PreferencesGroup::new();
        let files_content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        files_content.append(&files_group);
        let files_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&files_content)
            .build();
        let files_toolbar = adw::ToolbarView::new();
        files_toolbar.add_top_bar(&adw::HeaderBar::new());
        files_toolbar.set_content(Some(&files_scroll));
        let second = adw::NavigationPage::builder()
            .title(strings::files_to_add())
            .tag("files")
            .child(&files_toolbar)
            .build();
        nav.add(&first);
        nav.add(&second);
        dialog.set_child(Some(&nav));
        dialog.set_focus(Some(&files_button));

        // The thumbnails are left out in the sheet, which is the narrow window's.
        // A dialog is a sheet when the window is narrow or short.
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_or(
            adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                450.0,
                adw::LengthUnit::Px,
            ),
            adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxHeight,
                360.0,
                adw::LengthUnit::Px,
            ),
        ));
        narrow.add_setter(&thumbnails, "visible", Some(&false.to_value()));
        dialog.add_breakpoint(narrow);

        let this = Rc::new(Dialog {
            adding: adding.clone(),
            dialog,
            nav,
            uploads: setup.uploads,
            gathered: RefCell::new(Gathered::default()),
            add_button,
            gather_row,
            thumbnails,
            files_group,
            files_rows: RefCell::new(Vec::new()),
            thumb_paths: RefCell::new(Vec::new()),
            version: Cell::new(0),
            tags,
            chosen: RefCell::new(
                setup
                    .shown
                    .into_iter()
                    .map(|(id, path)| Chosen { id, path })
                    .collect(),
            ),
            collection_chips,
            chip_widgets: RefCell::new(Vec::new()),
            tree: RefCell::new(Vec::new()),
            tree_stack,
            tree_list,
            tree_search,
            loading: Cell::new(0),
        });
        this.refresh();
        this.show_chosen();
        if this.chosen.borrow().iter().any(|one| one.path.is_empty()) {
            this.load_tree();
        }
        this.connect(&cancel, &files_button, &folder_button, &popover, &try_again);
        this
    }

    fn connect(
        self: &Rc<Self>,
        cancel: &gtk::Button,
        files: &gtk::Button,
        folder: &gtk::Button,
        popover: &gtk::Popover,
        try_again: &gtk::Button,
    ) {
        cancel.connect_clicked({
            let dialog = self.dialog.downgrade();
            move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
            }
        });
        self.add_button.connect_clicked({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.add();
                }
            }
        });
        files.connect_clicked({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade() {
                    glib::spawn_future_local(async move {
                        let chosen = this.adding.choose_files(&this.dialog).await;
                        this.gather(chosen);
                    });
                }
            }
        });
        folder.connect_clicked({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade() {
                    glib::spawn_future_local(async move {
                        let chosen = this.adding.choose_folders(&this.dialog).await;
                        this.gather(chosen);
                    });
                }
            }
        });
        self.gather_row.connect_activated({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade()
                    && !this.gathered.borrow().is_empty()
                {
                    this.nav.push_by_tag("files");
                }
            }
        });
        // A drop onto the dialog and Ctrl+V outside its text fields gather too.
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        target.connect_drop({
            let this = Rc::downgrade(self);
            move |_, value, _, _| {
                let Some(this) = this.upgrade() else {
                    return false;
                };
                match value.get::<gdk::FileList>() {
                    Ok(list) => {
                        this.gather(list.files());
                        true
                    }
                    Err(_) => false,
                }
            }
        });
        self.nav.add_controller(target);
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_propagation_phase(gtk::PropagationPhase::Bubble);
        shortcuts.add_shortcut(gtk::Shortcut::new(
            Some(gtk::KeyvalTrigger::new(
                gdk::Key::v,
                gdk::ModifierType::CONTROL_MASK,
            )),
            Some(gtk::CallbackAction::new({
                let this = Rc::downgrade(self);
                move |_, _| {
                    if let Some(this) = this.upgrade() {
                        this.paste();
                    }
                    glib::Propagation::Stop
                }
            })),
        ));
        self.nav.add_controller(shortcuts);
        let accelerator = gtk::ShortcutController::new();
        accelerator.set_propagation_phase(gtk::PropagationPhase::Capture);
        accelerator.add_shortcut(gtk::Shortcut::new(
            Some(gtk::KeyvalTrigger::new(
                gdk::Key::Return,
                gdk::ModifierType::CONTROL_MASK,
            )),
            Some(gtk::CallbackAction::new({
                let this = Rc::downgrade(self);
                move |_, _| {
                    if let Some(this) = this.upgrade()
                        && this.add_button.is_sensitive()
                    {
                        this.add();
                    }
                    glib::Propagation::Stop
                }
            })),
        ));
        self.nav.add_controller(accelerator);
        // The collections are read each time the popover opens.
        popover.connect_show({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.tree_search.set_text("");
                    this.load_tree();
                }
            }
        });
        try_again.connect_clicked({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.load_tree();
                }
            }
        });
        self.tree_search.connect_search_changed({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.fill_tree();
                }
            }
        });
    }

    /// Adds what is gathered with the tags and collections, and closes.
    fn add(&self) {
        let paths = self.gathered.borrow().paths();
        let collections = self
            .chosen
            .borrow()
            .iter()
            .map(|chosen| chosen.id)
            .collect();
        self.adding.add_with(paths, self.tags.to_add(), collections);
        self.dialog.close();
    }

    /// Gathers what the clipboard holds, if files; a picture has no path.
    fn paste(self: &Rc<Self>) {
        let clipboard = self.dialog.clipboard();
        if !clipboard
            .formats()
            .contains_type(gdk::FileList::static_type())
        {
            return;
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            match clipboard
                .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                .await
            {
                Ok(value) => {
                    if let Ok(list) = value.get::<gdk::FileList>() {
                        this.gather(list.files());
                    }
                }
                Err(error) => eprintln!("hoard-gnome: could not read the clipboard: {error}"),
            }
        });
    }

    /// Gathers `files` that have a path and are not gathered yet, and counts them.
    fn gather(self: &Rc<Self>, files: Vec<gio::File>) {
        let mut added = Vec::new();
        for file in files {
            match file.path() {
                Some(path) => {
                    let path = path.to_string_lossy().into_owned();
                    if self.gathered.borrow_mut().add(path.clone()) {
                        added.push(path);
                    }
                }
                None => eprintln!("hoard-gnome: not gathered, it has no path: {}", file.uri()),
            }
        }
        if added.is_empty() {
            return;
        }
        self.refresh();
        let this = self.clone();
        glib::spawn_future_local(async move {
            if let Ok(counted) = gio::spawn_blocking(move || measure_paths(added)).await {
                for measured in counted {
                    this.gathered.borrow_mut().measured(measured);
                }
                this.refresh();
            }
        });
    }

    /// Shows what is gathered: the row, its thumbnails, Add and the second page.
    fn refresh(self: &Rc<Self>) {
        let (title, subtitle) = self.gathered.borrow().row_text();
        let some = !self.gathered.borrow().is_empty();
        self.gather_row.set_title(&title);
        self.gather_row.set_subtitle(&subtitle);
        self.gather_row.set_activatable(some);
        self.add_button.set_sensitive(some);
        if !some && self.nav.visible_page_tag().as_deref() == Some("files") {
            self.nav.pop();
        }
        // A row stays for its path across answers of the count, so that the focus on its
        // Remove button does; rows are made again only when the paths change.
        let gathered = self.gathered.borrow();
        let same = {
            let rows = self.files_rows.borrow();
            rows.len() == gathered.entries.len()
                && rows
                    .iter()
                    .zip(&gathered.entries)
                    .all(|((path, _), entry)| *path == entry.path)
        };
        if !same {
            for (_, row) in self.files_rows.borrow_mut().drain(..) {
                self.files_group.remove(&row);
            }
            for entry in &gathered.entries {
                let row = adw::ActionRow::new();
                let remove = gtk::Button::builder()
                    .icon_name("window-close-symbolic")
                    .tooltip_text(strings::remove())
                    .valign(gtk::Align::Center)
                    .css_classes(["flat"])
                    .build();
                remove.connect_clicked({
                    let this = Rc::downgrade(self);
                    let path = entry.path.clone();
                    move |_| {
                        if let Some(this) = this.upgrade() {
                            {
                                let mut gathered = this.gathered.borrow_mut();
                                if let Some(at) =
                                    gathered.entries.iter().position(|entry| entry.path == path)
                                {
                                    gathered.remove(at);
                                }
                            }
                            this.refresh();
                        }
                    }
                });
                row.add_suffix(&remove);
                self.files_group.add(&row);
                self.files_rows.borrow_mut().push((entry.path.clone(), row));
            }
        }
        for ((_, row), entry) in self.files_rows.borrow().iter().zip(&gathered.entries) {
            row.set_title(&glib::markup_escape_text(&entry.name()));
            row.set_subtitle(&glib::markup_escape_text(&entry.subtitle()));
        }
        let first: Vec<String> = gathered.paths().into_iter().take(3).collect();
        drop(gathered);
        if *self.thumb_paths.borrow() != first {
            *self.thumb_paths.borrow_mut() = first.clone();
            self.show_thumbnails(first);
        }
    }

    /// Thumbnails of the first three, GIO's own where it has one, else the kind's icon.
    fn show_thumbnails(self: &Rc<Self>, paths: Vec<String>) {
        let version = self.version.get() + 1;
        self.version.set(version);
        while let Some(child) = self.thumbnails.first_child() {
            self.thumbnails.remove(&child);
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            let Ok(found) = gio::spawn_blocking(move || {
                paths
                    .iter()
                    .map(|path| thumbnail_of(path))
                    .collect::<Vec<_>>()
            })
            .await
            else {
                return;
            };
            if this.version.get() != version {
                return;
            }
            for (thumbnail, icon) in found {
                let image = gtk::Image::builder().pixel_size(32).build();
                if let Some(thumbnail) = thumbnail {
                    image.set_from_file(Some(thumbnail));
                } else if let Some(icon) = icon.and_then(|icon| gio::Icon::for_string(&icon).ok()) {
                    image.set_from_gicon(&icon);
                } else {
                    image.set_icon_name(Some("text-x-generic-symbolic"));
                }
                this.thumbnails.append(&image);
            }
        });
    }

    /// Shows the chips of the collections chosen, after the button that chooses, so the
    /// button and its popover stay where they are while chips come and go.
    fn show_chosen(self: &Rc<Self>) {
        for widget in self.chip_widgets.borrow_mut().drain(..) {
            self.collection_chips.remove(&widget);
        }
        let chosen = self.chosen.borrow().clone();
        // With the chips removed, the first child is the button.
        let mut previous: Option<gtk::Widget> = self.collection_chips.first_child();
        for (index, one) in chosen.iter().enumerate() {
            let chip = gtk::Box::builder()
                .spacing(4)
                .css_classes(["hoard-chip"])
                .build();
            chip.append(&gtk::Image::from_icon_name("folder-symbolic"));
            chip.append(
                &gtk::Label::builder()
                    .label(one.label())
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .max_width_chars(40)
                    .build(),
            );
            let remove = gtk::Button::builder()
                .icon_name("window-close-symbolic")
                .tooltip_text(strings::remove())
                .valign(gtk::Align::Center)
                .css_classes(["flat", "circular"])
                .build();
            remove.connect_clicked({
                let this = Rc::downgrade(self);
                move |_| {
                    if let Some(this) = this.upgrade() {
                        this.chosen.borrow_mut().remove(index);
                        this.show_chosen();
                        this.fill_tree();
                    }
                }
            });
            chip.append(&remove);
            self.collection_chips
                .insert_child_after(&chip, previous.as_ref());
            previous = Some(chip.clone().upcast());
            self.chip_widgets.borrow_mut().push(chip.upcast());
        }
    }

    /// Reads the tree of collections: a spinner shows if it takes over a second.
    fn load_tree(self: &Rc<Self>) {
        let load = self.loading.get() + 1;
        self.loading.set(load);
        self.tree_stack.set_visible_child_name("blank");
        glib::timeout_add_local_once(SPINNER_AFTER, {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade()
                    && this.loading.get() == load
                    && this.tree_stack.visible_child_name().as_deref() == Some("blank")
                {
                    this.tree_stack.set_visible_child_name("spinner");
                }
            }
        });
        let this = self.clone();
        glib::spawn_future_local(async move {
            let tree = this.uploads.collection_tree().await;
            if this.loading.get() != load {
                return;
            }
            match tree {
                Ok(tree) => {
                    // A collection chosen before its names were read gets them now.
                    let named = {
                        let mut chosen = this.chosen.borrow_mut();
                        let mut named = false;
                        for one in chosen.iter_mut().filter(|one| one.path.is_empty()) {
                            if let Some(node) = tree.iter().find(|node| node.id == one.id) {
                                one.path = node.path.clone();
                                one.path.push(node.name.clone());
                                named = true;
                            }
                        }
                        named
                    };
                    *this.tree.borrow_mut() = tree;
                    if named {
                        this.show_chosen();
                    }
                    this.fill_tree();
                    this.tree_stack.set_visible_child_name("list");
                }
                Err(error) => {
                    eprintln!("hoard-gnome: could not read the collections: {error}");
                    this.tree_stack.set_visible_child_name("failed");
                }
            }
        });
    }

    /// Fills the list with what the search leaves of the tree.
    fn fill_tree(self: &Rc<Self>) {
        self.tree_list.remove_all();
        let tree = self.tree.borrow();
        for index in filter_tree(&tree, &self.tree_search.text()) {
            let node = &tree[index];
            let check = gtk::CheckButton::new();
            check.set_active(
                self.chosen
                    .borrow()
                    .iter()
                    .any(|chosen| chosen.id == node.id),
            );
            let inside = gtk::Box::builder()
                .spacing(8)
                .margin_start(node.path.len() as i32 * 16)
                .build();
            inside.append(&gtk::Label::new(Some(&node.name)));
            if !node.path.is_empty() {
                inside.append(
                    &gtk::Label::builder()
                        .label(node.path.join(" › "))
                        .css_classes(["dim-label"])
                        .ellipsize(gtk::pango::EllipsizeMode::Start)
                        .build(),
                );
            }
            check.set_child(Some(&inside));
            let (id, mut path) = (node.id, node.path.clone());
            path.push(node.name.clone());
            check.connect_toggled({
                let this = Rc::downgrade(self);
                move |check| {
                    let Some(this) = this.upgrade() else { return };
                    {
                        let mut chosen = this.chosen.borrow_mut();
                        chosen.retain(|one| one.id != id);
                        if check.is_active() {
                            chosen.push(Chosen {
                                id,
                                path: path.clone(),
                            });
                        }
                    }
                    this.show_chosen();
                }
            });
            self.tree_list.append(
                &gtk::ListBoxRow::builder()
                    .child(&check)
                    .activatable(false)
                    .build(),
            );
        }
    }
}

/// The popover of collections: a search field over a stack of a blank page, a spinner,
/// the list and the failure's page. Also the stack, the list, the field and Try Again.
fn collections_popover() -> (
    gtk::Popover,
    gtk::Stack,
    gtk::ListBox,
    gtk::SearchEntry,
    gtk::Button,
) {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(strings::search_collections())
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["navigation-sidebar"])
        .build();
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(240)
        .max_content_height(320)
        .child(&list)
        .build();
    let spinner = adw::Spinner::builder()
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let try_again = gtk::Button::builder()
        .label(strings::try_again())
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let failed = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .valign(gtk::Align::Center)
        .build();
    failed.append(&gtk::Label::new(Some(strings::collections_load_failed())));
    failed.append(&try_again);
    let stack = gtk::Stack::builder().height_request(240).build();
    stack.add_named(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some("blank"));
    stack.add_named(&spinner, Some("spinner"));
    stack.add_named(&scroll, Some("list"));
    stack.add_named(&failed, Some("failed"));
    let inside = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .width_request(300)
        .build();
    inside.append(&search);
    inside.append(&stack);
    let popover = gtk::Popover::builder().child(&inside).build();
    (popover, stack, list, search, try_again)
}

/// GIO's thumbnail file for `path`, and its kind's icon as a string, read from the disk.
fn thumbnail_of(path: &str) -> (Option<String>, Option<String>) {
    let file = gio::File::for_path(path);
    let info = file.query_info(
        "thumbnail::path,standard::icon",
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    );
    let Ok(info) = info else {
        return (None, None);
    };
    (
        info.attribute_byte_string("thumbnail::path")
            .map(|path| path.to_string()),
        info.icon()
            .and_then(|icon| icon.to_string())
            .map(|icon| icon.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(path: &str, files: u64, bytes: u64, folder: bool) -> Measured {
        Measured {
            path: path.to_owned(),
            files,
            bytes,
            folder,
        }
    }

    fn node(id: i64, name: &str, parent: Option<i64>, path: &[&str]) -> CollectionNode {
        CollectionNode {
            id,
            name: name.to_owned(),
            parent,
            path: path.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    #[test]
    fn nothing_gathered_says_how_to_gather() {
        assert_eq!(
            Gathered::default().row_text(),
            (
                "No Files Chosen".to_owned(),
                "Choose them, or drop or paste them here".to_owned()
            )
        );
    }

    #[test]
    fn files_and_folders_gathered_count_their_files_and_size() {
        let mut gathered = Gathered::default();
        assert!(gathered.add("/a/one.png".to_owned()));
        assert!(gathered.add("/a/pics".to_owned()));
        assert!(!gathered.add("/a/one.png".to_owned()));
        assert_eq!(
            gathered.row_text(),
            ("…".to_owned(), "Counting…".to_owned())
        );
        gathered.measured(counted("/a/one.png", 1, 2000, false));
        assert_eq!(gathered.row_text().0, "…");
        gathered.measured(counted("/a/pics", 11, 3000, true));
        assert_eq!(
            gathered.row_text(),
            ("12 files".to_owned(), glib::format_size(5000).to_string())
        );
        gathered.remove(0);
        gathered.measured(counted("/gone", 5, 5, false));
        assert_eq!(gathered.row_text().0, "11 files");
    }

    #[test]
    fn one_file_is_one_file() {
        let mut gathered = Gathered::default();
        gathered.add("/a/one.png".to_owned());
        gathered.measured(counted("/a/one.png", 1, 10, false));
        assert_eq!(gathered.row_text().0, "1 file");
    }

    #[test]
    fn a_gathered_rows_lines_are_its_name_and_its_size_or_its_folder() {
        let mut gathered = Gathered::default();
        gathered.add("/a/one.png".to_owned());
        gathered.add("/a/pics".to_owned());
        assert_eq!(gathered.entries[0].name(), "one.png");
        assert_eq!(gathered.entries[0].subtitle(), "Counting…");
        gathered.measured(counted("/a/one.png", 1, 2048, false));
        gathered.measured(counted("/a/pics", 31, 9, true));
        assert_eq!(
            gathered.entries[0].subtitle(),
            glib::format_size(2048).to_string()
        );
        assert_eq!(gathered.entries[1].subtitle(), "Folder, 31 files");
        gathered.measured(counted("/a/pics", 1, 9, true));
        assert_eq!(gathered.entries[1].subtitle(), "Folder, 1 file");
    }

    fn tree() -> Vec<CollectionNode> {
        vec![
            node(1, "Reference", None, &[]),
            node(2, "Anatomy", Some(1), &["Reference"]),
            node(3, "Hands", Some(2), &["Reference", "Anatomy"]),
            node(4, "Poses", Some(1), &["Reference"]),
            node(5, "Travel", None, &[]),
        ]
    }

    #[test]
    fn the_collections_narrow_by_name_and_keep_the_ancestors_of_a_match() {
        let tree = tree();
        assert_eq!(filter_tree(&tree, ""), vec![0, 1, 2, 3, 4]);
        assert_eq!(filter_tree(&tree, "  "), vec![0, 1, 2, 3, 4]);
        assert_eq!(filter_tree(&tree, "hand"), vec![0, 1, 2]);
        assert_eq!(filter_tree(&tree, "POSE"), vec![0, 3]);
        assert_eq!(filter_tree(&tree, "a"), vec![0, 1, 2, 4]);
        assert!(filter_tree(&tree, "zzz").is_empty());
    }

    #[test]
    fn a_collection_whose_names_are_not_read_has_a_placeholder_chip() {
        let chosen = Chosen {
            id: 2,
            path: Vec::new(),
        };
        assert_eq!(chosen.label(), "…");
    }

    #[test]
    fn a_collection_chip_reads_its_path() {
        let chosen = Chosen {
            id: 2,
            path: vec!["Reference".to_owned(), "Anatomy".to_owned()],
        };
        assert_eq!(chosen.label(), "Reference › Anatomy");
    }
}
