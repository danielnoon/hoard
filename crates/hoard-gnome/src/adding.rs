//! Adding media: the file and folder choosers, the drop onto the window and the paste
//! (docs/design/gnome-screens.md, Adding; docs/design/gnome.md, Adding media).
//!
//! The window builds an [`Adding`] once it exists and calls [`Adding::set_uploads`] once
//! the core is made and [`Adding::set_can_add`] with each change of the role. Everything
//! chosen, dropped or pasted goes to the core's upload list at once.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use hoard_core::query::QueryEditor;
use hoard_core::shell::{Place, ShellCollectionKind};
use hoard_core::upload_queue::{AddOptions, TagToAdd, UploadQueue};

use crate::strings;

/// What one thing in a drag is, as far as the drop's label cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    File,
    Folder,
    /// Not read yet, or neither a file nor a folder.
    Unknown,
}

/// The overlay's title for a drag of `entries`, none while they are not loaded. The
/// count is known only when every entry is a file: a folder's files are not read before
/// the drop.
fn drop_label(entries: Option<&[Entry]>) -> String {
    match entries {
        Some(entries)
            if !entries.is_empty() && entries.iter().all(|entry| *entry == Entry::File) =>
        {
            strings::drop_to_add_files(entries.len() as u64)
        }
        _ => strings::drop_to_add().to_owned(),
    }
}

/// The name of a picture pasted at `now`, as GNOME's Screenshot names its files.
fn pasted_image_name(now: &glib::DateTime) -> String {
    let part = |format: &str| {
        now.format(format)
            .map(|text| text.to_string())
            .unwrap_or_default()
    };
    strings::pasted_image(&part("%Y-%m-%d"), &part("%H-%M-%S"))
}

/// The collections an add joins: the regular collection shown, its grid or a search
/// scoped to it; none anywhere else.
pub fn joined_collections(
    place: &Place,
    kind: Option<ShellCollectionKind>,
    search_everywhere: bool,
) -> Vec<i64> {
    match place {
        Place::Collection { id }
            if kind == Some(ShellCollectionKind::Regular) && !search_everywhere =>
        {
            vec![*id]
        }
        _ => Vec::new(),
    }
}

/// The regular collection to start Add With Options with: its id, and its names from the
/// top with its own last, as far as they are known (the grid's name is read after its
/// place, and the chip is still there with the id alone).
pub fn shown_collection_of(
    joined: &[i64],
    path: &[String],
    name: Option<&str>,
) -> Option<(i64, Vec<String>)> {
    let id = *joined.first()?;
    let mut names = path.to_vec();
    match name {
        Some(name) => names.push(name.to_owned()),
        // The names above without the collection's own would read as another collection.
        None => names.clear(),
    }
    Some((id, names))
}

/// Told whether the role may make tags.
pub type Follower = Box<dyn Fn(bool)>;

/// The collections an add joins, from the grid shown.
pub type Collections = Box<dyn Fn() -> Vec<i64>>;

/// The regular collection shown, for Add With Options to start with: its id and its
/// names from the top, its own last; none anywhere else.
pub type Shown = Box<dyn Fn() -> Option<(i64, Vec<String>)>>;

/// Adding files from the window.
pub struct Adding {
    window: adw::ApplicationWindow,
    uploads: RefCell<Option<Arc<UploadQueue>>>,
    collections: Collections,
    shown: Shown,
    editor: RefCell<Option<Arc<QueryEditor>>>,
    /// Whether the role may make tags.
    can_make: Cell<bool>,
    /// Told when the role's right to make tags changes, while Add With Options is open.
    follower: RefCell<Option<Follower>>,
    /// Unknown until the user's role is read.
    can_add: Cell<Option<bool>>,
    /// The folder last added from with a chooser, in this run.
    last_folder: RefCell<Option<gio::File>>,
    /// The cover over the window while files are dragged over it, and its title.
    cover: gtk::Box,
    title: gtk::Label,
    /// Numbers the drags, so that the types read for one that has left are ignored.
    drag: Cell<u64>,
    add_files: gio::SimpleAction,
    add_folder: gio::SimpleAction,
    add_with_options: gio::SimpleAction,
}

