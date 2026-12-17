//! The progress of adding as the window shows it: the foot of the sidebar over 700 sp,
//! the header's button with its ring under it, and the list both open
//! (docs/design/gnome-screens.md, Progress). What they say is `progress.rs`'s.

use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use hoard_core::upload_queue::{UploadListState, UploadQueue, UploadRow};

use crate::progress::{self, Indicator, RowEnd};
use crate::search::Width;
use crate::strings;

/// The list's width, less where the window is narrower.
const LIST_WIDTH: i32 = 390;

/// The room left at the window's sides.
const LIST_MARGIN: i32 = 24;

/// The ring's size in the header.
const RING: i32 = 16;

/// How often the foot's bar pulses while the files are finishing up.
const PULSE_EVERY: Duration = Duration::from_millis(100);

/// What is drawn in the ring.
#[derive(Default)]
struct Drawn {
    fraction: Cell<f64>,
    finishing: Cell<bool>,
    /// The turn of the gap while finishing, in radians.
    turn: Cell<f64>,
}

/// The ring: a track and an arc of the fraction sent, or a circle with a gap that turns.
fn ring(drawn: &Rc<Drawn>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(RING)
        .content_height(RING)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .build();
    area.set_draw_func({
        let drawn = drawn.clone();
        move |area, cr, width, height| {
            let colour = area.color();
            let (centre_x, centre_y) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
            let line = 2.0;
            let radius = f64::from(width.min(height)) / 2.0 - line / 2.0;
            cr.set_line_width(line);
            cr.set_source_rgba(
                f64::from(colour.red()),
                f64::from(colour.green()),
                f64::from(colour.blue()),
                f64::from(colour.alpha()) * 0.3,
            );
            cr.arc(centre_x, centre_y, radius, 0.0, TAU);
            let _ = cr.stroke();
            cr.set_source_rgba(
                f64::from(colour.red()),
                f64::from(colour.green()),
                f64::from(colour.blue()),
                f64::from(colour.alpha()),
            );
            let (from, to) = if drawn.finishing.get() {
                // All but a gap of a sixth.
                let start = drawn.turn.get();
                (start, start + TAU * 5.0 / 6.0)
            } else {
                (
                    -FRAC_PI_2,
                    -FRAC_PI_2 + TAU * drawn.fraction.get().clamp(0.0, 1.0),
                )
            };
            if to > from {
                cr.arc(centre_x, centre_y, radius, from, to);
                let _ = cr.stroke();
            }
        }
    });
    area
}

/// What stands at the end of a row.
fn row_end(
    end: RowEnd,
    on_cancel: impl Fn() + 'static,
    on_try_again: impl Fn() + 'static,
    on_show: impl Fn() + 'static,
) -> Option<gtk::Widget> {
    let flat_button = |label: &str| {
        gtk::Button::builder()
            .label(label)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build()
    };
    let cancel = || {
        let button = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(strings::cancel())
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        button.connect_clicked(move |_| on_cancel());
        button
    };
    match end {
        RowEnd::Cancel => Some(cancel().upcast()),
        RowEnd::Spinner => Some(adw::Spinner::new().upcast()),
        RowEnd::SpinnerAndCancel => {
            let both = gtk::Box::builder()
                .spacing(6)
                .valign(gtk::Align::Center)
                .build();
            both.append(&adw::Spinner::new());
            both.append(&cancel());
            Some(both.upcast())
        }
        RowEnd::Added => Some(gtk::Image::from_icon_name("object-select-symbolic").upcast()),
        RowEnd::Show => {
            let button = flat_button(strings::show());
            button.connect_clicked(move |_| on_show());
            Some(button.upcast())
        }
        RowEnd::TryAgain => {
            let button = flat_button(strings::try_again());
            button.connect_clicked(move |_| on_try_again());
            Some(button.upcast())
        }
        RowEnd::Nothing => None,
    }
}

