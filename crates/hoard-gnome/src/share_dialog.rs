//! Share With Other Devices: the switch, the addresses and the code that adds a device
//! (docs/design/gnome-screens.md, Share With Other Devices).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::glib;
use hoard_core::listener::ListenerError;
use hoard_core::sharing::{
    CodeView, SharingError, SharingFailure, SharingListener, SharingModel, SharingState,
};

use crate::qr;
use crate::sharing::{self, Card, Flip, Rows};
use crate::strings;

/// The dialog's width, in application pixels; its height is its content's, and the
/// content scrolls where the window is shorter.
const WIDTH: i32 = 520;

/// The card's pages.
const WORKING: &str = "working";
const READY: &str = "ready";
const FAILED: &str = "failed";

/// The code's place: the square, or the sentence for a link too long for one.
const CODE: &str = "code";
const TOO_LONG: &str = "too-long";

/// What the model tells the main loop.
enum Told {
    Change(SharingState),
    Added(String),
}

/// Sends the model's calls, made on a core thread, to the main loop.
struct ToldSender(futures_channel::mpsc::UnboundedSender<Told>);

impl SharingListener for ToldSender {
    fn on_change(&self, state: SharingState) -> Result<(), ListenerError> {
        // The receiver is gone only when the dialog is.
        let _ = self.0.unbounded_send(Told::Change(state));
        Ok(())
    }

    fn on_device_added(&self, device_name: String) -> Result<(), ListenerError> {
        let _ = self.0.unbounded_send(Told::Added(device_name));
        Ok(())
    }
}

/// The open dialog.
pub struct ShareDialog {
    inner: Rc<Inner>,
}

struct Inner {
    model: Arc<SharingModel>,
    watch_id: Cell<u64>,
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
    switch: adw::SwitchRow,
    /// True while the dialog sets the switch, so that its handler stays quiet.
    setting: Cell<bool>,
    group: adw::PreferencesGroup,
    address_rows: RefCell<Vec<adw::ActionRow>>,
    /// What those rows are, so that they are rebuilt only when that changes.
    rows: RefCell<Rows>,
    failure_row: adw::ActionRow,
    failure_in_group: Cell<bool>,
    off_page: gtk::Box,
    add_group: adw::PreferencesGroup,
    card: gtk::Stack,
    qr: qr::Code,
    code_place: gtk::Stack,
    shown_link: RefCell<Option<String>>,
    expires: gtk::Label,
    /// When the shown code runs out, in milliseconds since the epoch.
    expires_at: Cell<i64>,
    state: RefCell<SharingState>,
    /// What the person asked of the switch, until the told states show the answer.
    flip: RefCell<Flip>,
    /// A New Code or Try Again that got no answer.
    code_failed: Cell<bool>,
    /// That one's error, when the core could not run it.
    code_error: RefCell<Option<String>>,
    /// The reason under "Couldn't make a code".
    failed_reason: gtk::Label,
    /// A failure the model does not hold: one of the commands, or the start-up reopen.
    extra: RefCell<Option<SharingFailure>>,
    on_change: Box<dyn Fn(&SharingState)>,
    on_flipped: Box<dyn Fn(&SharingState)>,
    /// The width the dialog's height was last measured for.
    fitted_width: Cell<i32>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn spinner() -> adw::Spinner {
    adw::Spinner::builder()
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build()
}

impl ShareDialog {
    /// Builds the dialog over `model` and starts watching it. `failure` is shown until
    /// the switch is next used; `on_change` is given each state the model tells and
    /// `on_flipped` the result of each flip of the switch.
    pub fn new(
        model: Arc<SharingModel>,
        failure: Option<SharingFailure>,
        on_change: impl Fn(&SharingState) + 'static,
        on_flipped: impl Fn(&SharingState) + 'static,
    ) -> ShareDialog {
        let switch = adw::SwitchRow::builder()
            .title(strings::share_on_network())
            .subtitle(strings::share_on_network_subtitle())
            .build();
        let group = adw::PreferencesGroup::new();
        group.add(&switch);

        let failure_row = adw::ActionRow::builder()
            .title(strings::sharing_failed())
            .css_classes(["error"])
            .build();
        failure_row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));

