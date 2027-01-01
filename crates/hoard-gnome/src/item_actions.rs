//! What the tile's menu and the viewer's item menu do with an item's files: Copy, Open in
//! Another App and Open Original in Another App (docs/design/gnome-screens.md, The
//! tile's menu).
//!
//! Both need the file, which [`Originals`] fetches into the app's cache first. A fetch
//! that takes more than a second shows a toast that stays, with Cancel; a failed one
//! says so; Copy then says it copied.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use futures_channel::mpsc::unbounded;
use futures_channel::oneshot;
use futures_util::StreamExt;
use gtk::{gdk, gio, glib};
use hoard_core::libraries::HoardCore;
use hoard_core::viewer::{ViewerItem, ViewerStatus};

use crate::originals::{Originals, Outcome, Source, Which, toast_name};
use crate::strings;
use crate::toasts::Toasts;
use crate::viewer::States;
use crate::viewer::shown;

/// The wait for the file after which the toast shows.
const TOAST_AFTER: Duration = Duration::from_secs(1);

/// What a menu asks of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Copy,
    OpenWith,
    /// Hands the file as it was added, kept beside its conversion, to the app chooser.
    OpenOriginalWith,
}

/// The item an action is for: one the viewer already has, or one named by its id (a
/// tile), which is read first.
#[derive(Clone, Debug)]
pub enum Target {
    Item(Box<ViewerItem>),
    Id(String),
}

/// Reads one item by its id, through a viewer of it alone, until it is ready. Dropping
/// the future stops the read.
pub async fn read_item(core: &HoardCore, id: &str) -> Option<ViewerItem> {
    let viewer = core.viewer(id.to_owned()).ok()?;
    let (send, mut states) = unbounded();
    let watch = viewer.watch(Arc::new(States(send)));
    let item = loop {
        let Some(state) = states.next().await else {
            break None;
        };
        match state.status {
            ViewerStatus::Loading => {}
            ViewerStatus::Ready => break state.item,
            ViewerStatus::Failed { .. } | ViewerStatus::Gone | ViewerStatus::Trashed => {
                break None;
            }
        }
    };
    viewer.unwatch(watch);
    item
}

/// Numbers the requests of one kind, so that an older one can tell a newer replaced it.
#[derive(Default)]
struct Latest(Cell<u64>);

impl Latest {
    /// A number for a new request, which makes every earlier one out of date.
    fn next(&self) -> u64 {
        self.0.set(self.0.get() + 1);
        self.0.get()
    }

    fn is_current(&self, number: u64) -> bool {
        self.0.get() == number
    }
}

/// One action from the moment it is chosen: the toast that shows when the file is slow,
/// and Cancel, which stops reading the item as well as fetching its file.
struct Attempt {
    originals: Rc<Originals>,
    toasts: Rc<Toasts>,
    /// The file's name once the item is read, for the toast.
    name: RefCell<Option<String>>,
    /// The item's id, once known: what Cancel stops the fetch of.
    id: RefCell<Option<String>>,
    /// Which of the item's files is fetched.
    which: Which,
    cancelled: Cell<bool>,
    stop: RefCell<Option<oneshot::Sender<()>>>,
    toast: RefCell<Option<adw::Toast>>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl Attempt {
    /// Starts the second after which the toast shows; the receiver says when Cancel was
    /// pressed.
    fn start(
        actions: &ItemActions,
        which: Which,
        id: Option<String>,
        name: Option<String>,
    ) -> (Rc<Attempt>, oneshot::Receiver<()>) {
        let (stop, stopped) = oneshot::channel();
        let attempt = Rc::new(Attempt {
            originals: actions.originals.clone(),
            toasts: actions.toasts.clone(),
            name: RefCell::new(name),
            id: RefCell::new(id),
            which,
            cancelled: Cell::new(false),
            stop: RefCell::new(Some(stop)),
            toast: RefCell::new(None),
            timer: RefCell::new(None),
        });
        let weak = Rc::downgrade(&attempt);
        let due = glib::timeout_add_local_once(TOAST_AFTER, move || {
            if let Some(attempt) = weak.upgrade() {
                attempt.timer.borrow_mut().take();
                attempt.show();
            }
        });
        *attempt.timer.borrow_mut() = Some(due);
        (attempt, stopped)
    }

    fn show(self: &Rc<Self>) {
        let name = self.name.borrow().clone();
        let toast = adw::Toast::builder()
            .title(strings::getting_file(toast_name(name.as_deref())))
            .button_label(strings::cancel())
            .timeout(0)
            .use_markup(false)
            .build();
        let weak = Rc::downgrade(self);
        toast.connect_button_clicked(move |_| {
            if let Some(attempt) = weak.upgrade() {
                attempt.cancel();
            }
        });
        self.toasts.add_progress(toast.clone());
        *self.toast.borrow_mut() = Some(toast);
    }

    /// Cancel: ends the wait for the item and stops the file's fetch.
    fn cancel(&self) {
        self.cancelled.set(true);
        if let Some(stop) = self.stop.borrow_mut().take() {
            let _ = stop.send(());
        }
        let id = self.id.borrow().clone();
        if let Some(id) = id {
            self.originals.cancel(&id, self.which);
        }
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.get_mut().take() {
            timer.remove();
        }
        if let Some(toast) = self.toast.get_mut().take() {
            toast.dismiss();
        }
    }
}

/// The file `which` of `item`, if it has one.
fn source(item: &ViewerItem, which: Which) -> Option<Source<'_>> {
    match which {
        Which::Shown => item.file.as_ref().map(Source::from),
        Which::Original => item.original.as_ref().map(Source::from),
    }
}

