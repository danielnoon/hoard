//! The viewer: the second page of the window's navigation view
//! (docs/design/gnome-screens.md, The viewer).
//!
//! A page over one `ItemViewer` of the core, which follows the grid's items by
//! position. The page watches it: each state comes over an unbounded channel to the
//! main loop (docs/design/gnome.md, Async). The rules it follows are in the modules
//! without GTK: [`zoom`], [`chrome`] and [`shown`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt;
use gtk::{gdk, gio, glib};
use hoard_core::grid::{GridModel, PathStep};
use hoard_core::listener::ListenerError;
use hoard_core::shell::Place;
use hoard_core::viewer::{ItemViewer, ViewerItem, ViewerListener, ViewerState};

use crate::grid::layout::kind_icon;
use crate::grid::thumbnails::{Shown, Thumbnails, Token};
use crate::strings;

use self::details_pane::{DetailsPane, PaneEvents};
use self::file::Answer;
use self::picture::Picture;
use self::shown::{FileState, Page};

/// When the header and the controls hide.
pub mod chrome;

/// What the details pane shows for a state, with no GTK.
pub mod details;

/// The details pane's widget.
pub mod details_pane;

/// The picture's file: fetched and decoded.
pub mod file;

/// The widget that draws the picture.
pub mod picture;

/// The rules of playing a video or a sound, with no widgets.
pub mod playback;

/// What the viewer shows for a state, with no GTK.
pub mod shown;

/// The `hoard://` source element the player reads the file through.
pub mod source;

/// A picture's zoom and pan, with no GTK.
pub mod zoom;

/// The width under which the details are a sheet over the media.
const NARROW: &str = "max-width: 700sp";

/// How much of the page's height the sheet may take.
const SHEET_SHARE: f64 = 0.45;

/// The layouts of the page's `AdwMultiLayoutView`.
const WIDE_LAYOUT: &str = "wide";
const NARROW_LAYOUT: &str = "narrow";

/// What the page tells the window.
pub struct ViewerEvents {
    /// A tag or collection chip of the details was pressed: go to that place, whose
    /// name and path (its ancestors, nearest last) these are.
    pub go_to: Box<dyn Fn(Place, String, Vec<PathStep>)>,
    /// The details were opened or closed.
    pub details_changed: Box<dyn Fn(bool)>,
}

/// The wait for the media after which a spinner shows.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// The stack's children.
const PICTURE: &str = "picture";
const ICON: &str = "icon";
const STATUS: &str = "status";

/// What the status page's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Reads the item again.
    ReadAgain,
    /// Fetches the file again.
    FetchAgain,
    /// Goes to the item at this position.
    Go(u64),
    Back,
}

/// Sends the viewer's states to the main loop.
struct States(UnboundedSender<ViewerState>);

impl ViewerListener for States {
    fn on_change(&self, state: ViewerState) -> Result<(), ListenerError> {
        // The receiver is gone only once the page is.
        let _ = self.0.unbounded_send(state);
        Ok(())
    }
}

/// A control that holds the header and the controls shown while the pointer is over
/// it or focus is in it.
struct Hold {
    motion: gtk::EventControllerMotion,
    focus: gtk::EventControllerFocus,
}

/// The viewer's page, for as long as it is on the navigation view.
pub struct ViewerPage {
    page: adw::NavigationPage,
    /// What the page is the child of: its breakpoint chooses the layout.
    root: adw::BreakpointBin,
    /// Reports the page's size.
    ruler: gtk::DrawingArea,
    split: adw::OverlaySplitView,
    sheet: adw::BottomSheet,
    pane: Rc<DetailsPane>,
    details_button: gtk::ToggleButton,
    /// Whether the details are open, as a pane or as a sheet.
    details_open: Cell<bool>,
    /// Whether the page is in its narrow layout, where the details are a sheet.
    narrow: Cell<bool>,
    details_changed: Box<dyn Fn(bool)>,
    multi: adw::MultiLayoutView,
    viewer: Arc<ItemViewer>,
    back: gtk::Button,
    /// Keeps the grid's model, which the viewer follows, for as long as the viewer is.
    _model: Option<Arc<GridModel>>,
    watch: u64,
    thumbnails: Rc<Thumbnails>,
    toolbar: adw::ToolbarView,
    header: adw::HeaderBar,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    picture: Picture,
    icon: gtk::Image,
    status: adw::StatusPage,
    status_button: gtk::Button,
    action: Cell<Action>,
    spinner: adw::Spinner,
    previous: gtk::Button,
    next: gtk::Button,
    zoom_box: gtk::Box,
    zoom_group: gtk::Box,
    zoom_out: gtk::Button,
    zoom_level: gtk::Button,
    zoom_in: gtk::Button,
    fullscreen: gtk::Button,
    holds: RefCell<Vec<Hold>>,
    /// The last state taken.
    state: RefCell<Option<ViewerState>>,
    /// The id of the item shown.
    item: RefCell<Option<String>>,
    /// The grid's thumbnail of the item, until the file replaces it.
    thumbnail: RefCell<Option<gdk::Texture>>,
    thumbnail_token: Cell<Option<Token>>,
    file: Cell<FileState>,
    /// The URL the file was asked for at.
    fetched: RefCell<Option<String>>,
    /// Counts the files asked for: an answer to an earlier one is dropped.
    loads: Cell<u64>,
    loading: RefCell<Option<glib::JoinHandle<()>>>,
    /// The count of the grid's items the last state of an item that was there had.
    count_before: Cell<Option<u64>>,
    /// The page the last state is shown as, and whether the header and the controls hide
    /// over it.
    shown: Cell<Option<Page>>,
    hides: Cell<bool>,
    /// Whether the viewer made the window fullscreen, which it then leaves when it goes.
    made_fullscreen: Cell<bool>,
    /// The tile of the grid to go back to, once the grid has counted its children.
    tile: Cell<Option<u64>>,
    wait: RefCell<Option<glib::SourceId>>,
    last_activity: Cell<Instant>,
    last_pointer: Cell<(f64, f64)>,
    hide: RefCell<Option<glib::SourceId>>,
    window: RefCell<Option<(gtk::Window, glib::SignalHandlerId)>>,
}