        // A plain box, not an `AdwStatusPage`, which scrolls inside its own scroller and
        // clips the description at this height.
        let off_page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .valign(gtk::Align::Center)
            .vexpand(true)
            .margin_top(24)
            .margin_bottom(24)
            .build();
        off_page.append(
            &gtk::Image::builder()
                .icon_name("phone-symbolic")
                .pixel_size(96)
                .css_classes(["dim-label"])
                .build(),
        );
        off_page.append(
            &gtk::Label::builder()
                .label(strings::only_this_computer())
                .css_classes(["title-1"])
                .wrap(true)
                .justify(gtk::Justification::Center)
                .build(),
        );
        off_page.append(
            &gtk::Label::builder()
                .label(strings::only_this_computer_description())
                .wrap(true)
                .justify(gtk::Justification::Center)
                .build(),
        );

        let qr = qr::Code::new();
        let expires = gtk::Label::builder().css_classes(["dim-label"]).build();
        let copy_link = gtk::Button::with_label(strings::copy_link());
        let new_code = gtk::Button::with_label(strings::new_code());
        let buttons = gtk::Box::builder()
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        buttons.append(&copy_link);
        buttons.append(&new_code);
        let ready = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();
        let too_long = gtk::Label::builder()
            .label(strings::code_too_long())
            .wrap(true)
            .max_width_chars(30)
            // Never narrower than the code, whose place it takes.
            .width_request(qr::SIZE)
            .justify(gtk::Justification::Center)
            .build();
        // As tall as the square whichever it holds, so the card keeps its height.
        let code_place = gtk::Stack::builder().vhomogeneous(true).build();
        code_place.add_named(qr.widget(), Some(CODE));
        code_place.add_named(&too_long, Some(TOO_LONG));
        ready.append(&code_place);
        ready.append(&expires);
        ready.append(&buttons);

        let failed_title = gtk::Label::builder()
            .label(strings::code_failed())
            .css_classes(["title-3"])
            .build();
        let failed_reason = gtk::Label::builder()
            .label(strings::code_failed_reason())
            .css_classes(["dim-label"])
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .justify(gtk::Justification::Center)
            .selectable(true)
            .build();
        let try_again = gtk::Button::builder()
            .label(strings::try_again())
            .halign(gtk::Align::Center)
            .css_classes(["suggested-action"])
            .build();
        let failed = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .valign(gtk::Align::Center)
            .build();
        failed.append(&failed_title);
        failed.append(&failed_reason);
        failed.append(&try_again);

        let card = gtk::Stack::builder()
            .hhomogeneous(true)
            .vhomogeneous(true)
            .build();
        card.add_named(&spinner(), Some(WORKING));
        card.add_named(&ready, Some(READY));
        card.add_named(&failed, Some(FAILED));
        let card_box = gtk::Box::builder()
            .css_classes(["card"])
            .margin_top(6)
            .build();
        card.set_margin_top(18);
        card.set_margin_bottom(18);
        card.set_margin_start(18);
        card.set_margin_end(18);
        card.set_hexpand(true);
        card_box.append(&card);
        let add_group = adw::PreferencesGroup::builder()
            .title(strings::add_a_device())
            .description(strings::add_a_device_description())
            .build();
        add_group.add(&card_box);

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(24)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&group);
        content.append(&off_page);
        content.append(&add_group);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&scrolled));
        // An empty bar that reports the width the dialog gets, so the height is
        // measured for it.
        let width_watch = gtk::DrawingArea::builder()
            .content_height(0)
            .hexpand(true)
            .build();
        toolbar.add_bottom_bar(&width_watch);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&toolbar));
        let dialog = adw::Dialog::builder()
            .title(strings::share_with_other_devices())
            .content_width(WIDTH)
            .child(&toasts)
            .focus_widget(&switch)
            .build();

        let inner = Rc::new(Inner {
            model: model.clone(),
            watch_id: Cell::new(0),
            dialog,
            toasts,
            switch: switch.clone(),
            setting: Cell::new(false),
            group,
            address_rows: RefCell::new(Vec::new()),
            rows: RefCell::default(),
            failure_row,
            failure_in_group: Cell::new(false),
            off_page,
            add_group,
            card,
            qr,
            code_place,
            shown_link: RefCell::new(None),
            expires,
            expires_at: Cell::new(0),
            state: RefCell::new(model.state()),
            flip: RefCell::default(),
            code_failed: Cell::new(false),
            code_error: RefCell::new(None),
            failed_reason,
            extra: RefCell::new(failure),
            on_change: Box::new(on_change),
            on_flipped: Box::new(on_flipped),
            fitted_width: Cell::new(0),
        });

        let weak = Rc::downgrade(&inner);
        switch.connect_active_notify({
            let weak = weak.clone();
            move |row| {
                if let Some(inner) = weak.upgrade()
                    && !inner.setting.get()
                {
                    inner.flip(row.is_active());
                }
            }
        });
        copy_link.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.copy_link();
                }
            }
        });
        for button in [&new_code, &try_again] {
            button.connect_clicked({
                let weak = weak.clone();
                move |_| {
                    if let Some(inner) = weak.upgrade() {
                        inner.new_code();
                    }
                }
            });
        }

        let (send, mut told) = futures_channel::mpsc::unbounded();
        glib::spawn_future_local({
            let weak = weak.clone();
            async move {
                while let Some(told) = told.next().await {
                    let Some(inner) = weak.upgrade() else { return };
                    match told {
                        Told::Change(state) => inner.apply(state),
                        Told::Added(name) => {
                            // A device's name is not markup.
                            let toast = adw::Toast::new(&strings::device_added(&name));
                            toast.set_use_markup(false);
                            inner.toasts.add_toast(toast);
                        }
                    }
                }
            }
        });
        // The countdown: the minutes left, once a second while the dialog is open.
        glib::timeout_add_seconds_local(1, {
            let weak = weak.clone();
            move || match weak.upgrade() {
                Some(inner) if inner.watch_id.get() != 0 => {
                    inner.show_minutes();
                    glib::ControlFlow::Continue
                }
                _ => glib::ControlFlow::Break,
            }
        });
        inner.dialog.connect_closed({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    let id = inner.watch_id.replace(0);
                    if id != 0 {
                        inner.model.unwatch(id);
                    }
                }
            }
        });
        width_watch.connect_resize({
            let weak = weak.clone();
            move |_, width, _| {
                let Some(inner) = weak.upgrade() else { return };
                if inner.fitted_width.replace(width) != width {
                    // Not while the dialog is being allocated.
                    let weak = Rc::downgrade(&inner);
                    glib::idle_add_local_once(move || {
                        if let Some(inner) = weak.upgrade() {
                            inner.fit();
                        }
                    });
                }
            }
        });
        inner.watch_id.set(model.watch(Arc::new(ToldSender(send))));
        inner.draw();
        ShareDialog { inner }
    }

    pub fn dialog(&self) -> &adw::Dialog {
        &self.inner.dialog
    }
}