/// The foot, the header's button and the list.
pub struct Progress {
    window: adw::ApplicationWindow,
    /// The header's title, which gives way to the button in the narrowest window.
    title: adw::WindowTitle,
    foot: gtk::Button,
    foot_warning: gtk::Box,
    foot_warning_line: gtk::Label,
    foot_progress: gtk::Box,
    foot_line: gtk::Label,
    foot_detail: gtk::Label,
    foot_bar: gtk::ProgressBar,
    header: gtk::MenuButton,
    header_pages: gtk::Stack,
    drawn: Rc<Drawn>,
    ring: gtk::DrawingArea,
    popover: gtk::Popover,
    panel: gtk::Box,
    head: gtk::Label,
    cancel_all: gtk::Button,
    list: gtk::ListBox,
    state: RefCell<UploadListState>,
    /// The rows as the list holds them.
    rows: RefCell<Vec<(UploadRow, adw::ActionRow)>>,
    uploads: RefCell<Option<Arc<UploadQueue>>>,
    width: Cell<Width>,
    /// Whether the list hangs from the foot (true) or the header's button (false).
    attached: Cell<Option<bool>>,
    pulse: RefCell<Option<glib::SourceId>>,
    turn: RefCell<Option<gtk::TickCallbackId>>,
    /// Told the id of an item to show by itself.
    on_show: Box<dyn Fn(String)>,
}

impl Progress {
    /// Builds the widgets, none of them shown. `on_show` is called with an item's id when
    /// a row asks for it to be shown; the list is closed first.
    pub fn new(
        window: &adw::ApplicationWindow,
        title: &adw::WindowTitle,
        on_show: impl Fn(String) + 'static,
    ) -> Rc<Progress> {
        let foot_warning_line = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        let foot_warning = gtk::Box::builder().spacing(8).visible(false).build();
        foot_warning.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        foot_warning.append(&foot_warning_line);
        let foot_line = gtk::Label::builder().xalign(0.0).build();
        let foot_detail = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["dim-label"])
            .visible(false)
            .build();
        let foot_bar = gtk::ProgressBar::new();
        let foot_progress = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .build();
        foot_progress.append(&foot_line);
        foot_progress.append(&foot_detail);
        foot_progress.append(&foot_bar);
        let foot_content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        foot_content.append(&foot_warning);
        foot_content.append(&foot_progress);
        let foot = gtk::Button::builder()
            .child(&foot_content)
            .css_classes(["flat"])
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .visible(false)
            .build();

        let drawn = Rc::new(Drawn::default());
        let ring = ring(&drawn);
        let header_pages = gtk::Stack::new();
        header_pages.add_named(&ring, Some("ring"));
        header_pages.add_named(
            &gtk::Image::from_icon_name("dialog-warning-symbolic"),
            Some("warning"),
        );
        let header = gtk::MenuButton::builder()
            .child(&header_pages)
            .tooltip_text(strings::adding_files_tooltip())
            .visible(false)
            .build();