impl Adding {
    /// Puts the drop's overlay over the window's content, a drop target and Ctrl+V on
    /// the window, and its actions `add-files` and `add-folder` (both off until the role
    /// can add).
    pub fn new(
        window: &adw::ApplicationWindow,
        collections: Collections,
        shown: Shown,
    ) -> Rc<Adding> {
        let icon = gtk::Image::builder()
            .icon_name("upload-symbolic")
            .pixel_size(64)
            .build();
        let title = gtk::Label::builder().css_classes(["title-1"]).build();
        let cover = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .halign(gtk::Align::Fill)
            .valign(gtk::Align::Fill)
            .css_classes(["drop-overlay"])
            .visible(false)
            .can_target(false)
            .build();
        let centre = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .vexpand(true)
            .build();
        centre.append(&icon);
        centre.append(&title);
        cover.append(&centre);
        // The window's own content goes in the overlay, which takes its place.
        let overlay = gtk::Overlay::new();
        let content = window.content();
        window.set_content(None::<&gtk::Widget>);
        overlay.set_child(content.as_ref());
        overlay.add_overlay(&cover);
        window.set_content(Some(&overlay));

        let adding = Rc::new(Adding {
            window: window.clone(),
            uploads: RefCell::new(None),
            collections,
            shown,
            editor: RefCell::new(None),
            can_make: Cell::new(false),
            follower: RefCell::new(None),
            can_add: Cell::new(None),
            last_folder: RefCell::new(None),
            cover,
            title,
            drag: Cell::new(0),
            add_files: gio::SimpleAction::new("add-files", None),
            add_folder: gio::SimpleAction::new("add-folder", None),
            add_with_options: gio::SimpleAction::new("add-with-options", None),
        });
        adding.set_can_add(None);
        adding.add_files.connect_activate({
            let adding = Rc::downgrade(&adding);
            move |_, _| {
                if let Some(adding) = adding.upgrade() {
                    adding.add_files();
                }
            }
        });
        adding.add_folder.connect_activate({
            let adding = Rc::downgrade(&adding);
            move |_, _| {
                if let Some(adding) = adding.upgrade() {
                    adding.add_folders();
                }
            }
        });
        adding.add_with_options.connect_activate({
            let adding = Rc::downgrade(&adding);
            move |_, _| {
                if let Some(adding) = adding.upgrade() {
                    adding.add_with_options();
                }
            }
        });
        window.add_action(&adding.add_files);
        window.add_action(&adding.add_folder);
        window.add_action(&adding.add_with_options);
        adding.connect_drop();
        adding.connect_paste();
        adding
    }

    /// The core's upload list, once the core is made.
    pub fn set_uploads(&self, uploads: Arc<UploadQueue>) {
        *self.uploads.borrow_mut() = Some(uploads);
    }

    /// The core's query editor (made with `TextUnits::Chars`), once the core is made.
    pub fn set_editor(&self, editor: Arc<QueryEditor>) {
        *self.editor.borrow_mut() = Some(editor);
    }

    /// Whether the user's role may make tags and collections.
    pub fn set_can_make(&self, can_make: bool) {
        self.can_make.set(can_make);
        if let Some(follower) = &*self.follower.borrow() {
            follower(can_make);
        }
    }

    /// Add With Options, while it is open, follows the right to make tags.
    pub fn follow_can_make(&self, follower: Option<Follower>) {
        *self.follower.borrow_mut() = follower;
    }

    /// Whether the user's role can add; unknown before it is read.
    pub fn set_can_add(&self, can_add: Option<bool>) {
        self.can_add.set(can_add);
        let enabled = can_add == Some(true);
        self.add_files.set_enabled(enabled);
        self.add_folder.set_enabled(enabled);
        self.add_with_options.set_enabled(enabled);
        if !enabled {
            self.cover.set_visible(false);
        }
    }

    /// Whether anything can be added now: the role can, and no dialog is over the window.
    fn open(&self) -> bool {
        self.can_add.get() == Some(true) && self.window.visible_dialog().is_none()
    }

    /// The file chooser, then the files chosen.
    pub fn add_files(self: &Rc<Self>) {
        if !self.open() {
            return;
        }
        let (adding, window) = (self.clone(), self.window.clone());
        glib::spawn_future_local(async move {
            let files = adding.choose_files(&window).await;
            // The role may have changed while the chooser was open.
            if adding.can_add.get() == Some(true) {
                adding.add_paths(files);
            }
        });
    }

    /// The folder chooser, then the folders chosen.
    pub fn add_folders(self: &Rc<Self>) {
        if !self.open() {
            return;
        }
        let (adding, window) = (self.clone(), self.window.clone());
        glib::spawn_future_local(async move {
            let files = adding.choose_folders(&window).await;
            if adding.can_add.get() == Some(true) {
                adding.add_paths(files);
            }
        });
    }