impl ViewerPage {
    /// A page over `viewer`, which follows `model`'s items; `thumbnails` is where the
    /// grid's thumbnails are had from, and the file is fetched. `details` is whether the
    /// details are open.
    pub fn new(
        viewer: Arc<ItemViewer>,
        model: Option<Arc<GridModel>>,
        thumbnails: Rc<Thumbnails>,
        details: bool,
        events: ViewerEvents,
    ) -> Rc<ViewerPage> {
        let picture = Picture::new();
        picture.set_hexpand(true);
        picture.set_vexpand(true);
        let icon = gtk::Image::builder()
            .pixel_size(128)
            .css_classes(["hoard-viewer-icon"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let status_button = gtk::Button::builder()
            .css_classes(["pill"])
            .halign(gtk::Align::Center)
            .build();
        let status = adw::StatusPage::builder()
            .child(&status_button)
            .vexpand(true)
            .build();
        // The stack is where the keyboard's focus is, so that every key works whichever
        // of its children is shown.
        let stack = gtk::Stack::builder()
            .focusable(true)
            .css_classes(["hoard-viewer-media"])
            .build();
        stack.add_named(&picture, Some(PICTURE));
        stack.add_named(&icon, Some(ICON));
        stack.add_named(&status, Some(STATUS));

        let spinner = adw::Spinner::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(48)
            .height_request(48)
            .visible(false)
            .can_target(false)
            .build();
        let round = |icon: &str, tooltip: &str, align: gtk::Align| {
            gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .css_classes(["osd", "circular", "hoard-viewer-control"])
                .focus_on_click(false)
                .halign(align)
                .valign(gtk::Align::Center)
                .margin_start(12)
                .margin_end(12)
                .visible(false)
                .build()
        };
        let previous = round(
            "go-previous-symbolic",
            strings::viewer_previous(),
            gtk::Align::Start,
        );
        let next = round("go-next-symbolic", strings::viewer_next(), gtk::Align::End);

        let flat = |icon: &str, tooltip: &str| {
            gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .css_classes(["flat"])
                .focus_on_click(false)
                .build()
        };
        let zoom_out = flat("zoom-out-symbolic", strings::viewer_zoom_out());
        let zoom_in = flat("zoom-in-symbolic", strings::viewer_zoom_in());
        let zoom_level = gtk::Button::builder()
            .tooltip_text(strings::viewer_best_fit())
            .css_classes(["flat", "hoard-viewer-level"])
            .focus_on_click(false)
            .build();
        let fullscreen = flat("view-fullscreen-symbolic", strings::viewer_fullscreen());
        let zoom_group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        zoom_group.append(&zoom_out);
        zoom_group.append(&zoom_level);
        zoom_group.append(&zoom_in);
        let zoom_box = gtk::Box::builder()
            .css_classes(["osd", "hoard-viewer-zoom", "hoard-viewer-control"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .margin_end(12)
            .margin_bottom(12)
            .visible(false)
            .build();
        zoom_box.append(&zoom_group);
        zoom_box.append(&fullscreen);

        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&stack));
        overlay.add_overlay(&spinner);
        overlay.add_overlay(&previous);
        overlay.add_overlay(&next);
        overlay.add_overlay(&zoom_box);

        let title = adw::WindowTitle::new("", "");
        // The navigation view's own back button hides while a zoomed picture withholds
        // the back gesture (`can-pop`), so the page has a back button of its own.
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text(strings::back())
            .focus_on_click(false)
            .build();
        let header = adw::HeaderBar::builder()
            .title_widget(&title)
            .show_back_button(false)
            .css_classes(["hoard-viewer-control"])
            .build();
        header.pack_start(&back);
        let details_button = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text(strings::details())
            .focus_on_click(false)
            .build();
        header.pack_end(&details_button);
        let toolbar = adw::ToolbarView::builder()
            .extend_content_to_top_edge(true)
            .top_bar_style(adw::ToolbarStyle::Flat)
            .content(&overlay)
            .build();
        toolbar.add_top_bar(&header);

        let pane = DetailsPane::new(
            PaneEvents {
                go_to: events.go_to,
                retry: Box::new({
                    let viewer = viewer.clone();
                    move || viewer.retry()
                }),
            },
            stack.clone().upcast(),
        );
        let details_changed = events.details_changed;
        // The media and the details are moved between two layouts: beside each other
        // while the page is wide, the details a sheet over the media while it is narrow.
        let split = adw::OverlaySplitView::builder()
            .sidebar_position(gtk::PackType::End)
            .collapsed(false)
            .min_sidebar_width(320.0)
            .max_sidebar_width(320.0)
            .enable_show_gesture(false)
            .enable_hide_gesture(false)
            .content(&adw::LayoutSlot::new("media"))
            .sidebar(&adw::LayoutSlot::new("details"))
            .build();
        let sheet = adw::BottomSheet::builder()
            .modal(false)
            .show_drag_handle(true)
            .content(&adw::LayoutSlot::new("media"))
            .sheet(&adw::LayoutSlot::new("details"))
            .build();
        let multi = adw::MultiLayoutView::new();
        for (name, content) in [
            (WIDE_LAYOUT, split.upcast_ref::<gtk::Widget>()),
            (NARROW_LAYOUT, sheet.upcast_ref()),
        ] {
            let layout = adw::Layout::new(content);
            layout.set_name(Some(name));
            multi.add_layout(layout);
        }
        multi.set_child("media", &toolbar);
        multi.set_child("details", pane.widget());
        multi.set_layout_name(WIDE_LAYOUT);
        // Draws nothing and takes no events: its `resize` is how the page's size is
        // followed, which the sheet's share of the height needs.
        let ruler = gtk::DrawingArea::builder()
            .can_target(false)
            .can_focus(false)
            .build();
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&multi));
        overlay.add_overlay(&ruler);
        let root = adw::BreakpointBin::builder()
            .width_request(360)
            .height_request(294)
            .child(&overlay)
            .build();
        root.add_breakpoint(adw::Breakpoint::new(
            adw::BreakpointCondition::parse(NARROW).expect("the breakpoint condition parses"),
        ));
        let page = adw::NavigationPage::builder()
            .tag("viewer")
            .title(strings::app_name())
            .child(&root)
            .css_classes(["hoard-viewer"])
            .build();

        let (send, mut states) = unbounded();
        let watch = viewer.watch(Arc::new(States(send)));
        let this = Rc::new(ViewerPage {
            page,
            root,
            ruler,
            split,
            sheet,
            pane,
            details_button,
            details_open: Cell::new(details),
            narrow: Cell::new(false),
            details_changed,
            multi,
            viewer,
            back,
            _model: model,
            watch,
            thumbnails,
            toolbar,
            header,
            title,
            stack,
            picture,
            icon,
            status,
            status_button,
            action: Cell::new(Action::Back),
            spinner,
            previous,
            next,
            zoom_box,
            zoom_group,
            zoom_out,
            zoom_level,
            zoom_in,
            fullscreen,
            holds: RefCell::new(Vec::new()),
            state: RefCell::new(None),
            item: RefCell::new(None),
            thumbnail: RefCell::new(None),
            thumbnail_token: Cell::new(None),
            file: Cell::new(FileState::Idle),
            fetched: RefCell::new(None),
            loads: Cell::new(0),
            loading: RefCell::new(None),
            count_before: Cell::new(None),
            shown: Cell::new(None),
            hides: Cell::new(true),
            made_fullscreen: Cell::new(false),
            tile: Cell::new(None),
            wait: RefCell::new(None),
            last_activity: Cell::new(Instant::now()),
            last_pointer: Cell::new((-1.0, -1.0)),
            hide: RefCell::new(None),
            window: RefCell::new(None),
        });
        this.connect();
        // What the viewer has already (the item from the grid, with its thumbnail) is
        // on the page before it is pushed.
        this.take(this.viewer.state());
        glib::spawn_future_local({
            let weak = Rc::downgrade(&this);
            async move {
                while let Some(state) = states.next().await {
                    let Some(page) = weak.upgrade() else { return };
                    page.take(state);
                }
            }
        });
        this
    }