/// The window's item actions.
pub struct ItemActions {
    core: Arc<HoardCore>,
    originals: Rc<Originals>,
    toasts: Rc<Toasts>,
    copies: Latest,
}

impl ItemActions {
    pub fn new(
        core: Arc<HoardCore>,
        originals: Rc<Originals>,
        toasts: Rc<Toasts>,
    ) -> Rc<ItemActions> {
        Rc::new(ItemActions {
            core,
            originals,
            toasts,
            copies: Latest::default(),
        })
    }

    /// Stops every fetch under way: the window closes or the app quits.
    pub fn stop_fetches(&self) {
        self.originals.cancel_all();
    }

    pub fn do_verb(self: &Rc<Self>, verb: Verb, target: Target) {
        match verb {
            Verb::Copy => self.copy(target),
            Verb::OpenWith => self.open_with(target, Which::Shown),
            Verb::OpenOriginalWith => self.open_with(target, Which::Original),
        }
    }

    /// Puts the item on the clipboard: a picture as a picture and as a file, anything
    /// else as a file. A Copy that a newer one has replaced by the time its file is
    /// there puts nothing and says nothing.
    pub fn copy(self: &Rc<Self>, target: Target) {
        let this = self.clone();
        let number = self.copies.next();
        glib::spawn_future_local(async move {
            let Some((item, path)) = this.fetched_file(target, Which::Shown).await else {
                return;
            };
            if !this.copies.is_current(number) {
                return;
            }
            let put = this.put_on_clipboard(&item, &path).await;
            // Decoding takes a moment too.
            if put && this.copies.is_current(number) {
                this.toasts
                    .add(adw::Toast::new(strings::copied_to_clipboard()));
            }
        });
    }

