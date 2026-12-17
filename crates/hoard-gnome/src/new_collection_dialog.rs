//! New Collection: a small dialog laid out as an alert that asks for a name and makes a
//! regular collection (docs/design/gnome-screens.md, Making a collection).
//!
//! It is not an `AdwAlertDialog`, which closes on any answer and could not stay open for
//! a refusal.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::glib;
use hoard_core::shell::{ShellCollection, ShellModel};

use crate::new_collection::{self, Where};
use crate::strings;

/// Told the collection made and where it was made, once the dialog has closed.
pub type Made = Box<dyn Fn(ShellCollection, Where)>;

struct Dialog {
    dialog: adw::Dialog,
    entry: adw::EntryRow,
    reason: gtk::Label,
    create: gtk::Button,
    create_label: gtk::Label,
    spinner: adw::Spinner,
    model: Arc<ShellModel>,
    at: Where,
    made: Made,
    /// Whether the library is being asked.
    working: Cell<bool>,
    closed: Cell<bool>,
}

/// Opens the dialog over `window` to make a collection `at` the place given.
pub fn present(window: &adw::ApplicationWindow, model: Arc<ShellModel>, at: Where, made: Made) {
    let dialog = Dialog::new(model, at, made);
    // The one strong owner: it lives until the dialog is closed, and every handler holds
    // the dialog weakly; the future that asks the library holds it only while it runs.
    let owner = RefCell::new(Some(dialog.clone()));
    dialog.dialog.connect_closed({
        let weak = Rc::downgrade(&dialog);
        move |_| {
            if let Some(dialog) = weak.upgrade() {
                dialog.closed.set(true);
            }
            owner.borrow_mut().take();
        }
    });
    dialog.dialog.present(Some(window));
}

impl Dialog {
    fn new(model: Arc<ShellModel>, at: Where, made: Made) -> Rc<Dialog> {
        let heading = gtk::Label::builder()
            .label(strings::new_collection())
            .css_classes(["title-2"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let line = gtk::Label::builder()
            .label(new_collection::where_line(&at))
            .css_classes(["dim-label"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let entry = adw::EntryRow::builder()
            .title(strings::name_field())
            .build();
        let group = adw::PreferencesGroup::new();
        group.add(&entry);
        let reason = gtk::Label::builder()
            .css_classes(["error"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .visible(false)
            .build();

        let cancel = gtk::Button::with_label(strings::cancel());
        let create_label = gtk::Label::new(Some(strings::create()));
        let create = gtk::Button::builder()
            .child(&create_label)
            .css_classes(["suggested-action"])
            .sensitive(false)
            .build();
        let spinner = adw::Spinner::new();
        let buttons = gtk::Box::builder()
            .spacing(12)
            .homogeneous(true)
            .margin_top(12)
            .build();
        buttons.append(&cancel);
        buttons.append(&create);

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();
        content.append(&heading);
        content.append(&line);
        content.append(&group);
        content.append(&reason);
        content.append(&buttons);

        let dialog = adw::Dialog::builder()
            .content_width(360)
            .child(&content)
            .focus_widget(&entry)
            .build();

        let this = Rc::new(Dialog {
            dialog: dialog.clone(),
            entry: entry.clone(),
            reason,
            create: create.clone(),
            create_label,
            spinner,
            model,
            at,
            made,
            working: Cell::new(false),
            closed: Cell::new(false),
        });

        cancel.connect_clicked({
            let dialog = dialog.downgrade();
            move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
            }
        });
        create.connect_clicked({
            let weak = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.ask();
                }
            }
        });
        entry.connect_entry_activated({
            let weak = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.ask();
                }
            }
        });
        entry.connect_changed({
            let weak = Rc::downgrade(&this);
            move |entry| {
                if let Some(this) = weak.upgrade() {
                    this.reason.set_visible(false);
                    this.create
                        .set_sensitive(new_collection::can_create(&entry.text()));
                }
            }
        });
        this
    }

    /// Asks the library to make the collection, when a name is typed and it is not being
    /// asked already.
    fn ask(self: &Rc<Self>) {
        let name = self.entry.text().to_string();
        if self.working.get() || !new_collection::can_create(&name) {
            return;
        }
        self.working.set(true);
        self.reason.set_visible(false);
        self.create.set_child(Some(&self.spinner));
        self.entry.set_sensitive(false);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let answer = this
                .model
                .make_collection(name.clone(), this.at.parent())
                .await;
            this.working.set(false);
            this.create.set_child(Some(&this.create_label));
            this.entry.set_sensitive(true);
            this.entry.grab_focus();
            match answer {
                Ok(made) => {
                    // Closed while it was asked: the collection is made, and the person
                    // has gone back to what they were doing.
                    if !this.closed.get() {
                        this.dialog.close();
                        (this.made)(made, this.at.clone());
                    }
                }
                Err(error) => {
                    this.reason
                        .set_label(&new_collection::reason(&error, &name));
                    this.reason.set_visible(true);
                }
            }
        });
    }
}