        let head = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["heading"])
            .build();
        let cancel_all = gtk::Button::builder()
            .label(strings::cancel_all())
            .css_classes(["flat"])
            .build();
        let head_row = gtk::Box::builder()
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(12)
            .margin_end(6)
            .build();
        head_row.append(&head);
        head_row.append(&cancel_all);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .max_content_height(360)
            .propagate_natural_height(true)
            .child(&list)
            .build();
        let panel = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        panel.append(&head_row);
        panel.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        panel.append(&scroll);
        let popover = gtk::Popover::builder().child(&panel).build();

        let this = Rc::new(Progress {
            window: window.clone(),
            title: title.clone(),
            foot,
            foot_warning,
            foot_warning_line,
            foot_progress,
            foot_line,
            foot_detail,
            foot_bar,
            header,
            header_pages,
            drawn,
            ring,
            popover,
            panel,
            head,
            cancel_all,
            list,
            state: RefCell::new(UploadListState {
                rows: Vec::new(),
                batch: Default::default(),
                busy: false,
            }),
            rows: RefCell::new(Vec::new()),
            uploads: RefCell::new(None),
            width: Cell::new(Width::Wide),
            attached: Cell::new(None),
            pulse: RefCell::new(None),
            turn: RefCell::new(None),
            on_show: Box::new(on_show),
        });
        this.attach(true);
        this.foot.connect_clicked({
            let this = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.open();
                }
            }
        });
        this.cancel_all.connect_clicked({
            let this = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = this.upgrade()
                    && let Some(uploads) = &*this.uploads.borrow()
                {
                    uploads.cancel_all();
                }
            }
        });
        this.popover.connect_show({
            let this = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = this.upgrade() {
                    let room = this.window.width() - LIST_MARGIN;
                    this.panel.set_width_request(LIST_WIDTH.min(room.max(0)));
                    this.fill_list();
                    this.show_head();
                }
            }
        });
        this.popover.connect_closed({
            let this = Rc::downgrade(&this);
            move |_| {
                let Some(this) = this.upgrade() else { return };
                if !progress::can_cancel_all(&this.state.borrow())
                    && let Some(uploads) = &*this.uploads.borrow()
                {
                    uploads.forget_finished();
                }
                this.show_indicator();
                this.layout();
            }
        });
        this
    }

    /// The foot, for the sidebar's bottom bar.
    pub fn foot(&self) -> &gtk::Button {
        &self.foot
    }

    /// The header's button, to be packed after the add button.
    pub fn header_button(&self) -> &gtk::MenuButton {
        &self.header
    }

    /// The upload list the rows act on, once the core is made.
    pub fn set_uploads(&self, uploads: Arc<UploadQueue>) {
        *self.uploads.borrow_mut() = Some(uploads);
    }

    /// Opens the list, if there is anything to show.
    pub fn open(&self) {
        if !self.visible() {
            return;
        }
        if self.width.get() == Width::Wide {
            self.popover.popup();
        } else {
            self.header.popup();
        }
    }

    /// The window's width changed.
    pub fn set_width(&self, width: Width) {
        self.width.set(width);
        self.layout();
    }

    /// The upload list changed.
    pub fn set_state(self: &Rc<Self>, state: &UploadListState) {
        *self.state.borrow_mut() = state.clone();
        self.show_indicator();
        self.layout();
        if self.popover.is_visible() {
            self.fill_list();
            self.show_head();
        }
    }

    /// Whether the foot or the button is there: something to say, or the list open.
    fn visible(&self) -> bool {
        self.popover.is_visible() || progress::indicator(&self.state.borrow()) != Indicator::None
    }

    /// Puts the foot or the button where the width has it, or takes it away.
    fn layout(&self) {
        let shown = self.visible();
        let wide = self.width.get() == Width::Wide;
        self.attach(wide);
        self.foot.set_visible(wide && shown);
        self.header.set_visible(!wide && shown);
        self.title
            .set_visible(!(self.width.get() == Width::Narrow && shown));
    }

    /// Hangs the list from the foot or the header's button.
    fn attach(&self, wide: bool) {
        if self.attached.get() == Some(wide) {
            return;
        }
        self.popover.popdown();
        match self.attached.get() {
            Some(true) => self.popover.unparent(),
            Some(false) => self.header.set_popover(None::<&gtk::Popover>),
            None => {}
        }
        if wide {
            self.popover.set_parent(&self.foot);
        } else {
            self.header.set_popover(Some(&self.popover));
        }
        self.attached.set(Some(wide));
    }

    /// Shows the indicator of the state in the foot and the button; with the list open and
    /// nothing to say, what they said stays.
    fn show_indicator(&self) {
        let indicator = progress::indicator(&self.state.borrow());
        if indicator == Indicator::None && self.popover.is_visible() {
            return;
        }
        self.header
            .set_tooltip_text(Some(progress::tooltip(&indicator)));
        let (warning, finishing) = match &indicator {
            Indicator::None => (false, false),
            Indicator::Failed { line } => {
                self.foot_warning_line.set_label(line);
                (true, false)
            }
            Indicator::Progress {
                line,
                detail,
                fraction,
                finishing,
            } => {
                self.foot_line.set_label(line);
                self.foot_detail.set_label(detail.as_deref().unwrap_or(""));
                self.foot_detail.set_visible(detail.is_some());
                if !*finishing {
                    self.foot_bar.set_fraction(*fraction);
                }
                self.drawn.fraction.set(*fraction);
                (false, *finishing)
            }
        };
        self.foot_warning.set_visible(warning);
        self.foot_progress.set_visible(!warning);
        self.header_pages
            .set_visible_child_name(if warning { "warning" } else { "ring" });
        self.animate(finishing);
        self.ring.queue_draw();
    }

    /// Pulses the bar and turns the ring while the files are finishing up, and only then.
    fn animate(&self, finishing: bool) {
        self.drawn.finishing.set(finishing);
        if finishing {
            if self.pulse.borrow().is_none() {
                let bar = self.foot_bar.downgrade();
                *self.pulse.borrow_mut() = Some(glib::timeout_add_local(PULSE_EVERY, move || {
                    match bar.upgrade() {
                        Some(bar) => {
                            bar.pulse();
                            glib::ControlFlow::Continue
                        }
                        None => glib::ControlFlow::Break,
                    }
                }));
            }
            if self.turn.borrow().is_none() {
                let drawn = self.drawn.clone();
                *self.turn.borrow_mut() = Some(self.ring.add_tick_callback(move |area, clock| {
                    // One turn in a second and a half.
                    let seconds = clock.frame_time() as f64 / 1_000_000.0;
                    drawn.turn.set((seconds / 1.5 * TAU) % TAU - PI);
                    area.queue_draw();
                    glib::ControlFlow::Continue
                }));
            }
        } else {
            if let Some(pulse) = self.pulse.borrow_mut().take() {
                pulse.remove();
            }
            if let Some(turn) = self.turn.borrow_mut().take() {
                turn.remove();
            }
        }
    }

    /// The list's head and Cancel All.
    fn show_head(&self) {
        let state = self.state.borrow();
        self.head.set_label(&progress::list_head(&state));
        self.cancel_all
            .set_visible(progress::can_cancel_all(&state));
    }

    /// Makes the list's rows those of the state, keeping the row of a file that did not
    /// change.
    fn fill_list(self: &Rc<Self>) {
        let wanted = self.state.borrow().rows.clone();
        let mut old = self.rows.borrow_mut();
        let same =
            old.len() == wanted.len() && old.iter().zip(&wanted).all(|(old, new)| old.0 == *new);
        if same {
            return;
        }
        let mut rows = Vec::with_capacity(wanted.len());
        for row in wanted {
            let widget = match old.iter().find(|(held, _)| *held == row) {
                Some((_, widget)) => widget.clone(),
                None => self.build_row(&row),
            };
            rows.push((row, widget));
        }
        // The rows are taken out and put back in one go, which a scrolled list keeps its
        // place through.
        for (_, widget) in old.iter() {
            self.list.remove(widget);
        }
        for (_, widget) in &rows {
            self.list.append(widget);
        }
        *old = rows;
    }

    fn build_row(self: &Rc<Self>, row: &UploadRow) -> adw::ActionRow {
        let (second, end) = progress::row(row);
        let widget = adw::ActionRow::builder()
            .title(&row.name)
            .subtitle(&second)
            .use_markup(false)
            .title_lines(1)
            .build();
        let (kind, _) = gio::content_type_guess(Some(&row.name), None);
        let icon = gio::content_type_get_symbolic_icon(&kind);
        widget.add_prefix(&gtk::Image::from_gicon(&icon));
        let id = row.id;
        let item = match &row.state {
            hoard_core::upload_queue::UploadRowState::Added { item }
            | hoard_core::upload_queue::UploadRowState::AlreadyHeld { item } => item.clone(),
            _ => None,
        };
        let with_uploads = |act: fn(&UploadQueue, u64)| {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade()
                    && let Some(uploads) = &*this.uploads.borrow()
                {
                    act(uploads, id);
                }
            }
        };
        let show = {
            let this = Rc::downgrade(self);
            let item = item.clone();
            move || {
                if let (Some(this), Some(item)) = (this.upgrade(), item.clone()) {
                    this.popover.popdown();
                    (this.on_show)(item);
                }
            }
        };
        if let Some(end) = row_end(
            end,
            with_uploads(UploadQueue::cancel),
            with_uploads(UploadQueue::retry),
            show.clone(),
        ) {
            widget.add_suffix(&end);
        }
        if end == RowEnd::Added && item.is_some() {
            widget.set_activatable(true);
            widget.connect_activated(move |_| show());
        }
        widget
    }
}