    /// Hands the file `which` to the system's app chooser.
    pub fn open_with(self: &Rc<Self>, target: Target, which: Which) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            let Some((_, path)) = this.fetched_file(target, which).await else {
                return;
            };
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&path)));
            launcher.set_always_ask(true);
            let window = this.toasts.overlay().root().and_downcast::<gtk::Window>();
            match launcher.launch_future(window.as_ref()).await {
                Ok(()) => {}
                // The person closed the chooser.
                Err(error) if error.matches(gtk::DialogError::Dismissed) => {}
                Err(error) => {
                    eprintln!("hoard-gnome: could not open the file: {error}");
                    this.toasts
                        .add(adw::Toast::new(strings::could_not_open_file()));
                }
            }
        });
    }

    /// The item and the path of its file `which`, fetched if need be. The toast with
    /// Cancel covers the whole wait, reading the item included; a failure says so (an
    /// item with no such file included), and Cancel says nothing.
    async fn fetched_file(
        self: &Rc<Self>,
        target: Target,
        which: Which,
    ) -> Option<(ViewerItem, PathBuf)> {
        let (attempt, stopped) = match &target {
            Target::Item(item) => Attempt::start(
                self,
                which,
                Some(item.id.clone()),
                source(item, which).and_then(|file| file.file_name.map(str::to_owned)),
            ),
            Target::Id(_) => Attempt::start(self, which, None, None),
        };
        let item = match target {
            Target::Item(item) => Some(*item),
            Target::Id(id) => {
                let read = std::pin::pin!(read_item(&self.core, &id));
                match futures_util::future::select(read, stopped).await {
                    futures_util::future::Either::Left((item, _)) => item,
                    // Cancelled while reading.
                    futures_util::future::Either::Right(_) => return None,
                }
            }
        };
        if attempt.cancelled.get() {
            return None;
        }
        let Some(item) = item else {
            self.failed();
            return None;
        };
        let Some(file) = source(&item, which) else {
            self.failed();
            return None;
        };
        *attempt.name.borrow_mut() = file.file_name.map(str::to_owned);
        *attempt.id.borrow_mut() = Some(item.id.clone());
        let fetch = self.originals.get(&item.id, which, file);
        match fetch.await {
            Outcome::Ready(path) => Some((item, path)),
            Outcome::Failed => {
                self.failed();
                None
            }
            Outcome::Cancelled => None,
        }
    }

    fn failed(&self) {
        self.toasts
            .add(adw::Toast::new(strings::could_not_get_file()));
    }

    /// A picture as a texture, decoded off the main thread, and the file; the rest as
    /// the file alone.
    async fn put_on_clipboard(&self, item: &ViewerItem, path: &Path) -> bool {
        let mut providers = Vec::new();
        if shown::is_picture(item.kind) {
            let at = path.to_owned();
            match gio::spawn_blocking(move || gdk::Texture::from_filename(at)).await {
                Ok(Ok(texture)) => {
                    providers.push(gdk::ContentProvider::for_value(&texture.to_value()));
                }
                Ok(Err(error)) => {
                    eprintln!("hoard-gnome: a picture could not be decoded to copy: {error}");
                }
                Err(_) => {}
            }
        }
        let files = gdk::FileList::from_array(&[gio::File::for_path(path)]);
        providers.push(gdk::ContentProvider::for_value(&files.to_value()));
        let content = gdk::ContentProvider::new_union(&providers);
        // A clipboard that refuses is logged and not told as a success.
        match self
            .toasts
            .overlay()
            .clipboard()
            .set_content(Some(&content))
        {
            Ok(()) => true,
            Err(error) => {
                eprintln!("hoard-gnome: the clipboard did not take the item: {error}");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::grid::ItemKind;
    use hoard_core::http::{HttpMethod, HttpRequest};
    use hoard_core::viewer::{ViewerFile, ViewerOriginal};

    fn request(url: &str) -> HttpRequest {
        HttpRequest::new(HttpMethod::Get, url.to_owned())
    }

    fn item(original: Option<ViewerOriginal>) -> ViewerItem {
        ViewerItem {
            id: "1".to_owned(),
            kind: ItemKind::Image,
            title: None,
            thumbnail: None,
            file: Some(ViewerFile {
                request: request("http://x/shown"),
                file_name: Some("a.png".to_owned()),
                media_type: Some("image/png".to_owned()),
                type_name: None,
                size: 1,
                width: None,
                height: None,
                duration_ms: None,
            }),
            subtitles: Vec::new(),
            cover: None,
            original,
            in_inbox: None,
            trashed: None,
            sensitive: None,
        }
    }

    #[test]
    fn each_of_an_items_files_has_its_own_request() {
        let converted = item(Some(ViewerOriginal {
            request: request("http://x/original"),
            file_name: Some("a.jxl".to_owned()),
            media_type: Some("image/jxl".to_owned()),
            type_name: None,
            size: 2,
        }));
        let url = |item, which| source(item, which).map(|file| file.request.url.clone());
        assert_eq!(
            url(&converted, Which::Shown).as_deref(),
            Some("http://x/shown")
        );
        assert_eq!(
            url(&converted, Which::Original).as_deref(),
            Some("http://x/original")
        );
        assert_eq!(url(&item(None), Which::Original), None);
    }

    #[test]
    fn a_newer_request_replaces_the_older() {
        let latest = Latest::default();
        let first = latest.next();
        assert!(latest.is_current(first));
        let second = latest.next();
        assert!(!latest.is_current(first));
        assert!(latest.is_current(second));
    }
}