    /// The file chooser over `parent`'s window: the files chosen, none when it is
    /// dismissed.
    pub async fn choose_files(&self, parent: &impl IsA<gtk::Widget>) -> Vec<gio::File> {
        let pictures = gtk::FileFilter::new();
        pictures.set_name(Some(strings::pictures_video_and_sound()));
        for kind in ["image/*", "video/*", "audio/*"] {
            pictures.add_mime_type(kind);
        }
        let all = gtk::FileFilter::new();
        all.set_name(Some(strings::all_files()));
        all.add_pattern("*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&pictures);
        filters.append(&all);
        let dialog = self.dialog(strings::add_files());
        dialog.set_filters(Some(&filters));
        dialog.set_default_filter(Some(&pictures));
        let window = window_of(parent);
        self.chosen(dialog.open_multiple_future(window.as_ref()).await)
    }

    /// The folder chooser over `parent`'s window: the folders chosen, none when it is
    /// dismissed.
    pub async fn choose_folders(&self, parent: &impl IsA<gtk::Widget>) -> Vec<gio::File> {
        let dialog = self.dialog(strings::add_folder());
        let window = window_of(parent);
        self.chosen(dialog.select_multiple_folders_future(window.as_ref()).await)
    }

    /// A chooser titled `title`, opening at the folder last added from.
    fn dialog(&self, title: &str) -> gtk::FileDialog {
        let dialog = gtk::FileDialog::builder()
            .title(title)
            .accept_label(strings::add())
            .modal(true)
            .build();
        if let Some(folder) = &*self.last_folder.borrow() {
            dialog.set_initial_folder(Some(folder));
        }
        dialog
    }

    /// What a chooser answered: a dismissed one gives nothing. The folder the files are
    /// in is where the next chooser opens.
    fn chosen(&self, chosen: Result<gio::ListModel, glib::Error>) -> Vec<gio::File> {
        match chosen {
            Ok(list) => {
                let files: Vec<gio::File> = list.iter::<gio::File>().flatten().collect();
                if let Some(parent) = files.first().and_then(|file| file.parent()) {
                    *self.last_folder.borrow_mut() = Some(parent);
                }
                files
            }
            Err(error) if error.matches(gtk::DialogError::Dismissed) => Vec::new(),
            Err(error) => {
                eprintln!("hoard-gnome: the chooser failed: {error}");
                Vec::new()
            }
        }
    }

    /// Opens Add With Options over the window.
    fn add_with_options(self: &Rc<Self>) {
        if !self.open() {
            return;
        }
        let (Some(editor), Some(uploads)) =
            (self.editor.borrow().clone(), self.uploads.borrow().clone())
        else {
            eprintln!("hoard-gnome: no dialog yet, there is no core");
            return;
        };
        crate::add_dialog::present(
            self,
            &self.window,
            crate::add_dialog::Setup {
                editor,
                uploads,
                can_make: self.can_make.get(),
                shown: (self.shown)(),
            },
        );
    }

    /// Adds `paths` with the tags and collections chosen.
    pub fn add_with(&self, paths: Vec<String>, tags: Vec<TagToAdd>, collections: Vec<i64>) {
        // The role may have changed while the dialog was open.
        if self.can_add.get() != Some(true) {
            return;
        }
        let Some(uploads) = self.uploads.borrow().clone() else {
            eprintln!("hoard-gnome: not added, there is no upload list yet");
            return;
        };
        if paths.is_empty() {
            return;
        }
        let options = AddOptions {
            collections,
            tags,
            ..self.options()
        };
        if let Err(error) = uploads.add(paths, options) {
            eprintln!("hoard-gnome: could not add files: {error}");
        }
    }

    /// The options of an add: the collection shown and the local time zone.
    fn options(&self) -> AddOptions {
        AddOptions {
            collections: (self.collections)(),
            tags: Vec::new(),
            time_zone: Some(glib::TimeZone::local().identifier().to_string()),
        }
    }

    /// Hands `files` to the upload list; one with no path is skipped.
    fn add_paths(&self, files: Vec<gio::File>) {
        let Some(uploads) = self.uploads.borrow().clone() else {
            eprintln!("hoard-gnome: not added, there is no upload list yet");
            return;
        };
        let paths: Vec<String> = files
            .iter()
            .filter_map(|file| match file.path() {
                Some(path) => Some(path.to_string_lossy().into_owned()),
                None => {
                    eprintln!("hoard-gnome: not added, it has no path: {}", file.uri());
                    None
                }
            })
            .collect();
        if paths.is_empty() {
            return;
        }
        if let Err(error) = uploads.add(paths, self.options()) {
            eprintln!("hoard-gnome: could not add files: {error}");
        }
    }

    /// Adds what the clipboard holds: files, else a picture; text does nothing. A browser
    /// offers a picture's address as a file with no path next to the picture itself: the
    /// picture is added then.
    pub fn paste(self: &Rc<Self>) {
        if !self.open() {
            return;
        }
        let clipboard = self.window.clipboard();
        let formats = clipboard.formats();
        let (files, picture) = (
            formats.contains_type(gdk::FileList::static_type()),
            formats.contains_type(gdk::Texture::static_type()),
        );
        let adding = self.clone();
        glib::spawn_future_local(async move {
            if files {
                match clipboard
                    .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                    .await
                {
                    Ok(value) => {
                        if let Ok(list) = value.get::<gdk::FileList>() {
                            let files = list.files();
                            if !picture || files.iter().any(|file| file.path().is_some()) {
                                adding.add_paths(files);
                                return;
                            }
                        }
                    }
                    Err(error) => eprintln!("hoard-gnome: could not read the clipboard: {error}"),
                }
            }
            if picture {
                match clipboard.read_texture_future().await {
                    Ok(Some(texture)) => adding.add_picture(&texture),
                    Ok(None) => {}
                    Err(error) => eprintln!("hoard-gnome: could not read the clipboard: {error}"),
                }
            }
        });
    }

    /// Adds a copied picture as a PNG.
    fn add_picture(&self, texture: &gdk::Texture) {
        let Some(uploads) = self.uploads.borrow().clone() else {
            eprintln!("hoard-gnome: not added, there is no upload list yet");
            return;
        };
        let Ok(now) = glib::DateTime::now_local() else {
            return;
        };
        let name = pasted_image_name(&now);
        let options = self.options();
        let texture = texture.clone();
        glib::spawn_future_local(async move {
            // Encoding a large picture takes a while: not on the main thread.
            let png = gio::spawn_blocking(move || texture.save_to_png_bytes().to_vec()).await;
            match png {
                Ok(png) => {
                    if let Err(error) = uploads.add_image(name, png, options) {
                        eprintln!("hoard-gnome: could not add the picture: {error}");
                    }
                }
                Err(_) => eprintln!("hoard-gnome: could not encode the picture"),
            }
        });
    }

    /// Ctrl+V on the window, after the focused widget: a text field keeps it.
    fn connect_paste(self: &Rc<Self>) {
        let controller = gtk::ShortcutController::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Bubble);
        let adding = Rc::downgrade(self);
        controller.add_shortcut(gtk::Shortcut::new(
            Some(gtk::KeyvalTrigger::new(
                gdk::Key::v,
                gdk::ModifierType::CONTROL_MASK,
            )),
            Some(gtk::CallbackAction::new(move |_, _| {
                match adding.upgrade() {
                    Some(adding) if adding.open() => {
                        adding.paste();
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            })),
        ));
        self.window.add_controller(controller);
    }

    /// The drop target over the whole window.
    fn connect_drop(self: &Rc<Self>) {
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        target.set_preload(true);
        // Only a drag that offers files and may be copied.
        target.connect_accept({
            let adding = Rc::downgrade(self);
            move |_, drop| {
                drop.formats().contains_type(gdk::FileList::static_type())
                    && drop.actions().contains(gdk::DragAction::COPY)
                    && adding.upgrade().is_some_and(|adding| adding.open())
            }
        });
        target.connect_enter({
            let adding = Rc::downgrade(self);
            move |target, _, _| match adding.upgrade() {
                Some(adding) if adding.open() => {
                    adding.show_cover(target);
                    gdk::DragAction::COPY
                }
                _ => gdk::DragAction::empty(),
            }
        });
        // The files arrive after the drag has entered.
        target.connect_value_notify({
            let adding = Rc::downgrade(self);
            move |target| {
                if let Some(adding) = adding.upgrade()
                    && adding.cover.is_visible()
                {
                    adding.show_cover(target);
                }
            }
        });
        target.connect_leave({
            let adding = Rc::downgrade(self);
            move |_| {
                if let Some(adding) = adding.upgrade() {
                    adding.hide_cover();
                }
            }
        });
        target.connect_drop({
            let adding = Rc::downgrade(self);
            move |_, value, _, _| {
                let Some(adding) = adding.upgrade() else {
                    return false;
                };
                adding.hide_cover();
                if !adding.open() {
                    return false;
                }
                match value.get::<gdk::FileList>() {
                    Ok(list) => {
                        adding.add_paths(list.files());
                        true
                    }
                    Err(_) => false,
                }
            }
        });
        self.window.add_controller(target);
    }

    /// Hides the cover, and so forgets the drag.
    fn hide_cover(&self) {
        self.drag.set(self.drag.get() + 1);
        self.cover.set_visible(false);
    }

    /// Shows the cover, titled for what the drag holds so far. The files' types are read
    /// off the main thread: until they are, the title is the one for an unknown count.
    fn show_cover(self: &Rc<Self>, target: &gtk::DropTarget) {
        let drag = self.drag.get() + 1;
        self.drag.set(drag);
        self.title.set_label(&drop_label(None));
        self.cover.set_visible(true);
        let Some(list) = target
            .value()
            .and_then(|value| value.get::<gdk::FileList>().ok())
        else {
            return;
        };
        let paths: Vec<Option<std::path::PathBuf>> =
            list.files().iter().map(|file| file.path()).collect();
        let adding = self.clone();
        glib::spawn_future_local(async move {
            let Ok(entries) = gio::spawn_blocking(move || {
                paths
                    .iter()
                    .map(|path| entry_of(path.as_deref()))
                    .collect::<Vec<_>>()
            })
            .await
            else {
                return;
            };
            if adding.drag.get() == drag {
                adding.title.set_label(&drop_label(Some(&entries)));
            }
        });
    }
}

/// The window a widget is in, for a chooser to be over.
fn window_of(widget: &impl IsA<gtk::Widget>) -> Option<gtk::Window> {
    widget
        .root()
        .and_then(|root| root.downcast::<gtk::Window>().ok())
}

/// What the file at `path` is, read from the file itself; one with no path is unknown.
fn entry_of(path: Option<&std::path::Path>) -> Entry {
    match path.and_then(|path| std::fs::metadata(path).ok()) {
        Some(meta) if meta.is_file() => Entry::File,
        Some(meta) if meta.is_dir() => Entry::Folder,
        _ => Entry::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_of_files_says_how_many() {
        assert_eq!(drop_label(Some(&[Entry::File; 12])), "Drop to Add 12 Files");
    }

    #[test]
    fn a_drop_of_one_file_says_so() {
        assert_eq!(drop_label(Some(&[Entry::File])), "Drop to Add 1 File");
    }

    #[test]
    fn a_folder_or_an_unknown_entry_leaves_the_count_out() {
        assert_eq!(
            drop_label(Some(&[Entry::File, Entry::Folder])),
            "Drop to Add"
        );
        assert_eq!(
            drop_label(Some(&[Entry::File, Entry::Unknown])),
            "Drop to Add"
        );
        assert_eq!(drop_label(Some(&[])), "Drop to Add");
        assert_eq!(drop_label(None), "Drop to Add");
    }

    #[test]
    fn a_pasted_picture_is_named_for_the_local_time() {
        let now = glib::DateTime::from_local(2026, 12, 16, 14, 3, 22.0).unwrap();
        assert_eq!(
            pasted_image_name(&now),
            "Pasted Image 2026-12-16 14-03-22.png"
        );
    }

    #[test]
    fn the_shown_collection_starts_with_its_id_even_before_its_name_is_read() {
        let above = vec!["Reference".to_owned()];
        assert_eq!(
            shown_collection_of(&[3], &above, Some("Anatomy")),
            Some((3, vec!["Reference".to_owned(), "Anatomy".to_owned()]))
        );
        assert_eq!(shown_collection_of(&[3], &above, None), Some((3, vec![])));
        assert_eq!(shown_collection_of(&[], &above, Some("Anatomy")), None);
    }

    #[test]
    fn only_a_regular_collection_shown_is_joined() {
        let regular = Some(ShellCollectionKind::Regular);
        let collection = Place::Collection { id: 7 };
        assert_eq!(joined_collections(&collection, regular, false), vec![7]);
        // A search scoped to it is the same; one everywhere is not.
        assert!(joined_collections(&collection, regular, true).is_empty());
        // Smart, unknown or not yet read.
        assert!(
            joined_collections(&collection, Some(ShellCollectionKind::Smart), false).is_empty()
        );
        assert!(
            joined_collections(&collection, Some(ShellCollectionKind::Other), false).is_empty()
        );
        assert!(joined_collections(&collection, None, false).is_empty());
        for place in [
            Place::All,
            Place::Inbox,
            Place::Trash,
            Place::Collections,
            Place::Tags,
            Place::Tag { id: 7 },
        ] {
            assert!(joined_collections(&place, regular, false).is_empty());
        }
    }
}
