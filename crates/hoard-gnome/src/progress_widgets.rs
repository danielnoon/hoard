//! The progress of adding as the window shows it: the foot of the sidebar over 700 sp,
//! the header's button with its ring under it, and the list both open
//! (docs/design/gnome-screens.md, Progress). What they say is `progress.rs`'s.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use futures_channel::oneshot;
use gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use gtk::{gdk, gio, glib};
use hoard_core::http::HttpRequest;
use hoard_core::libraries::HoardCore;
use hoard_core::upload_queue::{UploadListState, UploadQueue, UploadRow, UploadRowState};

use crate::grid::thumbnails::{Missing, Shown, Thumbnails, Token};
use crate::item_actions::read_item;
use crate::progress::{self, Indicator, ROW_PICTURE, RowEnd};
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

/// A request to the loader, given up when this is dropped.
struct Asked<'a> {
    loader: &'a Thumbnails,
    token: Token,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.loader.cancel(self.token);
    }
}

/// The small thumbnail of the item of `id`; none when it has none or it cannot be had.
async fn thumbnail_of(
    core: Arc<HoardCore>,
    loader: Rc<Thumbnails>,
    id: String,
) -> Option<gdk::Texture> {
    let request = read_item(&core, &id).await?.thumbnail?.small;
    fetched(loader, request).await
}

/// The texture of `request`'s thumbnail, from the loader's cache or fetched with it.
/// Dropping the future gives the request up.
async fn fetched(loader: Rc<Thumbnails>, request: HttpRequest) -> Option<gdk::Texture> {
    // A failure the loader remembers is asked for again.
    match loader.known(&request) {
        Some(Shown::Texture(texture)) => return Some(texture),
        Some(Shown::Missing(Missing::None)) => return None,
        Some(Shown::Missing(Missing::Failed)) | None => {}
    }
    let (send, answer) = oneshot::channel();
    let send = Cell::new(Some(send));
    // No position of a grid: its tiles on screen go first.
    let token = loader.want(request, u64::MAX, move |shown, _| {
        if let Some(send) = send.take() {
            let _ = send.send(shown);
        }
    });
    let _asked = Asked {
        loader: &loader,
        token,
    };
    match answer.await {
        Ok(Shown::Texture(texture)) => Some(texture),
        _ => None,
    }
}

/// What a row holds of `texture` at `scale_factor`: a copy no larger than it shows, cropped
/// to fill its square.
fn row_texture(texture: &gdk::Texture, scale_factor: i32) -> Option<gdk::Texture> {
    let (width, height) = (texture.width(), texture.height());
    let kept = progress::row_picture(width, height, scale_factor);
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let stride = i32::try_from(stride).ok()?;
    let whole = Pixbuf::from_bytes(&bytes, Colorspace::Rgb, true, 8, width, height, stride);
    let small = Pixbuf::new(Colorspace::Rgb, true, 8, kept.side, kept.side)?;
    whole.scale(
        &small,
        0,
        0,
        kept.side,
        kept.side,
        kept.offset_x,
        kept.offset_y,
        kept.scale,
        kept.scale,
        InterpType::Bilinear,
    );
    let stride = usize::try_from(small.rowstride()).ok()?;
    let format = gdk::MemoryFormat::R8g8b8a8;
    let pixels = small.read_pixel_bytes();
    Some(gdk::MemoryTexture::new(kept.side, kept.side, format, &pixels, stride).upcast())
}

/// A row's picture: `texture` cropped to fill the square. An overlay over an empty box, so
/// that the texture's own size asks for no room.
fn picture(texture: &gdk::Texture) -> gtk::Overlay {
    let room = gtk::Box::builder()
        .width_request(ROW_PICTURE)
        .height_request(ROW_PICTURE)
        .build();
    let picture = gtk::Picture::for_paintable(texture);
    picture.set_content_fit(gtk::ContentFit::Cover);
    let overlay = gtk::Overlay::builder()
        .child(&room)
        .valign(gtk::Align::Center)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["hoard-row-picture"])
        .build();
    overlay.add_overlay(&picture);
    overlay
}