impl Inner {
    /// The model told `state`: it is passed on and drawn.
    fn apply(self: &Rc<Self>, state: SharingState) {
        (self.on_change)(&state);
        self.change_flip(|flip| {
            flip.told(&state);
            *self.state.borrow_mut() = state;
        });
    }

    /// Makes `change` to the flip and draws; the focus goes back to the switch once the
    /// flip is over.
    fn change_flip(self: &Rc<Self>, change: impl FnOnce(&mut Flip)) {
        let ended = {
            let mut flip = self.flip.borrow_mut();
            let was_pending = flip.pending().is_some();
            change(&mut flip);
            was_pending && flip.pending().is_none()
        };
        self.draw();
        if ended {
            self.switch.grab_focus();
        }
    }

    /// The person flipped the switch to `on`: asks the model. What it becomes is told to
    /// the listener.
    fn flip(self: &Rc<Self>, on: bool) {
        self.extra.borrow_mut().take();
        self.change_flip(|flip| flip.ask(on));
        let inner = self.clone();
        glib::spawn_future_local(async move {
            match inner.model.set_sharing(on).await {
                Ok(state) => {
                    (inner.on_flipped)(&state);
                    inner.change_flip(|flip| flip.answered(state.on));
                }
                Err(error) => {
                    inner.fail(&error);
                    inner.change_flip(Flip::failed);
                }
            }
        });
    }

    /// New Code and Try Again.
    fn new_code(self: &Rc<Self>) {
        self.code_failed.set(false);
        self.code_error.replace(None);
        let inner = self.clone();
        glib::spawn_future_local(async move {
            if let Err(error) = inner.model.new_code().await {
                inner.code_failed.set(true);
                inner.code_error.replace(Some(error.to_string()));
            }
            inner.draw();
        });
    }

    fn fail(&self, error: &SharingError) {
        *self.extra.borrow_mut() = Some(SharingFailure::Failed {
            detail: error.to_string(),
        });
    }

    fn copy_link(&self) {
        if let CodeView::Ready { link, .. } = &self.state.borrow().code {
            self.dialog.clipboard().set_text(link);
            self.toasts
                .add_toast(adw::Toast::new(strings::link_copied()));
        }
    }

    /// The countdown's text for the shown code.
    fn show_minutes(&self) {
        let left = sharing::minutes_left(self.expires_at.get(), now_ms()).max(1);
        self.expires
            .set_label(&strings::code_expires(u64::from(left)));
    }

    /// Shows the told state, and what the person asked of the switch while it does not
    /// show the answer yet, then fits the dialog's height to it.
    fn draw(self: &Rc<Self>) {
        self.lay_out();
        self.fit();
    }