    pub fn widget(&self) -> &adw::NavigationPage {
        &self.page
    }

    /// The id of the item shown.
    pub fn item_id(&self) -> Option<String> {
        self.item.borrow().clone()
    }

    /// The grid's tile of the item last shown, once the grid's children are counted.
    pub fn tile(&self) -> Option<u64> {
        self.tile.get()
    }

    /// Goes back to the grid.
    fn pop(&self) {
        if let Some(navigation) = self
            .page
            .ancestor(adw::NavigationView::static_type())
            .and_downcast::<adw::NavigationView>()
        {
            navigation.pop();
        }
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let on = |f: fn(&Rc<ViewerPage>)| {
            let weak = weak.clone();
            move |_: &gtk::Button| {
                if let Some(page) = weak.upgrade() {
                    f(&page);
                }
            }
        };
        self.previous
            .connect_clicked(on(|page| page.viewer.previous()));
        self.next.connect_clicked(on(|page| page.viewer.next()));
        self.zoom_out
            .connect_clicked(on(|page| page.picture.zoom_out()));
        self.zoom_in
            .connect_clicked(on(|page| page.picture.zoom_in()));
        self.zoom_level
            .connect_clicked(on(|page| page.picture.fit()));
        self.back.connect_clicked(on(|page| page.pop()));
        self.fullscreen
            .connect_clicked(on(|page| page.toggle_fullscreen()));
        self.status_button.connect_clicked(on(|page| page.act()));
        self.picture.connect_zoom_changed({
            let weak = weak.clone();
            move || {
                if let Some(page) = weak.upgrade() {
                    page.zoom_changed();
                }
            }
        });

        // Keyboard focus is on the media when the page is shown.
        self.page.connect_shown({
            let weak = weak.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.stack.grab_focus();
                }
            }
        });
        // A click on the media takes the focus.
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed({
            let weak = weak.clone();
            move |click, _, _, _| {
                if let Some(page) = weak.upgrade() {
                    page.activity();
                    page.stack.grab_focus();
                }
                click.set_state(gtk::EventSequenceState::None);
            }
        });
        self.toolbar.add_controller(click);

        // The mouse's back button.
        let back = gtk::GestureClick::builder()
            .button(8)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        back.connect_pressed({
            let weak = weak.clone();
            move |gesture, _, _, _| {
                if let Some(page) = weak.upgrade() {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    page.pop();
                }
            }
        });
        self.root.add_controller(back);

        // Keys, before the widgets that have the focus see them.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, modifiers| match weak.upgrade() {
                Some(page) => page.key(key, modifiers),
                None => glib::Propagation::Proceed,
            }
        });
        self.root.add_controller(keys);

        // The details: the header's button, the pane or the sheet closed by the person,
        // and the page's width, which chooses between the pane and the sheet.
        self.details_button.connect_toggled({
            let weak = weak.clone();
            move |button| {
                if let Some(page) = weak.upgrade() {
                    page.set_details(button.is_active());
                }
            }
        });
        self.split.connect_show_sidebar_notify({
            let weak = weak.clone();
            move |split| {
                if let Some(page) = weak.upgrade()
                    && !page.narrow.get()
                {
                    page.set_details(split.shows_sidebar());
                }
            }
        });
        self.sheet.connect_open_notify({
            let weak = weak.clone();
            move |sheet| {
                if let Some(page) = weak.upgrade()
                    && page.narrow.get()
                {
                    page.set_details(sheet.is_open());
                }
            }
        });
        self.sheet.connect_sheet_height_notify({
            let weak = weak.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.fit_media();
                }
            }
        });
        self.root.connect_current_breakpoint_notify({
            let weak = weak.clone();
            move |root| {
                if let Some(page) = weak.upgrade() {
                    page.set_narrow(root.current_breakpoint().is_some());
                }
            }
        });
        // The sheet is at most a share of the page's height, which follows its size.
        self.ruler.connect_resize({
            let weak = weak.clone();
            move |_, _, _| {
                if let Some(page) = weak.upgrade() {
                    page.size_sheet();
                }
            }
        });
        self.apply_details();

        // Any movement of the pointer brings the header and the controls back.
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        motion.connect_motion({
            let weak = weak.clone();
            move |_, x, y| {
                if let Some(page) = weak.upgrade()
                    && page.last_pointer.replace((x, y)) != (x, y)
                {
                    page.activity();
                }
            }
        });
        self.toolbar.add_controller(motion);

        let header = self.header.clone();
        let (previous, next, zoom_box) = (
            self.previous.clone(),
            self.next.clone(),
            self.zoom_box.clone(),
        );
        for widget in [
            header.upcast::<gtk::Widget>(),
            previous.upcast(),
            next.upcast(),
            zoom_box.upcast(),
        ] {
            self.hold(&widget);
        }

        // The window's fullscreen state, once the page is in a window.
        self.page.connect_map({
            let weak = weak.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.watch_window();
                }
            }
        });
        self.refresh_chrome();
    }

    /// Has the header and the controls stay shown while the pointer is over `widget` or
    /// focus is in it.
    fn hold(self: &Rc<Self>, widget: &gtk::Widget) {
        let weak = Rc::downgrade(self);
        let motion = gtk::EventControllerMotion::new();
        let focus = gtk::EventControllerFocus::new();
        let refresh = move || {
            if let Some(page) = weak.upgrade() {
                page.activity();
            }
        };
        motion.connect_enter({
            let refresh = refresh.clone();
            move |_, _, _| refresh()
        });
        motion.connect_leave({
            let refresh = refresh.clone();
            move |_| refresh()
        });
        focus.connect_contains_focus_notify(move |_| refresh());
        widget.add_controller(motion.clone());
        widget.add_controller(focus.clone());
        self.holds.borrow_mut().push(Hold { motion, focus });
    }

    /// Whether the pointer is over a control, and whether focus is in one.
    fn held(&self) -> (bool, bool) {
        let holds = self.holds.borrow();
        (
            holds.iter().any(|hold| hold.motion.contains_pointer()),
            holds.iter().any(|hold| hold.focus.contains_focus()),
        )
    }

    /// The pointer moved, a key was pressed or a control was left or entered: shows
    /// them, and hides them again after three seconds.
    fn activity(self: &Rc<Self>) {
        self.last_activity.set(Instant::now());
        self.refresh_chrome();
    }

    /// Shows or hides the header and the controls as [`chrome`] says, and sets the
    /// timer for the next time that changes.
    fn refresh_chrome(self: &Rc<Self>) {
        if let Some(timer) = self.hide.borrow_mut().take() {
            timer.remove();
        }
        let idle = self.last_activity.get().elapsed();
        let (over, focused) = self.held();
        let shown = !self.hides.get() || chrome::shown(idle, over, focused);
        for control in [
            self.header.upcast_ref::<gtk::Widget>(),
            self.previous.upcast_ref::<gtk::Widget>(),
            self.next.upcast_ref(),
            self.zoom_box.upcast_ref(),
        ] {
            if shown {
                control.remove_css_class("hoard-viewer-hidden");
            } else {
                control.add_css_class("hoard-viewer-hidden");
            }
            control.set_can_target(shown);
        }
        let due = chrome::recheck_in(idle, over, focused).filter(|_| self.hides.get());
        if let Some(due) = due {
            let weak = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(due + Duration::from_millis(20), move || {
                if let Some(page) = weak.upgrade() {
                    page.hide.borrow_mut().take();
                    page.refresh_chrome();
                }
            });
            *self.hide.borrow_mut() = Some(timer);
        }
    }

    /// Takes a key; whether the viewer used it.
    fn key(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        self.activity();
        let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = modifiers.contains(gdk::ModifierType::ALT_MASK);
        let plain = !ctrl && !alt && !modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        let count = self.state.borrow().as_ref().and_then(|state| state.count);
        // Keys that move through the items or zoom are the media's: with the focus in
        // the details, they are for what is there (selecting text).
        if !matches!(key, gdk::Key::Escape | gdk::Key::F9 | gdk::Key::F11)
            && self.focus_in_details()
        {
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::Escape if plain => {
                if self.is_fullscreen() {
                    self.set_fullscreen(false);
                } else if self.narrow.get() && self.details_open.get() {
                    self.set_details(false);
                } else {
                    self.pop();
                }
            }
            gdk::Key::F9 if plain => self.set_details(!self.details_open.get()),
            gdk::Key::F11 if plain => self.toggle_fullscreen(),
            gdk::Key::Page_Up | gdk::Key::Left if plain => self.viewer.previous(),
            gdk::Key::Page_Down | gdk::Key::Right if plain => self.viewer.next(),
            gdk::Key::Home if plain => self.viewer.go(0),
            gdk::Key::End if plain => {
                if let Some(count) = count {
                    self.viewer.go(count.saturating_sub(1));
                }
            }
            gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add if ctrl && !alt => {
                if self.zoom_buttons() {
                    self.picture.zoom_in();
                }
            }
            gdk::Key::minus | gdk::Key::KP_Subtract if ctrl && !alt => {
                if self.zoom_buttons() {
                    self.picture.zoom_out();
                }
            }
            gdk::Key::_0 | gdk::Key::KP_0 if ctrl && !alt => {
                if self.zoom_buttons() {
                    self.picture.fit();
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Whether the keyboard's focus is in the details.
    fn focus_in_details(&self) -> bool {
        self.window()
            .and_then(|window| gtk::prelude::GtkWindowExt::focus(&window))
            .is_some_and(|focus| focus.is_ancestor(self.pane.widget()))
    }

    /// Opens or closes the details, and tells the window.
    fn set_details(&self, open: bool) {
        if self.details_open.replace(open) == open {
            return;
        }
        self.apply_details();
        (self.details_changed)(open);
    }

    /// Has the pane, the sheet and the button show whether the details are open.
    fn apply_details(&self) {
        let open = self.details_open.get();
        self.details_button.set_active(open);
        self.split.set_show_sidebar(open);
        self.sheet.set_open(open);
        self.update_buttons();
        self.fit_media();
    }

    /// The page became narrow or wide: the details move to the sheet or the pane.
    fn set_narrow(&self, narrow: bool) {
        if self.narrow.replace(narrow) == narrow {
            return;
        }
        self.multi
            .set_layout_name(if narrow { NARROW_LAYOUT } else { WIDE_LAYOUT });
        // The sheet has its own header's place: none, the sheet shows the title large.
        self.pane.header().set_visible(!narrow);
        self.size_sheet();
        self.update_buttons();
        self.fit_media();
    }

    /// Limits the sheet to its share of the page's height, so that the media keeps the rest.
    fn size_sheet(&self) {
        self.pane.set_max_height(
            self.narrow
                .get()
                .then(|| (f64::from(self.ruler.height()) * SHEET_SHARE) as i32),
        );
    }

    /// Fits the media into what the sheet leaves above it: a bottom sheet does not
    /// resize what it lies over, so the room is made by a margin as tall as the sheet.
    fn fit_media(&self) {
        let height = if self.narrow.get() {
            self.sheet.sheet_height()
        } else {
            0
        };
        self.toolbar.set_margin_bottom(height);
    }

    /// The window controls: at the window's end, in the header of whichever of the media
    /// and the pane is there, and none while fullscreen.
    fn update_buttons(&self) {
        let shown = !self.is_fullscreen();
        let beside = !self.narrow.get() && self.details_open.get();
        self.header.set_show_start_title_buttons(shown);
        self.header.set_show_end_title_buttons(shown && !beside);
        self.pane
            .header()
            .set_show_end_title_buttons(shown && beside);
    }

    /// Whether the picture is what is shown, which its zoom keys and buttons are for.
    fn zoom_buttons(&self) -> bool {
        self.shown.get().is_some_and(shown::zoom_buttons)
    }

    fn act(self: &Rc<Self>) {
        match self.action.get() {
            Action::ReadAgain => self.viewer.retry(),
            Action::FetchAgain => {
                *self.fetched.borrow_mut() = None;
                if let Some(state) = self.state.borrow().clone() {
                    self.fetch_if_needed(&state);
                    self.draw();
                }
            }
            Action::Go(position) => self.viewer.go(position),
            Action::Back => self.pop(),
        }
    }

    fn window(&self) -> Option<gtk::Window> {
        self.page.root().and_downcast::<gtk::Window>()
    }

    fn is_fullscreen(&self) -> bool {
        self.window().is_some_and(|window| window.is_fullscreen())
    }

    fn set_fullscreen(&self, on: bool) {
        if let Some(window) = self.window() {
            if on && !window.is_fullscreen() {
                self.made_fullscreen.set(true);
            }
            window.set_fullscreened(on);
        }
    }

    fn toggle_fullscreen(&self) {
        self.set_fullscreen(!self.is_fullscreen());
    }

    /// Follows the window's fullscreen state: the button, and the header's window
    /// controls, which are hidden while fullscreen.
    fn watch_window(self: &Rc<Self>) {
        let Some(window) = self.window() else { return };
        if self.window.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let handler = window.connect_fullscreened_notify(move |_| {
            if let Some(page) = weak.upgrade() {
                page.fullscreen_changed();
            }
        });
        *self.window.borrow_mut() = Some((window, handler));
        self.fullscreen_changed();
    }

    fn fullscreen_changed(&self) {
        let on = self.is_fullscreen();
        if !on {
            self.made_fullscreen.set(false);
        }
        self.fullscreen.set_icon_name(if on {
            "view-restore-symbolic"
        } else {
            "view-fullscreen-symbolic"
        });
        self.fullscreen.set_tooltip_text(Some(if on {
            strings::viewer_leave_fullscreen()
        } else {
            strings::viewer_fullscreen()
        }));
        self.update_buttons();
    }

    /// The zoom changed: the level on its button, which steps are left, and whether the
    /// back gesture is withheld, which it is until the picture fits again.
    fn zoom_changed(&self) {
        let zoom = self.picture.zoom();
        self.zoom_level.set_label(
            &zoom
                .as_ref()
                .map(|zoom| strings::viewer_zoom_percent(u64::from(zoom.percent())))
                .unwrap_or_default(),
        );
        self.zoom_level.set_sensitive(zoom.is_some());
        self.zoom_in
            .set_sensitive(zoom.as_ref().is_some_and(|zoom| zoom.can_zoom_in()));
        self.zoom_out
            .set_sensitive(zoom.as_ref().is_some_and(|zoom| zoom.can_zoom_out()));
        let page = self.shown.get().unwrap_or(Page::Picture);
        self.page
            .set_can_pop(shown::can_pop(page, zoom.as_ref().map(|zoom| zoom.fits())));
    }

    /// Takes a state of the core's viewer.
    fn take(self: &Rc<Self>, state: ViewerState) {
        let id = state.item.as_ref().map(|item| item.id.clone());
        if *self.item.borrow() != id {
            self.new_item(&state);
        }
        if state.tile.is_some() {
            self.tile.set(state.tile);
        }
        if state.status != hoard_core::viewer::ViewerStatus::Gone && state.count.is_some() {
            self.count_before.set(state.count);
        }
        self.fetch_if_needed(&state);
        *self.state.borrow_mut() = Some(state);
        self.draw();
    }

    /// Another item: it starts fitted, with the grid's thumbnail.
    fn new_item(self: &Rc<Self>, state: &ViewerState) {
        *self.item.borrow_mut() = state.item.as_ref().map(|item| item.id.clone());
        self.loads.set(self.loads.get() + 1);
        if let Some(loading) = self.loading.borrow_mut().take() {
            loading.abort();
        }
        *self.fetched.borrow_mut() = None;
        self.file.set(FileState::Idle);
        if let Some(token) = self.thumbnail_token.take() {
            self.thumbnails.cancel(token);
        }
        *self.thumbnail.borrow_mut() = None;
        self.picture.clear();
        self.zoom_changed();
        if let Some(timer) = self.wait.borrow_mut().take() {
            timer.remove();
        }
        self.spinner.set_visible(false);
        if let Some(item) = &state.item {
            self.show_thumbnail(item, state.tile.unwrap_or(0));
        }
    }

    /// Shows the grid's thumbnail of `item` at once if it is held, the large one, else the
    /// small one, and asks for the large one.
    fn show_thumbnail(self: &Rc<Self>, item: &ViewerItem, position: u64) {
        let Some(thumbnails) = &item.thumbnail else {
            return;
        };
        if let Some(Shown::Texture(texture)) = self.thumbnails.known(&thumbnails.large) {
            self.set_thumbnail(texture);
            return;
        }
        if let Some(Shown::Texture(texture)) = self.thumbnails.known(&thumbnails.small) {
            self.set_thumbnail(texture);
        }
        let (weak, id) = (Rc::downgrade(self), item.id.clone());
        let token = self
            .thumbnails
            .want(thumbnails.large.clone(), position, move |shown, _| {
                let Some(page) = weak.upgrade() else { return };
                page.thumbnail_token.set(None);
                if let Shown::Texture(texture) = shown
                    && page.item.borrow().as_deref() == Some(id.as_str())
                {
                    page.set_thumbnail(texture);
                    page.draw();
                }
            });
        self.thumbnail_token.set(Some(token));
    }

    fn set_thumbnail(&self, texture: gdk::Texture) {
        *self.thumbnail.borrow_mut() = Some(texture.clone());
        self.picture.set_thumbnail(Some(texture));
    }

    /// Fetches the picture's file when the item is ready and it has not been asked for.
    fn fetch_if_needed(self: &Rc<Self>, state: &ViewerState) {
        let Some((_, file)) = shown::file_to_fetch(state) else {
            return;
        };
        if self.fetched.borrow().as_deref() == Some(file.request.url.as_str()) {
            return;
        }
        *self.fetched.borrow_mut() = Some(file.request.url.clone());
        self.file.set(FileState::Fetching);
        let load = self.loads.get() + 1;
        self.loads.set(load);
        if let Some(loading) = self.loading.borrow_mut().take() {
            loading.abort();
        }
        // Dropping the fetch, with the task that waits for it, cancels the request.
        let fetched = self.thumbnails.fetch(file.request.clone());
        let weak = Rc::downgrade(self);
        let handle = glib::spawn_future_local(async move {
            let answer = file::load(fetched).await;
            let Some(page) = weak.upgrade() else { return };
            if page.loads.get() == load {
                page.arrived(answer);
            }
        });
        *self.loading.borrow_mut() = Some(handle);
    }

    fn arrived(self: &Rc<Self>, answer: Answer) {
        match answer {
            Answer::Decoded(texture) => {
                self.file.set(FileState::Decoded);
                self.picture.set_picture(texture);
            }
            Answer::CouldNotDecode => self.file.set(FileState::CouldNotDecode),
            Answer::CouldNotFetch => self.file.set(FileState::CouldNotFetch),
        }
        self.draw();
    }

    /// Shows what the last state and the file's say.
    fn draw(self: &Rc<Self>) {
        let state = self.state.borrow().clone();
        let Some(state) = state else { return };
        let file = self.file.get();
        let page = shown::page(&state, file, self.count_before.get());
        let item = state.item.as_ref();

        self.pane.show(&state);
        let name = shown::title(item);
        self.title.set_title(&name);
        self.title
            .set_subtitle(&shown::position_line(&state).unwrap_or_default());
        self.page.set_title(if name.is_empty() {
            strings::app_name()
        } else {
            &name
        });
        self.previous.set_visible(state.has_previous);
        self.next.set_visible(state.has_next);

        self.shown.set(Some(page));
        let media = matches!(page, Page::Picture);
        self.zoom_box.set_visible(media);
        self.zoom_group.set_visible(shown::zoom_buttons(page));
        self.zoom_changed();
        self.hides
            .set(shown::hides_chrome(page, item.map(|item| item.kind), false));
        self.refresh_chrome();

        match page {
            Page::Picture => self.stack.set_visible_child_name(PICTURE),
            Page::Playback => {
                if self.thumbnail.borrow().is_some() {
                    self.stack.set_visible_child_name(PICTURE);
                } else {
                    let kind = item.map(|item| item.kind);
                    self.icon.set_icon_name(Some(kind_icon(
                        kind.unwrap_or(hoard_core::grid::ItemKind::Other),
                        false,
                    )));
                    self.stack.set_visible_child_name(ICON);
                }
            }
            Page::CantPlay => {}
            Page::CantShowImage => {
                self.show_status(
                    "image-x-generic-symbolic",
                    strings::viewer_cant_show_image(),
                    Some(strings::viewer_cant_show_image_body().to_owned()),
                    None,
                );
            }
            Page::OtherKind => {
                let file = item.and_then(|item| item.file.as_ref());
                let kind = file
                    .and_then(|file| file.type_name.as_deref())
                    .unwrap_or(strings::viewer_kind_file());
                let size = file.map_or(0, |file| file.size);
                self.show_status(
                    &type_icon(file.and_then(|file| file.media_type.as_deref())),
                    &name,
                    Some(strings::viewer_file_kind_and_size(
                        kind,
                        &glib::format_size(size),
                    )),
                    None,
                );
            }
            Page::Failed {
                reason,
                can_retry,
                fetch,
            } => self.show_status(
                "dialog-warning-symbolic",
                strings::viewer_could_not_load(),
                Some(reason.to_owned()),
                can_retry.then_some((
                    strings::try_again(),
                    if fetch {
                        Action::FetchAgain
                    } else {
                        Action::ReadAgain
                    },
                )),
            ),
            Page::Gone { next } => self.show_status(
                "user-trash-symbolic",
                strings::viewer_gone(),
                Some(strings::viewer_gone_body().to_owned()),
                Some(if let Some(position) = next {
                    (strings::viewer_next_item(), Action::Go(position))
                } else {
                    (strings::viewer_back_to_grid(), Action::Back)
                }),
            ),
        }
        self.wait_for(shown::waiting(&state, file));
    }

    fn show_status(
        &self,
        icon: &str,
        title: &str,
        description: Option<String>,
        button: Option<(&str, Action)>,
    ) {
        self.status.set_icon_name(Some(icon));
        self.status.set_title(title);
        self.status.set_description(description.as_deref());
        match button {
            Some((label, action)) => {
                self.status_button.set_label(label);
                self.action.set(action);
                self.status_button.set_visible(true);
            }
            None => self.status_button.set_visible(false),
        }
        self.stack.set_visible_child_name(STATUS);
    }

    /// A spinner over the media once it has been waited for for more than a second.
    fn wait_for(self: &Rc<Self>, waiting: bool) {
        if !waiting {
            if let Some(timer) = self.wait.borrow_mut().take() {
                timer.remove();
            }
            self.spinner.set_visible(false);
        } else if self.wait.borrow().is_none() && !self.spinner.is_visible() {
            let weak = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(SPINNER_AFTER, move || {
                if let Some(page) = weak.upgrade() {
                    page.wait.borrow_mut().take();
                    page.spinner.set_visible(true);
                }
            });
            *self.wait.borrow_mut() = Some(timer);
        }
    }
}

impl Drop for ViewerPage {
    fn drop(&mut self) {
        self.viewer.unwatch(self.watch);
        for timer in [self.hide.take(), self.wait.take()].into_iter().flatten() {
            timer.remove();
        }
        if let Some(loading) = self.loading.take() {
            loading.abort();
        }
        if let Some(token) = self.thumbnail_token.take() {
            self.thumbnails.cancel(token);
        }
        if let Some((window, handler)) = self.window.take() {
            window.disconnect(handler);
            // Fullscreen is not kept, if it was the viewer that made it: a window that
            // was fullscreen before the viewer opened stays so.
            if self.made_fullscreen.get() {
                window.set_fullscreened(false);
            }
        }
    }
}

/// The symbolic icon for a media type: the first of the type's icons the theme has.
fn type_icon(media_type: Option<&str>) -> String {
    const FALLBACK: &str = "text-x-generic-symbolic";
    let Some(content_type) = media_type.and_then(gio::content_type_from_mime_type) else {
        return FALLBACK.to_owned();
    };
    let icon = gio::content_type_get_symbolic_icon(&content_type);
    let (Some(themed), Some(display)) = (
        icon.downcast_ref::<gio::ThemedIcon>(),
        gdk::Display::default(),
    ) else {
        return FALLBACK.to_owned();
    };
    let theme = gtk::IconTheme::for_display(&display);
    themed
        .names()
        .iter()
        .find(|name| theme.has_icon(name))
        .map_or_else(|| FALLBACK.to_owned(), |name| name.to_string())
}
