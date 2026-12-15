//! What the tile's menu and the viewer's item menu do with an item's original: Copy and
//! Open in Another App (docs/design/gnome-screens.md, The tile's menu).
//!
//! Both need the file, which [`Originals`] fetches into the app's cache first. A fetch
//! that takes more than a second shows a toast that stays, with Cancel; a failed one
//! says so; Copy then says it copied.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use gtk::{gdk, gio, glib};
use hoard_core::libraries::HoardCore;
use hoard_core::viewer::{ViewerFile, ViewerItem, ViewerStatus};

use crate::originals::{Originals, Outcome, toast_name};
use crate::strings;
use crate::viewer::States;
use crate::viewer::shown;

/// The wait for the file after which the toast shows.
const TOAST_AFTER: Duration = Duration::from_secs(1);

/// What a menu asks of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Copy,
    OpenWith,
}

/// The item an action is for: one the viewer already has, or one named by its id (a
/// tile), which is read first.
#[derive(Clone, Debug)]
pub enum Target {
    Item(Box<ViewerItem>),
    Id(String),
}

/// The window's item actions.
pub struct ItemActions {
    core: Arc<HoardCore>,
    originals: Rc<Originals>,
    toasts: adw::ToastOverlay,
}

impl ItemActions {
    pub fn new(
        core: Arc<HoardCore>,
        originals: Rc<Originals>,
        toasts: adw::ToastOverlay,
    ) -> Rc<ItemActions> {
        Rc::new(ItemActions {
            core,
            originals,
            toasts,
        })
    }

    pub fn do_verb(self: &Rc<Self>, verb: Verb, target: Target) {
        match verb {
            Verb::Copy => self.copy(target),
            Verb::OpenWith => self.open_with(target),
        }
    }

    /// Puts the item on the clipboard: a picture as a picture and as a file, anything
    /// else as a file.
    pub fn copy(self: &Rc<Self>, target: Target) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            let Some((item, path)) = this.original(target).await else {
                return;
            };
            this.put_on_clipboard(&item, &path).await;
            this.toasts
                .add_toast(adw::Toast::new(strings::copied_to_clipboard()));
        });
    }

    /// Hands the original to the system's app chooser.
    pub fn open_with(self: &Rc<Self>, target: Target) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            let Some((_, path)) = this.original(target).await else {
                return;
            };
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&path)));
            launcher.set_always_ask(true);
            let window = this.toasts.root().and_downcast::<gtk::Window>();
            match launcher.launch_future(window.as_ref()).await {
                Ok(()) => {}
                // The person closed the chooser.
                Err(error) if error.matches(gtk::DialogError::Dismissed) => {}
                Err(error) => eprintln!("hoard-gnome: could not open the file: {error}"),
            }
        });
    }

    /// The item and the path of its original, fetched if need be; a toast says when it
    /// could not be.
    async fn original(self: &Rc<Self>, target: Target) -> Option<(ViewerItem, PathBuf)> {
        let item = match target {
            Target::Item(item) => Some(*item),
            Target::Id(id) => self.read(&id).await,
        };
        let Some(item) = item else {
            self.failed();
            return None;
        };
        let Some(file) = item.file.clone() else {
            self.failed();
            return None;
        };
        let path = self.fetch(&item.id, &file).await?;
        Some((item, path))
    }

    fn failed(&self) {
        self.toasts
            .add_toast(adw::Toast::new(strings::could_not_get_file()));
    }

    /// Reads one item by its id, through a viewer of it alone, until it is ready.
    async fn read(&self, id: &str) -> Option<ViewerItem> {
        let viewer = self.core.viewer(id.to_owned()).ok()?;
        let (send, mut states) = unbounded();
        let watch = viewer.watch(Arc::new(States(send)));
        let item = loop {
            let Some(state) = states.next().await else {
                break None;
            };
            match state.status {
                ViewerStatus::Loading => {}
                ViewerStatus::Ready => break state.item,
                ViewerStatus::Failed { .. } | ViewerStatus::Gone => break None,
            }
        };
        viewer.unwatch(watch);
        item
    }

    /// The path of the file, once it is fetched. After a second a toast with Cancel
    /// shows until the fetch ends; a failure says so.
    async fn fetch(self: &Rc<Self>, id: &str, file: &ViewerFile) -> Option<PathBuf> {
        let get = self.originals.get(id, file);
        let toast: Rc<RefCell<Option<adw::Toast>>> = Rc::default();
        let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
        let due = glib::timeout_add_local_once(TOAST_AFTER, {
            let (this, id, toast, timer) =
                (self.clone(), id.to_owned(), toast.clone(), timer.clone());
            let name = toast_name(file.file_name.as_deref()).to_owned();
            move || {
                timer.borrow_mut().take();
                let shown = adw::Toast::builder()
                    .title(strings::getting_file(&name))
                    .button_label(strings::cancel())
                    .timeout(0)
                    .build();
                shown.connect_button_clicked({
                    let (originals, id) = (this.originals.clone(), id.clone());
                    move |_| originals.cancel(&id)
                });
                this.toasts.add_toast(shown.clone());
                *toast.borrow_mut() = Some(shown);
            }
        });
        *timer.borrow_mut() = Some(due);
        let outcome = get.await;
        if let Some(timer) = timer.borrow_mut().take() {
            timer.remove();
        }
        if let Some(toast) = toast.borrow_mut().take() {
            toast.dismiss();
        }
        match outcome {
            Outcome::Ready(path) => Some(path),
            Outcome::Failed => {
                self.failed();
                None
            }
            Outcome::Cancelled => None,
        }
    }

    /// A picture as a texture, decoded off the main thread, and the file; the rest as
    /// the file alone.
    async fn put_on_clipboard(&self, item: &ViewerItem, path: &Path) {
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
        if let Err(error) = self.toasts.clipboard().set_content(Some(&content)) {
            eprintln!("hoard-gnome: the clipboard did not take the item: {error}");
        }
    }
}