    /// Makes the dialog as tall as its content at the width it has: the dialog keeps
    /// one height, measured at its full width, which in a narrow window or a bottom
    /// sheet is too short for the wrapped text.
    fn fit(&self) {
        let width = match self.toasts.width() {
            0 => WIDTH,
            width => width,
        };
        let (_, natural, _, _) = self.toasts.measure(gtk::Orientation::Vertical, width);
        if self.dialog.content_height() != natural {
            self.dialog.set_content_height(natural);
        }
    }

    fn lay_out(self: &Rc<Self>) {
        let state = self.state.borrow().clone();
        let pending = self.flip.borrow().pending();
        let layout = sharing::layout(
            state.on,
            state.changing,
            !state.addresses.is_empty(),
            pending,
        );
        let on = layout.on;
        self.setting.set(true);
        self.switch.set_active(on);
        self.setting.set(false);
        self.switch.set_sensitive(layout.sensitive);

        let rows = Rows::of(layout, &state.addresses);
        if *self.rows.borrow() != rows {
            self.build_rows(rows);
        }

        let failure = if layout.spinner_row || pending.is_some() {
            None
        } else {
            self.extra.borrow().clone().or(state.failure.clone())
        };
        match failure {
            Some(failure) => {
                self.failure_row
                    .set_subtitle(&glib::markup_escape_text(&sharing::failure_reason(
                        &failure,
                    )));
                if !self.failure_in_group.replace(true) {
                    self.group.add(&self.failure_row);
                }
            }
            None => self.remove_failure_row(),
        }

        self.off_page.set_visible(!on);
        self.add_group.set_visible(on);
        if !on {
            return;
        }
        let settled = state.on && !state.changing && pending.is_none();
        match sharing::card(settled, &state.code, self.code_failed.get()) {
            Card::Ready => {
                if let CodeView::Ready { link, expires_at } = &state.code {
                    self.expires_at.set(*expires_at);
                    self.show_minutes();
                    if self.shown_link.borrow().as_deref() != Some(link) {
                        let modules = qr::modules(link);
                        let place = if modules.is_some() { CODE } else { TOO_LONG };
                        self.code_place.set_visible_child_name(place);
                        self.qr.show(modules);
                        *self.shown_link.borrow_mut() = Some(link.clone());
                    }
                }
                self.card.set_visible_child_name(READY);
            }
            Card::Failed => {
                let failed_here = self.code_error.borrow();
                self.failed_reason.set_label(&sharing::code_failure_reason(
                    &state.code,
                    failed_here.as_deref().filter(|_| self.code_failed.get()),
                ));
                self.card.set_visible_child_name(FAILED);
            }
            Card::Working => self.card.set_visible_child_name(WORKING),
        }
    }

    /// Replaces the Address rows with `rows`. The failure row goes with them, to be added
    /// again after the new ones.
    fn build_rows(self: &Rc<Self>, rows: Rows) {
        self.remove_failure_row();
        for row in self.address_rows.borrow_mut().drain(..) {
            self.group.remove(&row);
        }
        let built: Vec<adw::ActionRow> = match &rows {
            Rows::None => Vec::new(),
            Rows::Spinner => {
                let row = adw::ActionRow::builder()
                    .title(strings::address())
                    .css_classes(["property"])
                    .build();
                row.add_suffix(&spinner());
                vec![row]
            }
            Rows::Addresses(addresses) => addresses
                .iter()
                .map(|address| self.address_row(address))
                .collect(),
        };
        for row in &built {
            self.group.add(row);
        }
        *self.address_rows.borrow_mut() = built;
        *self.rows.borrow_mut() = rows;
    }

    fn remove_failure_row(&self) {
        if self.failure_in_group.replace(false) {
            self.group.remove(&self.failure_row);
        }
    }

    /// An Address row for `address` with its Copy button.
    fn address_row(self: &Rc<Self>, address: &str) -> adw::ActionRow {
        let shown = sharing::address_shown(address).to_owned();
        let row = adw::ActionRow::builder()
            .title(strings::address())
            .subtitle(glib::markup_escape_text(&shown))
            .subtitle_selectable(true)
            .css_classes(["property"])
            .build();
        let copy = gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .tooltip_text(strings::copy())
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let weak: Weak<Inner> = Rc::downgrade(self);
        copy.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.dialog.clipboard().set_text(&shown);
                inner
                    .toasts
                    .add_toast(adw::Toast::new(strings::address_copied()));
            }
        });
        row.add_suffix(&copy);
        row
    }
}