/// A row of the list as it is held: the file's record, its widget, and the end it has.
struct Held {
    row: UploadRow,
    widget: adw::ActionRow,
    /// The kind's icon, until a picture takes its place.
    icon: Option<gtk::Image>,
    /// The kind of end and the item it shows, with the widget standing there.
    end: (RowEnd, Option<String>, Option<gtk::Widget>),
    /// The item a click on the row shows, read by the row's activation.
    item: Rc<RefCell<Option<String>>>,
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
    /// The rows as the list holds them, in order.
    rows: RefCell<Vec<Held>>,
    uploads: RefCell<Option<Arc<UploadQueue>>>,
    /// What reads the rows' items and fetches their thumbnails, once the core is made.
    pictures: RefCell<Option<(Arc<HoardCore>, Rc<Thumbnails>)>>,
    /// The files whose thumbnail was asked for since the list was opened.
    tried: RefCell<HashSet<u64>>,
    /// The task reading thumbnails, while it runs.
    reading: RefCell<Option<glib::JoinHandle<()>>>,
    width: Cell<Width>,
    /// Whether the list hangs from the foot (true) or the header's button (false).
    attached: Cell<Option<bool>>,
    /// Whether the app is moving the list from one parent to the other: the popdown that
    /// makes is not the person's closing it.
    moving: Cell<bool>,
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
            pictures: RefCell::new(None),
            tried: RefCell::new(HashSet::new()),
            reading: RefCell::new(None),
            width: Cell::new(Width::Wide),
            attached: Cell::new(None),
            moving: Cell::new(false),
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
        // Items are read only while the list is on screen.
        this.popover.connect_map({
            let this = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.read_thumbnails();
                }
            }
        });
        this.popover.connect_unmap({
            let this = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.stop_reading();
                }
            }
        });
        this.popover.connect_closed({
            let this = Rc::downgrade(&this);
            move |_| {
                let Some(this) = this.upgrade() else { return };
                if this.moving.get() {
                    return;
                }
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

    /// What the rows' thumbnails come from.
    pub fn set_pictures(&self, core: Arc<HoardCore>, loader: Rc<Thumbnails>) {
        *self.pictures.borrow_mut() = Some((core, loader));
    }

    /// Opens the list, if there is anything to show.
    pub fn open(&self) {
        if self.visible() {
            self.popup();
        }
    }

    fn popup(&self) {
        if self.width.get() == Width::Wide {
            self.popover.popup();
        } else {
            self.header.popup();
        }
    }

    /// The window's width changed.
    pub fn set_width(self: &Rc<Self>, width: Width) {
        self.width.set(width);
        self.layout();
    }

    /// The upload list changed.
    pub fn set_state(self: &Rc<Self>, state: &UploadListState) {
        *self.state.borrow_mut() = state.clone();
        self.show_indicator();
        self.layout();
        // Nothing left to list: the list closes, and its rows go, with their pictures,
        // whether or not it was on screen.
        if state.rows.is_empty() {
            self.popover.popdown();
            self.fill_list();
        } else if self.popover.is_visible() {
            self.fill_list();
            self.show_head();
            self.read_thumbnails();
        }
    }

    /// Reads the thumbnails of the rows that want one, one at a time, unless that is being
    /// done already or the list is not on screen.
    fn read_thumbnails(self: &Rc<Self>) {
        if !self.popover.is_mapped() || self.reading.borrow().is_some() {
            return;
        }
        let Some((core, loader)) = self.pictures.borrow().clone() else {
            return;
        };
        let (next, draw, done) = (
            Rc::downgrade(self),
            Rc::downgrade(self),
            Rc::downgrade(self),
        );
        let task = glib::spawn_future_local(async move {
            progress::draw_thumbnails(
                move || {
                    let this = next.upgrade()?;
                    let state = this.state.borrow();
                    progress::next_thumbnail(&state.rows, &mut this.tried.borrow_mut())
                },
                move |id| thumbnail_of(core.clone(), loader.clone(), id),
                move |row, texture| {
                    if let Some(this) = draw.upgrade() {
                        this.draw_picture(row, &texture);
                    }
                },
            )
            .await;
            if let Some(this) = done.upgrade() {
                this.reading.borrow_mut().take();
            }
        });
        *self.reading.borrow_mut() = Some(task);
    }

    /// Ends the reading, and has the next opening try again what has no picture.
    fn stop_reading(&self) {
        let task = self.reading.borrow_mut().take();
        if let Some(task) = task {
            task.abort();
        }
        let rows = self.rows.borrow();
        progress::keep_drawn(&mut self.tried.borrow_mut(), |id| {
            rows.iter()
                .any(|held| held.row.id == id && held.icon.is_none())
        });
    }

    /// Puts a row-sized copy of `texture` in the place of the icon of the row of file `id`, if it is there.
    fn draw_picture(&self, id: u64, texture: &gdk::Texture) {
        let mut rows = self.rows.borrow_mut();
        let Some(held) = rows.iter_mut().find(|held| held.row.id == id) else {
            return;
        };
        if let Some(small) = row_texture(texture, held.widget.scale_factor())
            && let Some(icon) = held.icon.take()
        {
            held.widget.remove(&icon);
            held.widget.add_prefix(&picture(&small));
        }
    }

    /// Whether the foot or the button is there: something to say, or the list open.
    fn visible(&self) -> bool {
        self.popover.is_visible() || progress::indicator(&self.state.borrow()) != Indicator::None
    }

    /// Puts the foot or the button where the width has it, or takes it away.
    fn layout(self: &Rc<Self>) {
        let shown = self.visible();
        let wide = self.width.get() == Width::Wide;
        self.attach(wide);
        self.foot.set_visible(wide && shown);
        self.header.set_visible(!wide && shown);
        self.title
            .set_visible(!(self.width.get() == Width::Narrow && shown));
    }

    /// Hangs the list from the foot or the header's button.
    fn attach(self: &Rc<Self>, wide: bool) {
        if self.attached.get() == Some(wide) {
            return;
        }
        let was_open = self.popover.is_visible();
        self.moving.set(true);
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
        // The list that was open opens again from its new parent.
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = this.upgrade() {
                this.moving.set(false);
                if was_open {
                    this.popup();
                }
            }
        });
    }

    /// Shows the indicator of the state in the foot and the button; with the list open and
    /// nothing to say, what they said stays.
    fn show_indicator(&self) {
        let indicator = progress::indicator(&self.state.borrow());
        self.header
            .set_tooltip_text(Some(progress::tooltip(&indicator)));
        let (warning, finishing) = match &indicator {
            // With the list open the foot stays, saying what it said, done: the bar full.
            Indicator::None => {
                self.foot_bar.set_fraction(1.0);
                self.drawn.fraction.set(1.0);
                self.foot_detail.set_visible(false);
                (self.foot_warning.is_visible(), false)
            }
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

    /// Makes the list's rows those of the state: a file's row is kept, its second line and
    /// its end changed in place, so that a button keeps its focus; rows come and go and
    /// move only as the state's order asks.
    fn fill_list(self: &Rc<Self>) {
        let wanted = self.state.borrow().rows.clone();
        let mut held = self.rows.borrow_mut();
        // Rows whose file left the list.
        held.retain(|old| {
            let stays = wanted.iter().any(|row| row.id == old.row.id);
            if !stays {
                self.list.remove(&old.widget);
            }
            stays
        });
        for (at, row) in wanted.into_iter().enumerate() {
            match held.iter().position(|old| old.row.id == row.id) {
                Some(found) => {
                    if found != at {
                        // Moved, as a retried file goes to the end.
                        let moved = held.remove(found);
                        self.list.remove(&moved.widget);
                        self.list.insert(&moved.widget, at as i32);
                        held.insert(at, moved);
                    }
                    if held[at].row != row {
                        self.update_row(&mut held[at], row);
                    }
                }
                None => {
                    let new = self.build_row(row);
                    self.list.insert(&new.widget, at as i32);
                    held.insert(at, new);
                }
            }
        }
    }

    /// Makes the end of a row: the actions know the file by its id and read the item when
    /// they are used.
    fn make_end(
        self: &Rc<Self>,
        id: u64,
        end: RowEnd,
        item: &Rc<RefCell<Option<String>>>,
    ) -> Option<gtk::Widget> {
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
            let (this, item) = (Rc::downgrade(self), item.clone());
            move || {
                if let (Some(this), Some(item)) = (this.upgrade(), item.borrow().clone()) {
                    this.popover.popdown();
                    (this.on_show)(item);
                }
            }
        };
        row_end(
            end,
            with_uploads(UploadQueue::cancel),
            with_uploads(UploadQueue::retry),
            show,
        )
    }

    fn build_row(self: &Rc<Self>, row: UploadRow) -> Held {
        let widget = adw::ActionRow::builder()
            .title(&row.name)
            .use_markup(false)
            .title_lines(1)
            .build();
        let (kind, _) = gio::content_type_guess(Some(&row.name), None);
        let icon = gio::content_type_get_symbolic_icon(&kind);
        let icon = gtk::Image::builder()
            .gicon(&icon)
            .width_request(ROW_PICTURE)
            .build();
        widget.add_prefix(&icon);
        let item = Rc::new(RefCell::new(None));
        widget.connect_activated({
            let (this, item) = (Rc::downgrade(self), item.clone());
            move |_| {
                if let (Some(this), Some(item)) = (this.upgrade(), item.borrow().clone()) {
                    this.popover.popdown();
                    (this.on_show)(item);
                }
            }
        });
        let mut held = Held {
            row: UploadRow {
                id: row.id,
                name: row.name.clone(),
                size: row.size,
                state: UploadRowState::Waiting,
            },
            widget,
            icon: Some(icon),
            end: (RowEnd::Nothing, None, None),
            item,
        };
        self.update_row(&mut held, row);
        held
    }

    fn update_row(self: &Rc<Self>, held: &mut Held, row: UploadRow) {
        let (second, end) = progress::row(&row);
        held.widget.set_subtitle(&second);
        let item = progress::wants_thumbnail(&row).map(str::to_owned);
        *held.item.borrow_mut() = item.clone();
        held.widget
            .set_activatable(end == RowEnd::Added && item.is_some());
        // The end is replaced only when its kind, or the item it shows, changes.
        if held.end.0 != end
            || held.end.1 != item
            || (held.end.2.is_none() && end != RowEnd::Nothing)
        {
            if let Some(old) = held.end.2.take() {
                held.widget.remove(&old);
            }
            let new = self.make_end(row.id, end, &held.item);
            if let Some(new) = &new {
                held.widget.add_suffix(new);
            }
            held.end = (end, item, new);
        }
        held.row = row;
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;

    use futures_util::FutureExt;
    use hoard_core::http::HttpMethod;
    use hoard_core::http::testing::{At, GatedClient, MemoryHttpClient, Route, ScriptedServer};
    use hoard_core::runtime::Core;

    use super::*;

    /// A texture of `width` × `height` whose pixels are red left of the middle third,
    /// green in it and blue right of it.
    fn thirds(width: i32, height: i32) -> gdk::Texture {
        let pixels: Vec<u8> = (0..height)
            .flat_map(|_| 0..width)
            .flat_map(|x| {
                let mut pixel = [0, 0, 0, 255];
                pixel[(x * 3 / width) as usize] = 255;
                pixel
            })
            .collect();
        gdk::MemoryTexture::new(
            width,
            height,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(pixels),
            width as usize * 4,
        )
        .upcast()
    }

    fn pixels(texture: &gdk::Texture) -> Vec<[u8; 4]> {
        let mut downloader = gdk::TextureDownloader::new(texture);
        downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
        let (bytes, stride) = downloader.download_bytes();
        let width = texture.width() as usize;
        bytes
            .chunks(stride)
            .flat_map(|line| line[..width * 4].as_chunks::<4>().0.to_vec())
            .collect()
    }

    #[test]
    fn a_rows_texture_is_the_middle_of_the_thumbnail_at_the_size_shown() {
        for scale_factor in [1, 2] {
            // Three times as wide as high: the middle third fills the square.
            let small = row_texture(&thirds(768, 256), scale_factor).unwrap();
            let side = 32 * scale_factor;
            assert_eq!((small.width(), small.height()), (side, side));
            let pixels = pixels(&small);
            // Away from the edges, where the neighbours are mixed in.
            let middle = pixels[(side * side / 2 + side / 2) as usize];
            assert_eq!(middle, [0, 255, 0, 255]);
            let near_left = pixels[(side * side / 2 + 2) as usize];
            assert_eq!(near_left, [0, 255, 0, 255]);
        }
    }

    /// Runs `future` on a main context of its own, as the loader's answers need one.
    fn run<T>(future: impl Future<Output = T>) -> T {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| context.block_on(future))
            .expect("the context is free")
    }

    /// A loader over the in-memory client, what sends its requests, and the server.
    fn loader(routes: Vec<Route>) -> (Rc<Thumbnails>, Arc<GatedClient>, ScriptedServer, Core) {
        let core = Core::new().unwrap();
        let server = core
            .block_on(ScriptedServer::start(routes))
            .unwrap()
            .unwrap();
        let client = GatedClient::new(Arc::new(MemoryHttpClient::new()));
        let loader = Thumbnails::over(client.clone()).unwrap();
        (loader, client, server, core)
    }

    fn get(server: &ScriptedServer, path: &str) -> HttpRequest {
        HttpRequest::new(HttpMethod::Get, server.url(path))
    }

    fn answering(path: &str, status: u16) -> Route {
        Route::new(path).sized(status, 0).finish()
    }

    #[test]
    fn a_remembered_failure_is_asked_for_again_and_a_404_is_not() {
        let (loader, client, server, _core) =
            loader(vec![answering("/failing", 500), answering("/none", 404)]);
        run(async {
            for path in ["/failing", "/none", "/failing", "/none"] {
                assert!(fetched(loader.clone(), get(&server, path)).await.is_none());
            }
        });
        assert_eq!(client.log(), ["GET /failing", "GET /none", "GET /failing"]);
    }

    #[test]
    fn a_request_dropped_before_it_is_sent_is_not_sent() {
        let held: Vec<String> = (0..crate::grid::thumbnails::IN_FLIGHT)
            .map(|at| format!("/{at}/held"))
            .collect();
        let mut routes: Vec<Route> = held.iter().map(|path| answering(path, 404)).collect();
        routes.extend([answering("/kept", 404), answering("/dropped", 404)]);
        let (loader, client, server, _core) = loader(routes);
        let gate = client.hold(HttpMethod::Get, "/held", At::Send);
        run(async {
            // The loader is full, so what follows waits.
            for path in &held {
                loader.want(get(&server, path), 0, |_, _| {});
            }
            let mut kept = pin!(fetched(loader.clone(), get(&server, "/kept")));
            assert!(kept.as_mut().now_or_never().is_none());
            {
                // The newest, which would be sent before the one kept.
                let mut dropped = pin!(fetched(loader.clone(), get(&server, "/dropped")));
                assert!(dropped.as_mut().now_or_never().is_none());
            }
            gate.open();
            kept.await;
        });
        let log = client.log();
        assert!(log.contains(&"GET /kept".to_owned()), "{log:?}");
        assert!(!log.contains(&"GET /dropped".to_owned()), "{log:?}");
    }
}
