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
use hoard_core::grid::{GridModel, ItemKind, PathStep, Tile};
use hoard_core::listener::ListenerError;
use hoard_core::query::QueryEditor;
use hoard_core::shell::{Abilities, Place};
use hoard_core::viewer::{
    ItemViewer, ViewerAttachment, ViewerItem, ViewerListener, ViewerState, ViewerStatus,
};

use crate::grid::layout::kind_icon;
use crate::grid::thumbnails::{Shown, Thumbnails, Token};
use crate::grid::tile_menu::{menu_item, state_section};
use crate::item_actions::{ItemActions, Target};
use crate::item_states::{
    Acted, Change, Command, Leaving, Run, Sight, Stage, StateActions, Subject, Undone, leaves,
    next_position,
};
use crate::strings;
use crate::tag_entry::DetailsEvents;
use crate::toasts::Toasts;

use self::animation::{Frame, Glycin, MainLoop, Playing};
use self::controls::{Control, Controls};
use self::details_pane::{DetailsPane, PaneEvents};
use self::editing::{Edits, EscapeState, EscapeStep, escape_step};
use self::file::Answer;
use self::picture::Picture;
use self::playback::{AtEnd, Codec, PlayKey, Seek, Toggle, Transport};
use self::player::{Event, Media, Player};
use self::shown::{FileState, Page};
use self::wheel::{ScrollWheel, Stepper};
use self::zoom::LevelKey;

/// When the header and the controls hide.
pub mod chrome;

/// The frames of an animated picture.
pub mod animation;

/// The control bar of a video or a sound and its menus.
pub mod controls;

/// What the details pane shows for a state, with no GTK.
pub mod details;

/// The details pane's widget.
pub mod details_pane;

/// Editing the tags: the commands, their toasts, Escape's order.
pub mod editing;

/// The picture's file: fetched and decoded.
pub mod file;

/// The widget that draws the picture.
pub mod picture;

/// The rules of playing a video or a sound, with no widgets.
pub mod playback;

/// The player of one video or sound.
pub mod player;

/// What the viewer shows for a state, with no GTK.
pub mod shown;

/// The `hoard://` source element the player reads the file through.
pub mod source;

/// What the rows picked from decide: the stars, a date's day, the lists.
pub mod pick_rows;

/// The widgets of the rows picked from.
pub mod pick_widgets;

/// The widgets of a row typed in.
pub mod row_widgets;

/// The state of the editing form's rows that are typed in.
pub mod text_rows;

/// A picture's zoom and pan, with no GTK.
pub mod zoom;

/// What the scroll wheel does, with no GTK.
pub mod wheel;

/// The width under which the details are a sheet over the media.
const NARROW: &str = "max-width: 700sp";

/// The width under which the control bar spans the window and puts the volume and the
/// subtitles in the playback menu.
const NARROWER: &str = "max-width: 500sp";

/// How much of the page's height the sheet may take.
const SHEET_SHARE: f64 = 0.45;

/// The layouts of the page's `AdwMultiLayoutView`.
const WIDE_LAYOUT: &str = "wide";
const NARROW_LAYOUT: &str = "narrow";

/// Asks about an item before a delete for good or a mark that hides.
type AskFirst = Box<dyn Fn(Change, Subject, Box<dyn FnOnce()>)>;

/// What the page tells the window.
pub struct ViewerEvents {
    /// A tag or collection chip of the details was pressed: go to that place, whose
    /// name and path (its ancestors, nearest last) these are.
    pub go_to: Box<dyn Fn(Place, String, Vec<PathStep>)>,
    /// The details were opened or closed.
    pub details_changed: Box<dyn Fn(bool)>,
    /// Repeat was turned on or off in the playback menu.
    pub repeat_changed: Box<dyn Fn(bool)>,
    /// The item's state is to be changed; the last is called if that is undone.
    pub state_action: Box<dyn Fn(Change, Subject, Undone)>,
    /// The item is to be asked about and, on yes, deleted for good or marked sensitive,
    /// which takes it from view; the last is called once it has been.
    pub ask_first: AskFirst,
    /// Whether the key being pressed repeats because it is held.
    pub is_repeat: Box<dyn Fn() -> bool>,
}

/// What editing the details needs of the window.
pub struct EditSetup {
    /// Suggests the tags typed.
    pub editor: Arc<QueryEditor>,
    /// Where the toasts of a failed edit go.
    pub toasts: Rc<Toasts>,
}

/// The wait for the media after which a spinner shows.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// The stack's children.
const PICTURE: &str = "picture";
const VIDEO: &str = "video";
const SOUND: &str = "sound";
const ICON: &str = "icon";
const STATUS: &str = "status";

thread_local! {
    /// The volume and whether it is muted, kept from item to item for the session.
    static VOLUME: Cell<(f64, bool)> = const { Cell::new((1.0, false)) };
}

/// What the status page's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Reads the item again.
    ReadAgain,
    /// Fetches the file again.
    FetchAgain,
    /// Hands the original to the system's app chooser.
    OpenWith,
    /// Goes to the item at this position.
    Go(u64),
    /// Takes the item out of the Trash.
    Restore,
    Back,
}

/// Sends the viewer's states to the main loop.
pub(crate) struct States(pub(crate) UnboundedSender<ViewerState>);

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
    /// What the page is the child of: its breakpoints choose the layout.
    root: adw::BreakpointBin,
    /// The breakpoint under which the control bar is narrow.
    narrower: adw::Breakpoint,
    /// Reports the page's size.
    ruler: gtk::DrawingArea,
    split: adw::OverlaySplitView,
    sheet: adw::BottomSheet,
    pane: Rc<DetailsPane>,
    /// The commands that edit the item's tags; none without a core.
    edits: Option<Rc<Edits>>,
    abilities: Cell<Abilities>,
    details_button: gtk::ToggleButton,
    /// The header's item menu, and the section of it that holds Fullscreen.
    item_button: gtk::MenuButton,
    fullscreen_section: gio::Menu,
    /// The actions of that menu, in the group `viewer` of the page.
    item_group: gio::SimpleActionGroup,
    /// Copy and Open in Another App; none when the app has no core.
    actions: Option<Rc<ItemActions>>,
    /// The header's Mark as Triaged, Move to Trash and Restore.
    triage_button: gtk::Button,
    trash_button: gtk::Button,
    restore_button: gtk::Button,
    state_action: Box<dyn Fn(Change, Subject, Undone)>,
    ask_first: AskFirst,
    /// Whether the person sees sensitive items here.
    sight: Cell<Sight>,
    /// The header's mark of a sensitive item.
    sensitive_mark: gtk::Image,
    is_repeat: Box<dyn Fn() -> bool>,
    /// What is being gone through, for which items leave it.
    run: Run,
    /// What was done to the grid's items, before this viewer and under it, which says
    /// what left the run: it is stepped over after an action.
    left: RefCell<Leaving>,
    /// The action on the item shown that its state may not yet say.
    acted: RefCell<Acted>,
    /// Whether the details are open, as a pane or as a sheet.
    details_open: Cell<bool>,
    /// Whether the page is in its narrow layout, where the details are a sheet.
    narrow: Cell<bool>,
    details_changed: Box<dyn Fn(bool)>,
    multi: adw::MultiLayoutView,
    viewer: Arc<ItemViewer>,
    back: gtk::Button,
    /// The grid's model, which the viewer follows, kept for as long as the viewer is.
    model: Option<Arc<GridModel>>,
    watch: u64,
    thumbnails: Rc<Thumbnails>,
    toolbar: adw::ToolbarView,
    header: adw::HeaderBar,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    picture: Picture,
    /// A video's pictures, once the first has come.
    video: gtk::Picture,
    /// A sound's page's title and description, under its placeholder.
    sound_title: gtk::Label,
    sound_description: gtk::Label,
    /// The tinted square of a sound's page, and the cover shown in its place.
    sound_art: gtk::Box,
    sound_cover: gtk::Picture,
    /// Around the cover, at its width: in the box alone, a picture grows with the height
    /// there is for it.
    cover_clamp: adw::Clamp,
    /// The fetch of the item's cover, kept once it was asked for.
    cover: RefCell<Option<glib::JoinHandle<()>>>,
    controls: Rc<Controls>,
    icon: gtk::Image,
    status: adw::StatusPage,
    status_button: gtk::Button,
    action: Cell<Action>,
    spinner: adw::Spinner,
    /// Over the media while an animation is paused.
    play_glyph: gtk::Image,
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
    /// The frames of the animation shown.
    animation: RefCell<Option<Playing>>,
    /// Whether an animation was showing when the press on the media began.
    pressed_on_animation: Cell<bool>,
    /// The player of the video or sound shown.
    player: RefCell<Option<Player>>,
    /// The URL the player was started on.
    played: RefCell<Option<String>>,
    /// Counts the players started: an event of an earlier one is dropped.
    plays: Cell<u64>,
    /// Whether it is to play rather than be paused, and whether it stopped at its end.
    transport: Cell<Transport>,
    /// Whether a seek is waited for, or the stream is buffering.
    seeking: Cell<bool>,
    buffering: Cell<bool>,
    /// Whether the video's first picture has come.
    first_frame: Cell<bool>,
    length: Cell<Option<Duration>>,
    position: Cell<Duration>,
    /// The streams of the file, once known.
    media: RefCell<Media>,
    /// The format of the stream of the item's kind that has no decoder, once known.
    missing: RefCell<Option<Codec>>,
    repeat: Cell<bool>,
    repeat_changed: Box<dyn Fn(bool)>,
    /// What the plain wheel does, read at each scroll.
    scroll_wheel: Rc<Cell<ScrollWheel>>,
    /// Counts the wheel's and the touchpad's travel into items.
    stepper: RefCell<Stepper>,
    /// The count of the grid's items the last state of an item that was there had.
    count_before: Cell<Option<u64>>,
    /// The page the last state is shown as, and whether the header and the controls hide
    /// over it.
    shown: Cell<Option<Page>>,
    hides: Cell<bool>,
    /// Whether the viewer made the window fullscreen, which it then leaves when it goes.
    made_fullscreen: Cell<bool>,
    wait: RefCell<Option<glib::SourceId>>,
    last_activity: Cell<Instant>,
    /// When a press on the media revealed the controls, until the double-click time has
    /// passed since.
    revealed_by_press: Cell<Option<Instant>>,
    last_pointer: Cell<(f64, f64)>,
    hide: RefCell<Option<glib::SourceId>>,
    window: RefCell<Option<(gtk::Window, glib::SignalHandlerId)>>,
}

impl ViewerPage {
    /// A page over `viewer`, which follows `model`'s items; `thumbnails` is where the
    /// grid's thumbnails are had from, and the file is fetched. `details` is whether the
    /// details are open; `repeat` whether Repeat is on; `scroll_wheel` what the plain
    /// wheel does; `from` the run of the tiles it was opened from, and what was done to
    /// their items.
    #[allow(
        clippy::too_many_arguments,
        reason = "each is one thing the caller has at hand, and a record of them would only be built to be taken apart"
    )]
    pub fn new(
        viewer: Arc<ItemViewer>,
        model: Option<Arc<GridModel>>,
        thumbnails: Rc<Thumbnails>,
        actions: Option<Rc<ItemActions>>,
        details: bool,
        repeat: bool,
        scroll_wheel: Rc<Cell<ScrollWheel>>,
        events: ViewerEvents,
        editing: Option<EditSetup>,
        abilities: Abilities,
        sight: Sight,
        from: (Run, Leaving),
    ) -> Rc<ViewerPage> {
        let picture = Picture::new();
        picture.set_scroll_wheel(scroll_wheel.clone());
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
        let video = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .hexpand(true)
            .vexpand(true)
            .build();
        let sound_title = gtk::Label::builder()
            .css_classes(["title-2"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let sound_description = gtk::Label::builder()
            .css_classes(["dim-label"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let sound_art = gtk::Box::builder()
            .css_classes(["hoard-viewer-sound-art"])
            .width_request(240)
            .height_request(240)
            .halign(gtk::Align::Center)
            .build();
        sound_art.append(
            &gtk::Image::builder()
                .icon_name("audio-x-generic-symbolic")
                .pixel_size(96)
                .hexpand(true)
                .vexpand(true)
                .css_classes(["hoard-viewer-icon"])
                .build(),
        );
        let sound_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::Center)
            .margin_top(48)
            .margin_bottom(84)
            .margin_start(12)
            .margin_end(12)
            .build();
        let sound_cover = gtk::Picture::builder()
            .css_classes(["hoard-viewer-sound-cover"])
            .overflow(gtk::Overflow::Hidden)
            .can_shrink(false)
            .halign(gtk::Align::Center)
            .build();
        let cover_clamp = adw::Clamp::builder()
            .unit(adw::LengthUnit::Px)
            .child(&sound_cover)
            .visible(false)
            .build();
        sound_box.append(&sound_art);
        sound_box.append(&cover_clamp);
        sound_title.set_margin_top(18);
        sound_box.append(&sound_title);
        sound_box.append(&sound_description);
        // Scrolls only in a window too low for it, which it then does not make taller.
        let sound = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&sound_box)
            .build();
        stack.add_named(&picture, Some(PICTURE));
        stack.add_named(&video, Some(VIDEO));
        stack.add_named(&sound, Some(SOUND));
        stack.add_named(&icon, Some(ICON));
        stack.add_named(&status, Some(STATUS));
        let page_slot: Rc<RefCell<std::rc::Weak<ViewerPage>>> = Rc::default();
        let controls = Controls::new({
            let page_slot = page_slot.clone();
            move |control| {
                let page = page_slot.borrow().upgrade();
                if let Some(page) = page {
                    page.control(control);
                }
            }
        });

        let spinner = adw::Spinner::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(48)
            .height_request(48)
            .visible(false)
            .can_target(false)
            .build();
        let play_glyph = gtk::Image::builder()
            .icon_name("media-playback-start-symbolic")
            .pixel_size(32)
            .width_request(64)
            .height_request(64)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .css_classes(["osd", "circular", "hoard-viewer-play-glyph"])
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
        overlay.add_overlay(&play_glyph);
        overlay.add_overlay(&previous);
        overlay.add_overlay(&next);
        overlay.add_overlay(&zoom_box);
        overlay.add_overlay(controls.widget());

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
        let sensitive_mark = gtk::Image::from_icon_name("view-conceal-symbolic");
        sensitive_mark.set_tooltip_text(Some(strings::sensitive()));
        sensitive_mark.update_property(&[gtk::accessible::Property::Label(strings::sensitive())]);
        sensitive_mark.set_visible(false);
        header.pack_start(&sensitive_mark);
        let (item_menu, fullscreen_section) = item_menu(false);
        let item_button = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text(strings::item_menu())
            .menu_model(&item_menu)
            .focus_on_click(false)
            .build();
        header.pack_end(&item_button);
        let details_button = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text(strings::details())
            .focus_on_click(false)
            .build();
        header.pack_end(&details_button);
        // Packed after Details, so that they sit before it, the check mark first.
        let state_button = |icon: &str, tooltip: &str| {
            gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .focus_on_click(false)
                .visible(false)
                .build()
        };
        // Where those two are not, in the Trash. No icon says it, so it has its label.
        let restore_button = gtk::Button::builder()
            .label(strings::restore())
            .focus_on_click(false)
            .visible(false)
            .build();
        header.pack_end(&restore_button);
        let trash_button = state_button("user-trash-symbolic", strings::move_to_trash());
        header.pack_end(&trash_button);
        let triage_button = state_button("object-select-symbolic", strings::mark_as_triaged());
        header.pack_end(&triage_button);
        let toolbar = adw::ToolbarView::builder()
            .extend_content_to_top_edge(true)
            .top_bar_style(adw::ToolbarStyle::Flat)
            .content(&overlay)
            .build();
        toolbar.add_top_bar(&header);

        let go_to: Rc<dyn Fn(Place, String, Vec<PathStep>)> = Rc::from(events.go_to);
        let editor = editing.as_ref().map(|setup| setup.editor.clone());
        let edits = editing.map(|setup| {
            let slot = page_slot.clone();
            let edits = Edits::new(
                viewer.clone(),
                setup.toasts,
                Box::new(move || {
                    let page = slot.borrow().upgrade();
                    if let Some(page) = page {
                        page.refresh_busy();
                    }
                }),
            );
            edits.set_make_tags(abilities.make_tags);
            edits
        });
        let (run, left) = from;
        let pane = DetailsPane::new(
            PaneEvents {
                go_to: Box::new({
                    let go_to = go_to.clone();
                    move |place, name, path| go_to(place, name, path)
                }),
                retry: Box::new({
                    let viewer = viewer.clone();
                    move || viewer.retry()
                }),
                tag_events: Box::new({
                    let edits = edits.clone();
                    let slot = page_slot.clone();
                    move || tag_events(edits.clone(), slot.clone(), go_to.clone())
                }),
                field: Box::new({
                    let edits = edits.clone();
                    move |item, title, name, change, answered| {
                        if let Some(edits) = &edits {
                            edits.field(item, title, name, change, answered);
                        }
                    }
                }),
                pick: Box::new({
                    let edits = edits.clone();
                    move |item, title, name, change| {
                        if let Some(edits) = &edits {
                            edits.pick(item, title, name, change);
                        }
                    }
                }),
                dropped: Box::new({
                    let edits = edits.clone();
                    move |fields, item| {
                        if let Some(edits) = &edits {
                            edits.dropped(fields, item);
                        }
                    }
                }),
                item_name: Box::new({
                    let slot = page_slot.clone();
                    move || {
                        let page = slot.borrow().upgrade();
                        page.map(|page| page.item_name()).unwrap_or_default()
                    }
                }),
            },
            stack.clone().upcast(),
            editor,
            abilities,
            run,
        );
        let details_changed = events.details_changed;
        let repeat_changed = events.repeat_changed;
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
        // Added last, so that it is the current one where both apply.
        let narrower = adw::Breakpoint::new(
            adw::BreakpointCondition::parse(NARROWER).expect("the breakpoint condition parses"),
        );
        root.add_breakpoint(narrower.clone());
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
            narrower,
            ruler,
            split,
            sheet,
            pane,
            edits,
            abilities: Cell::new(abilities),
            details_button,
            item_button,
            fullscreen_section,
            item_group: gio::SimpleActionGroup::new(),
            actions,
            triage_button,
            trash_button,
            restore_button,
            state_action: events.state_action,
            ask_first: events.ask_first,
            sight: Cell::new(sight),
            sensitive_mark,
            is_repeat: events.is_repeat,
            run,
            left: RefCell::new(left),
            acted: RefCell::default(),
            details_open: Cell::new(details),
            narrow: Cell::new(false),
            details_changed,
            multi,
            viewer,
            back,
            model,
            watch,
            thumbnails,
            toolbar,
            header,
            title,
            stack,
            picture,
            video,
            sound_title,
            sound_description,
            sound_art,
            sound_cover,
            cover_clamp,
            cover: RefCell::new(None),
            controls,
            icon,
            status,
            status_button,
            action: Cell::new(Action::Back),
            spinner,
            play_glyph,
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
            animation: RefCell::new(None),
            pressed_on_animation: Cell::new(false),
            player: RefCell::new(None),
            played: RefCell::new(None),
            plays: Cell::new(0),
            transport: Cell::new(Transport::started()),
            seeking: Cell::new(false),
            buffering: Cell::new(false),
            first_frame: Cell::new(false),
            length: Cell::new(None),
            position: Cell::new(Duration::ZERO),
            media: RefCell::new(Media::default()),
            missing: RefCell::new(None),
            repeat: Cell::new(repeat),
            repeat_changed,
            scroll_wheel,
            stepper: RefCell::default(),
            count_before: Cell::new(None),
            shown: Cell::new(None),
            hides: Cell::new(true),
            made_fullscreen: Cell::new(false),
            wait: RefCell::new(None),
            last_activity: Cell::new(Instant::now()),
            revealed_by_press: Cell::new(None),
            last_pointer: Cell::new((-1.0, -1.0)),
            hide: RefCell::new(None),
            window: RefCell::new(None),
        });
        *page_slot.borrow_mut() = Rc::downgrade(&this);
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

    /// The tile the grid will hold for the item shown once this viewer is gone, or for
    /// one that left the grid the tile that takes its place; none where no item will be
    /// left, or until the grid is counted.
    pub fn tile_after(&self) -> Option<u64> {
        self.viewer.state().tile_after
    }

    /// Which of the actions on the item's state the header and the menu have, and,
    /// with `keys`, which the keys do.
    fn state_actions(&self, keys: bool) -> StateActions {
        let state = self.state.borrow();
        let Some(state) = state.as_ref() else {
            return StateActions::default();
        };
        let offered = if keys {
            let left = state
                .item
                .as_ref()
                .is_some_and(|item| self.left.borrow().out(self.run, &item.id));
            shown::key_actions(state, self.abilities.get(), self.run, left)
        } else {
            shown::state_actions(state, self.abilities.get(), self.sight.get(), self.run)
        };
        match &state.item {
            Some(item) => self.acted.borrow().mask(&item.id, offered),
            None => offered,
        }
    }

    /// Shows or hides the header's buttons and the menu's entries of those actions.
    fn update_state_actions(&self) {
        let offered = self.state_actions(false);
        for (button, name, on) in [
            (&self.triage_button, "triage", offered.triage),
            (&self.trash_button, "trash", offered.trash),
            (&self.restore_button, "restore", offered.restore),
        ] {
            // A button that goes with the focus in it would leave the page's keys
            // nowhere.
            if !on && button.is_focus() {
                self.stack.grab_focus();
            }
            button.set_visible(on);
            if let Some(action) = self
                .item_group
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(on);
            }
        }
        if let Some(action) = self
            .item_group
            .lookup_action("delete")
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(offered.delete);
        }
        for (name, on) in [
            ("mark-sensitive", offered.mark_sensitive),
            ("hide-as-sensitive", offered.hide_as_sensitive),
            ("mark-not-sensitive", offered.mark_not_sensitive),
        ] {
            if let Some(action) = self
                .item_group
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(on);
            }
        }
    }

    /// Does `change` to the item shown, if it is offered; then, if the item leaves what
    /// is gone through, shows the next one, or goes back to the grid.
    fn change_state(self: &Rc<Self>, change: Change) {
        let Some(state) = self.state.borrow().clone() else {
            return;
        };
        let Some(item) = &state.item else { return };
        let allowed = match change {
            Change::Trash => self.state_actions(true).trash,
            Change::Triage => self.state_actions(true).triage,
            // The header's and the menu's in the Trash, or the button of the page In the
            // Trash.
            Change::Restore => {
                self.state_actions(true).restore
                    || self.abilities.get().triage && state.status == ViewerStatus::Trashed
            }
            Change::DeleteForGood => self.state_actions(true).delete,
            Change::MarkSensitive => self.state_actions(false).mark_sensitive,
            Change::HideAsSensitive => self.state_actions(false).hide_as_sensitive,
            Change::MarkNotSensitive => self.state_actions(false).mark_not_sensitive,
            Change::ReturnToInbox => false,
        };
        if !allowed {
            return;
        }
        self.save_typed();
        let subject = Subject::new(item.id.clone(), Some(self.item_name()));
        // Asked about first; what follows is done once it is answered yes.
        if matches!(change, Change::DeleteForGood | Change::HideAsSensitive) {
            let (page, id) = (Rc::downgrade(self), item.id.clone());
            (self.ask_first)(
                change,
                subject,
                Box::new(move || {
                    if let Some(page) = page.upgrade() {
                        page.taken_from_view(&id);
                    }
                }),
            );
            return;
        }
        let undone: Undone = state.position.map(|position| {
            let page = Rc::downgrade(self);
            Rc::new(move || {
                if let Some(page) = page.upgrade() {
                    page.leave_focus();
                    page.viewer.go(position);
                }
            }) as Rc<dyn Fn()>
        });
        (self.state_action)(change, subject, undone);
        if leaves(self.run, change) {
            self.advance(&state);
        }
    }

    /// The item `id` is being deleted for good, or hidden: shows the next one if it is
    /// still the one shown.
    fn taken_from_view(self: &Rc<Self>, id: &str) {
        let state = self.state.borrow().clone();
        if let Some(state) = state
            && self.item.borrow().as_deref() == Some(id)
        {
            self.advance(&state);
        }
    }

    /// Shows the nearest item to the one of `state` that has not left what is gone
    /// through, or goes back to the grid.
    fn advance(self: &Rc<Self>, state: &ViewerState) {
        let next = state
            .position
            .zip(state.count)
            .and_then(|(position, count)| {
                next_position(position, count, |at| self.has_left(at, state))
            });
        match next {
            Some(next) => {
                self.leave_focus();
                self.viewer.go(next);
            }
            None => self.pop(),
        }
    }

    /// Whether the item at `position` of the run left it; one whose tile is not loaded
    /// counts as not left.
    fn has_left(&self, position: u64, shown: &ViewerState) -> bool {
        let (Some(model), Some(tile), Some(at)) = (&self.model, shown.tile, shown.position) else {
            return false;
        };
        // The tiles are the items after the child folders.
        let Some(children) = tile.checked_sub(at) else {
            return false;
        };
        matches!(
            model.tiles(children + position, 1).pop(),
            Some(Tile::Item { item }) if self.left.borrow().out(self.run, &item.id)
        )
    }

    /// A command got to `stage`.
    pub fn stage(&self, command: &Command, stage: Stage) {
        self.left.borrow_mut().stage(command, stage);
        self.acted
            .borrow_mut()
            .stage(self.item.borrow().as_deref(), command, stage);
        self.update_state_actions();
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
        self.install_item_actions();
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
                    let shown = !page.header.has_css_class("hoard-viewer-hidden");
                    page.revealed_by_press.set(chrome::revealed_by(
                        shown,
                        page.revealed_by_press.get(),
                        Instant::now(),
                    ));
                    page.activity();
                    page.stack.grab_focus();
                }
                click.set_state(gtk::EventSequenceState::None);
            }
        });
        self.toolbar.add_controller(click);

        // A click on a video or an animation plays or pauses it; a double-click on any
        // item, whose two clicks leave playback as it was, is fullscreen. A video's
        // click acts on the press, an animation's on the release, when it is known not to
        // have been a drag.
        let play_click = gtk::GestureClick::new();
        play_click.connect_pressed({
            let weak = weak.clone();
            move |_, presses, _, _| {
                if let Some(page) = weak.upgrade() {
                    page.pressed_on_animation.set(page.animating());
                    page.picture.forget_pinch();
                    page.media_pressed(presses);
                }
            }
        });
        play_click.connect_released({
            let weak = weak.clone();
            move |_, presses, _, _| {
                if let Some(page) = weak.upgrade() {
                    page.media_released(presses);
                }
            }
        });
        self.stack.add_controller(play_click);

        // The wheel steps to the previous or next item, unless the picture, deeper in
        // the tree, took it to zoom or pan; Preferences can turn this off.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        wheel.connect_scroll({
            let weak = weak.clone();
            move |scroll, dx, dy| {
                let Some(page) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let held = gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::SHIFT_MASK
                    | gdk::ModifierType::ALT_MASK;
                // Sideways scrolling never steps.
                if dy == 0.0
                    || dx.abs() > dy.abs()
                    || page.scroll_wheel.get() != ScrollWheel::Items
                    || scroll.current_event_state().intersects(held)
                {
                    return glib::Propagation::Proceed;
                }
                let items = page
                    .stepper
                    .borrow_mut()
                    .scroll(dy, scroll.unit() == gdk::ScrollUnit::Wheel);
                for _ in 0..items.max(0) {
                    page.viewer.next();
                }
                for _ in 0..items.min(0).unsigned_abs() {
                    page.viewer.previous();
                }
                page.activity();
                glib::Propagation::Stop
            }
        });
        wheel.connect_scroll_end({
            let weak = weak.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.stepper.borrow_mut().end();
                }
            }
        });
        self.stack.add_controller(wheel);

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
            move |keys, key, keycode, modifiers| match weak.upgrade() {
                Some(page) => {
                    let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
                    let others = if ctrl && !modifiers.contains(gdk::ModifierType::ALT_MASK) {
                        same_key(keys, keycode)
                    } else {
                        Vec::new()
                    };
                    page.key(key, modifiers, &others)
                }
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
                    let current = root.current_breakpoint();
                    page.set_narrow(current.is_some());
                    page.controls
                        .set_narrow(current.as_ref() == Some(&page.narrower));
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
        let (previous, next, zoom_box, bar) = (
            self.previous.clone(),
            self.next.clone(),
            self.zoom_box.clone(),
            self.controls.bar().clone(),
        );
        for widget in [
            header.upcast::<gtk::Widget>(),
            previous.upcast(),
            next.upcast(),
            zoom_box.upcast(),
            bar.upcast(),
        ] {
            self.hold(&widget);
        }
        // An open menu holds them too.
        self.controls.connect_menu_toggled({
            let weak = weak.clone();
            move || {
                if let Some(page) = weak.upgrade() {
                    page.activity();
                }
            }
        });
        self.item_button.connect_active_notify({
            let weak = weak.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.activity();
                }
            }
        });

        // A window that is hidden takes the spinner's timer with it; shown again, the map
        // handler draws, which starts it anew.
        self.page.connect_unmap({
            let weak = weak.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.wait_for(false);
                }
            }
        });

        // The window's fullscreen state, once the page is in a window. A window shown
        // again after it was closed plays the item again.
        self.page.connect_map({
            let weak = weak.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.watch_window();
                    let state = page.state.borrow().clone();
                    if let Some(state) = state {
                        page.fetch_if_needed(&state);
                        page.play_if_needed(&state);
                        page.draw();
                    }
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

    /// Whether the pointer is over a control or a menu is open, and whether focus is in
    /// a control.
    fn held(&self) -> (bool, bool) {
        let holds = self.holds.borrow();
        (
            holds.iter().any(|hold| hold.motion.contains_pointer()) || self.menu_open(),
            holds.iter().any(|hold| hold.focus.contains_focus()),
        )
    }

    /// Whether one of the menus of the page is open: the item menu or one of the
    /// control bar's.
    fn menu_open(&self) -> bool {
        self.item_button.is_active() || self.controls.menu_open()
    }

    /// Closes whichever menu is open.
    fn close_menus(&self) {
        self.item_button.popdown();
        self.controls.close_menus();
    }

    /// The item shown, when it is ready and has its file: what Copy and Open in Another
    /// App act on.
    fn item_with_file(&self) -> Option<ViewerItem> {
        let state = self.state.borrow();
        let state = state.as_ref()?;
        let item = state.item.as_ref()?;
        (state.status == ViewerStatus::Ready && item.file.is_some()).then(|| item.clone())
    }

    /// Copies the item shown, or hands it to the app chooser.
    fn item_action(&self, verb: crate::item_actions::Verb) {
        if let (Some(actions), Some(item)) = (&self.actions, self.item_with_file()) {
            actions.do_verb(verb, Target::Item(Box::new(item)));
        }
    }

    /// The item menu's actions, and Fullscreen with them.
    fn install_item_actions(self: &Rc<Self>) {
        use crate::item_actions::Verb;
        let group = &self.item_group;
        let weak = Rc::downgrade(self);
        for (name, run) in [
            (
                "copy",
                (|page: &ViewerPage| page.item_action(Verb::Copy)) as fn(&ViewerPage),
            ),
            ("open-with", |page| page.item_action(Verb::OpenWith)),
            ("open-original", |page| {
                page.item_action(Verb::OpenOriginalWith)
            }),
            ("fullscreen", |page| page.toggle_fullscreen()),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let weak = weak.clone();
            action.connect_activate(move |_, _| {
                if let Some(page) = weak.upgrade() {
                    run(&page);
                }
            });
            group.add_action(&action);
        }
        for (name, button, change) in [
            ("triage", &self.triage_button, Change::Triage),
            ("trash", &self.trash_button, Change::Trash),
            ("restore", &self.restore_button, Change::Restore),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(page) = weak.upgrade() {
                    page.change_state(change);
                }
            });
            button.connect_clicked({
                let action = action.clone();
                move |_| action.activate(None)
            });
            group.add_action(&action);
        }
        // The item menu's alone: the header has no buttons for them.
        for (name, change) in [
            ("delete", Change::DeleteForGood),
            ("mark-sensitive", Change::MarkSensitive),
            ("hide-as-sensitive", Change::HideAsSensitive),
            ("mark-not-sensitive", Change::MarkNotSensitive),
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate({
                let weak = Rc::downgrade(self);
                move |_, _| {
                    if let Some(page) = weak.upgrade() {
                        page.change_state(change);
                    }
                }
            });
            group.add_action(&action);
        }
        self.page.insert_action_group("viewer", Some(group));
        self.update_item_actions();
    }

    /// The state pages' Open in Another App button: none when there is nothing to act
    /// with, as the menu's actions are disabled then.
    fn open_with_button(&self) -> Option<(&'static str, Action)> {
        self.actions
            .is_some()
            .then_some((strings::open_in_another_app(), Action::OpenWith))
    }

    /// Copy and Open in Another App are there while the item has its file to hand over,
    /// Open Original while it keeps one too.
    fn update_item_actions(&self) {
        let item = self
            .actions
            .is_some()
            .then(|| self.item_with_file())
            .flatten();
        for (name, enabled) in item_actions_on(item.as_ref()) {
            if let Some(action) = self
                .item_group
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(enabled);
            }
        }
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
        let double_click = double_click_time();
        let since_press = self.revealed_by_press.get().map(|at| at.elapsed());
        let takes_pointer = chrome::takes_pointer(shown, since_press, double_click);
        let wait = since_press.and_then(|since| double_click.checked_sub(since));
        if wait.is_none() {
            self.revealed_by_press.set(None);
        }
        for control in [
            self.header.upcast_ref::<gtk::Widget>(),
            self.previous.upcast_ref::<gtk::Widget>(),
            self.next.upcast_ref(),
            self.zoom_box.upcast_ref(),
            self.controls.bar().upcast_ref(),
        ] {
            if shown {
                control.remove_css_class("hoard-viewer-hidden");
            } else {
                control.add_css_class("hoard-viewer-hidden");
            }
            control.set_can_target(takes_pointer);
        }
        // The pointer hides with them while a video plays.
        let no_pointer = !shown && self.shown.get() == Some(Page::Playback);
        self.toolbar
            .set_cursor_from_name(no_pointer.then_some("none"));
        // The next change is the end of that wait or the hiding, whichever comes first.
        let hide = chrome::recheck_in(idle, over, focused).filter(|_| self.hides.get());
        let due = wait.filter(|_| shown).into_iter().chain(hide).min();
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
    fn key(
        self: &Rc<Self>,
        key: gdk::Key,
        modifiers: gdk::ModifierType,
        others: &[gdk::Key],
    ) -> glib::Propagation {
        self.activity();
        let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = modifiers.contains(gdk::ModifierType::ALT_MASK);
        let plain = !ctrl && !alt && !modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        let count = self.state.borrow().as_ref().and_then(|state| state.count);
        // Keys that move through the items or zoom are the media's: with the focus in
        // the details, they are for what is there (selecting text).
        let in_details = self.focus_in_details();
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        let add_tags = ctrl && !alt && !shift && matches!(key, gdk::Key::t | gdk::Key::T);
        let mark = ctrl && !alt && !shift && matches!(key, gdk::Key::m | gdk::Key::M);
        let step = plain && matches!(key, gdk::Key::Page_Up | gdk::Key::Page_Down);
        let level = zoom::level_key(key, shift, others).filter(|_| ctrl && !alt);
        if !matches!(key, gdk::Key::Escape | gdk::Key::F9 | gdk::Key::F11)
            && !step
            && !add_tags
            && !mark
            && in_details
        {
            return glib::Propagation::Proceed;
        }
        // With one of the menus open, the keys are the menu's.
        if playback::left_to_menu(self.menu_open() || self.pane.popover_open(), key) {
            return glib::Propagation::Proceed;
        }
        // A video's or a sound's keys: Left and Right seek there.
        if self.controls_shown()
            && let Some(play_key) = playback::play_key(key, plain)
        {
            self.play_key(play_key);
            return glib::Propagation::Stop;
        }
        match key {
            gdk::Key::Escape if plain => self.escape(in_details),
            gdk::Key::t | gdk::Key::T if add_tags => {
                let edits =
                    details::edits(self.state.borrow().as_ref(), self.abilities.get(), self.run);
                if !edits {
                    return glib::Propagation::Proceed;
                }
                self.add_tags();
            }
            gdk::Key::m | gdk::Key::M if mark => {
                if !(self.is_repeat)() {
                    self.change_state(Change::Triage);
                }
            }
            gdk::Key::Delete | gdk::Key::KP_Delete if plain => {
                if !(self.is_repeat)() {
                    self.change_state(shown::delete_key_change(self.state_actions(true)));
                }
            }
            gdk::Key::F9 if plain => self.set_details(!self.details_open.get()),
            gdk::Key::F11 if plain => self.toggle_fullscreen(),
            gdk::Key::c | gdk::Key::C
                if ctrl && !alt && !modifiers.contains(gdk::ModifierType::SHIFT_MASK) =>
            {
                self.item_action(crate::item_actions::Verb::Copy);
            }
            _ if animation::key_pauses(self.animating(), key, plain) => self.toggle_animation(),
            gdk::Key::Page_Up if plain => self.step(false),
            gdk::Key::Page_Down if plain => self.step(true),
            gdk::Key::Left if plain => self.viewer.previous(),
            gdk::Key::Right if plain => self.viewer.next(),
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
            _ if level == Some(LevelKey::Fit) => {
                if self.zoom_buttons() {
                    self.picture.fit();
                }
            }
            _ if level == Some(LevelKey::Full) => {
                if self.zoom_buttons() {
                    self.picture.full_size();
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Steps to the next or the previous item with the focus where it is, but for one on
    /// a chip, which goes to the tag entry, and the suggestions, which close.
    fn step(&self, next: bool) {
        self.leave_focus();
        if next {
            self.viewer.next();
        } else {
            self.viewer.previous();
        }
    }

    /// The focus stays where it is through a step, but for one on a chip, which goes to
    /// the tag entry, and the suggestions, which close.
    fn leave_focus(&self) {
        if let Some(entry) = self.pane.tag_entry() {
            entry.close_suggestions();
            if entry.chip_has_focus() {
                entry.focus_text();
            }
        }
    }

    /// Escape: the first of its steps that has something to do.
    fn escape(self: &Rc<Self>, in_details: bool) {
        let entry = self.pane.tag_entry();
        let state = EscapeState {
            menu: self.menu_open(),
            popover: self.pane.popover_open(),
            suggestions: entry.as_ref().is_some_and(|entry| entry.suggestions_open()),
            row_text: self.pane.row_text_unsaved(),
            tag_text: entry.as_ref().is_some_and(|entry| entry.has_typed_text()),
            focus_in_details: in_details,
            fullscreen: self.is_fullscreen(),
            sheet: self.narrow.get() && self.details_open.get(),
        };
        match escape_step(state) {
            EscapeStep::CloseMenu => self.close_menus(),
            EscapeStep::ClosePopover => self.pane.close_popover(),
            EscapeStep::CloseSuggestions => {
                if let Some(entry) = &entry {
                    entry.close_suggestions();
                }
            }
            EscapeStep::EmptyTagText => {
                if let Some(entry) = &entry {
                    entry.empty_text();
                }
            }
            EscapeStep::PutBackText => self.pane.put_back_text(),
            EscapeStep::FocusMedia => {
                self.stack.grab_focus();
            }
            EscapeStep::LeaveFullscreen => self.set_fullscreen(false),
            EscapeStep::CloseSheet => self.set_details(false),
            EscapeStep::Back => self.pop(),
        }
    }

    /// Ctrl+T: opens the details and puts the focus in the tag entry. Where the form
    /// has given way to something else, it opens the details and does no more.
    fn add_tags(self: &Rc<Self>) {
        if let Some(entry) = self.pane.tag_entry() {
            entry.close_suggestions();
        }
        self.set_details(true);
        if !self.pane.focus_tags() {
            // The pane may not be on screen yet.
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(page) = weak.upgrade() {
                    page.pane.focus_tags();
                }
            });
        }
    }

    /// Saves the text being typed in the details' rows, as the window closes or hides.
    pub fn save_typed(&self) {
        self.pane.save_typed();
    }

    /// Shows the spinners of the edits that are slow, at the ends of their places.
    fn refresh_busy(&self) {
        let Some(edits) = &self.edits else { return };
        if let Some(entry) = self.pane.tag_entry() {
            entry.set_busy(edits.busy(editing::TAGS));
        }
        self.pane.set_busy(&|key| edits.busy(key));
    }

    /// Whether the person sees sensitive items changed, and with it the marks offered.
    pub fn set_sight(&self, sight: Sight) {
        self.sight.set(sight);
        self.update_state_actions();
    }

    /// The role changed: the details turn into the other form, and Ctrl+T goes.
    pub fn set_abilities(self: &Rc<Self>, abilities: Abilities) {
        self.abilities.set(abilities);
        if let Some(edits) = &self.edits {
            edits.set_make_tags(abilities.make_tags);
        }
        self.pane.set_abilities(abilities);
        self.draw();
    }

    /// The item's title, else its file's name, for a toast that comes after it was left.
    fn item_name(&self) -> String {
        let state = self.state.borrow();
        state
            .as_ref()
            .and_then(|state| state.item.as_ref())
            .and_then(|item| {
                item.title
                    .clone()
                    .filter(|title| !title.is_empty())
                    .or_else(|| item.file.as_ref().and_then(|file| file.file_name.clone()))
            })
            .unwrap_or_default()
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
        if !open {
            // What is typed is saved, a popover open with them closes, and the focus goes
            // to the media.
            self.pane.close_popover();
            self.save_typed();
            if self.focus_in_details() {
                self.stack.grab_focus();
            }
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
                *self.played.borrow_mut() = None;
                if let Some(state) = self.state.borrow().clone() {
                    self.fetch_if_needed(&state);
                    self.play_if_needed(&state);
                    self.draw();
                }
            }
            Action::OpenWith => self.item_action(crate::item_actions::Verb::OpenWith),
            Action::Go(position) => self.viewer.go(position),
            Action::Restore => self.change_state(Change::Restore),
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
        self.controls.set_fullscreen(on);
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
        self.fullscreen_section.remove(0);
        self.fullscreen_section.insert_item(0, &fullscreen_item(on));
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
            // What was typed goes to the item it was typed on, before the next shows.
            self.pane.leave_item(&self.item_name());
            self.new_item(&state);
        }
        if let Some(edits) = &self.edits {
            edits.shows(id);
        }
        if !matches!(state.status, ViewerStatus::Gone | ViewerStatus::Trashed)
            && state.count.is_some()
        {
            self.count_before.set(state.count);
        }
        // What played stops, and plays again from its start if the item comes back.
        if matches!(state.status, ViewerStatus::Gone | ViewerStatus::Trashed)
            && self.played.take().is_some()
        {
            self.stop_player();
            self.file.set(FileState::Idle);
        }
        if matches!(state.status, ViewerStatus::Gone | ViewerStatus::Trashed)
            && self.animation_under_way()
        {
            self.stop_loading();
            *self.fetched.borrow_mut() = None;
            self.file.set(FileState::Idle);
        }
        self.fetch_if_needed(&state);
        self.play_if_needed(&state);
        if let Some(item) = &state.item {
            self.acted.borrow_mut().read(&item.id, item.sensitive);
        }
        self.sensitive_mark.set_visible(
            state
                .item
                .as_ref()
                .is_some_and(|item| item.sensitive == Some(true)),
        );
        *self.state.borrow_mut() = Some(state);
        self.draw();
    }

    /// Another item: it starts fitted, with the grid's thumbnail.
    fn new_item(self: &Rc<Self>, state: &ViewerState) {
        // A part of a scroll counted before does not carry to this item.
        self.stepper.borrow_mut().end();
        // What played stops before anything else starts.
        self.stop_player();
        *self.played.borrow_mut() = None;
        *self.item.borrow_mut() = state.item.as_ref().map(|item| item.id.clone());
        self.acted.borrow_mut().clear();
        self.stop_loading();
        self.drop_cover();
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

    /// Drops what is being fetched and stops the animation's frames.
    fn stop_loading(&self) {
        self.loads.set(self.loads.get() + 1);
        if let Some(loading) = self.loading.borrow_mut().take() {
            loading.abort();
        }
        self.animation.take();
    }

    /// Fetches the cover of a sound's page once, to be shown in the square's place. A
    /// failure leaves the square.
    fn fetch_cover(self: &Rc<Self>, cover: &ViewerAttachment) {
        if self.cover.borrow().is_some() {
            return;
        }
        let fetched = self.thumbnails.fetch(cover.request.clone());
        let weak = Rc::downgrade(self);
        let handle = glib::spawn_future_local(async move {
            let answer = file::load(fetched, async |_| None).await;
            let Some(page) = weak.upgrade() else { return };
            match answer {
                Answer::Decoded(texture) => page.show_cover(&texture),
                Answer::CouldNotFetch(failure) => {
                    eprintln!("hoard-gnome: could not fetch a cover: {failure:?}");
                }
                // Logged where it was decoded.
                Answer::CouldNotDecode | Answer::Animated { .. } => {}
            }
        });
        *self.cover.borrow_mut() = Some(handle);
    }

    fn show_cover(&self, texture: &gdk::Texture) {
        let (width, height) = shown::cover_size(texture.width(), texture.height());
        self.cover_clamp.set_maximum_size(width);
        self.cover_clamp.set_tightening_threshold(width);
        let (width, height) = (width as f32, height as f32);
        // A paintable of the size shown, which a picture takes as its natural size.
        let snapshot = gtk::Snapshot::new();
        snapshot.append_scaled_texture(
            texture,
            gtk::gsk::ScalingFilter::Trilinear,
            &gtk::graphene::Rect::new(0.0, 0.0, width, height),
        );
        let size = gtk::graphene::Size::new(width, height);
        self.sound_cover
            .set_paintable(snapshot.to_paintable(Some(&size)).as_ref());
        self.cover_clamp.set_visible(true);
        self.sound_art.set_visible(false);
    }

    /// Drops the cover of the item left, and its fetch.
    fn drop_cover(&self) {
        if let Some(fetch) = self.cover.borrow_mut().take() {
            fetch.abort();
        }
        self.sound_cover.set_paintable(None::<&gdk::Paintable>);
        self.cover_clamp.set_visible(false);
        self.sound_art.set_visible(true);
    }

    /// Fetches the picture's file when the item is ready and it has not been asked for;
    /// an animation's only while the window is shown.
    fn fetch_if_needed(self: &Rc<Self>, state: &ViewerState) {
        let Some((item, file)) = shown::file_to_fetch(state) else {
            return;
        };
        let animated = item.kind == ItemKind::Animation;
        if self.fetched.borrow().as_deref() == Some(file.request.url.as_str())
            || (animated && self.window().is_none_or(|window| !window.is_visible()))
        {
            return;
        }
        *self.fetched.borrow_mut() = Some(file.request.url.clone());
        self.file.set(FileState::Fetching);
        self.stop_loading();
        let load = self.loads.get();
        // Dropping the fetch, with the task that waits for it, cancels the request.
        let fetched = self.thumbnails.fetch(file.request.clone());
        let weak = Rc::downgrade(self);
        let handle = glib::spawn_future_local(async move {
            let answer = file::load(fetched, async |bytes| {
                if animated {
                    Glycin::open(bytes).await
                } else {
                    None
                }
            })
            .await;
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
            Answer::Animated {
                first: Frame { picture, shown_for },
                frames,
            } => {
                self.file.set(FileState::Decoded);
                self.picture.set_picture(picture);
                let weak = Rc::downgrade(self);
                let playing = Playing::start(
                    MainLoop::default(),
                    frames,
                    shown_for,
                    reduced_motion(),
                    move |texture| {
                        if let Some(page) = weak.upgrade() {
                            page.picture.set_frame(texture);
                        }
                    },
                );
                *self.animation.borrow_mut() = Some(playing);
            }
            Answer::CouldNotDecode => self.file.set(FileState::CouldNotDecode),
            Answer::CouldNotFetch(failure) => self.file.set(FileState::CouldNotFetch(failure)),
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

        self.update_item_actions();
        self.update_state_actions();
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
        self.show_play_glyph();
        // A video or a sound has its own fullscreen button, in its control bar.
        self.zoom_box.set_visible(page == Page::Picture);
        self.zoom_group.set_visible(shown::zoom_buttons(page));
        self.zoom_changed();
        self.controls
            .set_visible(page == Page::Playback && self.player.borrow().is_some());
        // A video file with no video stream is shown as a sound.
        let shown_kind = item.map(|item| self.shown_kind(item.kind));
        self.hides
            .set(shown::hides_chrome(page, shown_kind, self.playing()));
        self.refresh_chrome();

        let kind = item.map(|item| item.kind);
        match page {
            Page::Picture => self.stack.set_visible_child_name(PICTURE),
            Page::Playback if shown_kind == Some(ItemKind::Audio) => {
                self.sound_title.set_label(&name);
                let description = state
                    .details
                    .as_ref()
                    .and_then(|details| details.description.clone())
                    .unwrap_or_default();
                self.sound_description.set_visible(!description.is_empty());
                self.sound_description.set_label(&description);
                if state.status == ViewerStatus::Ready
                    && let Some(cover) = item.and_then(|item| item.cover.as_ref())
                {
                    self.fetch_cover(cover);
                }
                self.stack.set_visible_child_name(SOUND);
            }
            Page::Playback if self.first_frame.get() => self.stack.set_visible_child_name(VIDEO),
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
            Page::CantPlay => {
                let missing = self.missing.borrow().clone();
                let media = self.media.borrow();
                let stream_codec = if kind == Some(ItemKind::Audio) {
                    media.audio_codec.as_ref()
                } else {
                    media.video_codec.as_ref()
                };
                let body = match playback::missing_codec(missing.as_ref(), stream_codec) {
                    Some(codec) => strings::viewer_cant_play_codec(codec),
                    None => strings::viewer_cant_play_body().to_owned(),
                };
                let (icon, title) = if kind == Some(ItemKind::Audio) {
                    (
                        "audio-x-generic-symbolic",
                        strings::viewer_cant_play_sound(),
                    )
                } else {
                    (
                        "video-x-generic-symbolic",
                        strings::viewer_cant_play_video(),
                    )
                };
                self.show_status(icon, title, Some(body), self.open_with_button());
            }
            Page::CantShowImage => {
                self.show_status(
                    "image-x-generic-symbolic",
                    strings::viewer_cant_show_image(),
                    Some(strings::viewer_cant_show_image_body().to_owned()),
                    self.open_with_button(),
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
            Page::Trashed => self.show_status(
                "user-trash-symbolic",
                strings::viewer_in_trash(),
                Some(strings::viewer_in_trash_body().to_owned()),
                self.abilities
                    .get()
                    .triage
                    .then_some((strings::restore(), Action::Restore)),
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

    /// A press on the media: on a video, play or pause; the second press of a
    /// double-click, on whatever is shown, also fullscreen.
    fn media_pressed(self: &Rc<Self>, presses: i32) {
        if self.video_shown() {
            self.toggle_play();
        }
        if presses == 2 {
            self.toggle_fullscreen();
        }
    }

    /// The release of a press on the media: on an animation, pause or resume, unless
    /// the press became a drag or a pinch.
    fn media_released(&self, presses: i32) {
        if animation::click_pauses(
            self.pressed_on_animation.take(),
            self.animating(),
            presses,
            self.picture.dragged(),
            self.picture.pinched(),
        ) {
            self.toggle_animation();
        }
    }

    /// Whether an animation is what is shown, playing or paused.
    fn animating(&self) -> bool {
        self.shown.get() == Some(Page::Picture) && self.animation.borrow().is_some()
    }

    fn toggle_animation(&self) {
        if let Some(animation) = &*self.animation.borrow() {
            animation.toggle_pause();
        }
        self.show_play_glyph();
    }

    /// Shows or hides the play glyph, by the page shown and the animation's pause.
    fn show_play_glyph(&self) {
        let paused = self.animation.borrow().as_ref().map(Playing::paused);
        self.play_glyph.set_visible(
            self.shown
                .get()
                .is_some_and(|page| shown::play_glyph(page, paused)),
        );
    }

    /// Whether a video is what is shown, with its player.
    fn video_shown(&self) -> bool {
        self.controls_shown()
            && self
                .state
                .borrow()
                .as_ref()
                .and_then(|state| state.item.as_ref())
                .is_some_and(|item| self.shown_kind(item.kind) == ItemKind::Video)
    }

    /// The kind an item of `kind` is shown as: a video whose file has no video stream
    /// is shown as a sound.
    fn shown_kind(&self, kind: ItemKind) -> ItemKind {
        if playback::plays_as_sound(kind, self.media.borrow().video_streams) {
            ItemKind::Audio
        } else {
            kind
        }
    }

    /// Whether a video's or a sound's controls are shown, which its keys are for.
    fn controls_shown(&self) -> bool {
        self.shown.get() == Some(Page::Playback) && self.player.borrow().is_some()
    }

    /// Whether the video or sound plays, or is to play once its stream flows.
    fn playing(&self) -> bool {
        self.player.borrow().is_some() && self.transport.get().plays()
    }

    /// Starts the player of a ready video or sound that has not been started.
    fn play_if_needed(self: &Rc<Self>, state: &ViewerState) {
        let Some((item, file)) = shown::media_to_play(state) else {
            return;
        };
        // Before the return below: a later read of the item may measure what plays.
        self.controls
            .set_library_length(file.duration_ms.map(Duration::from_millis));
        if self.played.borrow().as_deref() == Some(file.request.url.as_str())
            || self.window().is_none_or(|window| !window.is_visible())
        {
            return;
        }
        self.stop_player();
        *self.played.borrow_mut() = Some(file.request.url.clone());
        let play = self.plays.get() + 1;
        self.plays.set(play);
        self.file.set(FileState::Fetching);
        self.transport.set(Transport::started());
        self.seeking.set(false);
        self.buffering.set(false);
        self.first_frame.set(false);
        self.length.set(None);
        self.position.set(Duration::ZERO);
        *self.media.borrow_mut() = Media::default();
        *self.missing.borrow_mut() = None;
        self.controls.reset(self.repeat.get());
        let kind = item.kind;
        let weak = Rc::downgrade(self);
        let source = self.thumbnails.source(file.request.clone(), file.size);
        let player = Player::new(source, move |event| {
            if let Some(page) = weak.upgrade()
                && page.plays.get() == play
            {
                page.player_event(kind, event);
            }
        });
        let player = match player {
            Ok(player) => player,
            Err(error) => {
                eprintln!("hoard-gnome: no player: {error}");
                self.file.set(FileState::CouldNotPlay);
                return;
            }
        };
        let (volume, muted) = VOLUME.get();
        player.set_volume(volume);
        player.set_muted(muted);
        self.controls.set_volume(volume, muted);
        if kind == ItemKind::Video {
            self.video.set_paintable(Some(player.paintable()));
            let weak = Rc::downgrade(self);
            player.paintable().connect_invalidate_contents(move |_| {
                if let Some(page) = weak.upgrade()
                    && page.plays.get() == play
                    && !page.first_frame.replace(true)
                {
                    page.draw();
                }
            });
        }
        *self.player.borrow_mut() = Some(player);
    }

    /// Stops and drops the player, if there is one.
    fn stop_player(&self) {
        self.plays.set(self.plays.get() + 1);
        self.video.set_paintable(None::<&gdk::Paintable>);
        // Dropped outside the borrow: dropping it sets its pipeline to Null.
        let player = self.player.borrow_mut().take();
        drop(player);
    }

    /// The window closed: what plays stops, and starts again if the window is shown.
    pub fn stop_playback(self: &Rc<Self>) {
        let playing = self.player.borrow().is_some();
        // An animation still on its way would start in the hidden window.
        let animating = self.animation_under_way();
        if !playing && !animating {
            return;
        }
        if playing {
            self.stop_player();
            *self.played.borrow_mut() = None;
        }
        if animating {
            self.stop_loading();
            *self.fetched.borrow_mut() = None;
        }
        self.file.set(FileState::Idle);
        self.draw();
    }

    /// Whether the item's animation is playing or being fetched.
    fn animation_under_way(&self) -> bool {
        let kind = self
            .state
            .borrow()
            .as_ref()
            .and_then(|state| state.item.as_ref())
            .map(|item| item.kind);
        shown::animation_under_way(self.animation.borrow().is_some(), self.file.get(), kind)
    }

    /// Plays or pauses; after the end, plays from the start.
    fn toggle_play(self: &Rc<Self>) {
        let (transport, toggle) = self.transport.get().toggled();
        {
            let player = self.player.borrow();
            let Some(player) = player.as_ref() else {
                return;
            };
            match toggle {
                Toggle::Pause => player.pause(),
                Toggle::Play => player.play(),
                Toggle::PlayFromStart => {
                    player.seek(Duration::ZERO);
                    player.play();
                }
            }
        }
        self.transport.set(transport);
        self.controls.set_playing(transport.plays());
        self.draw();
    }

    fn seek(&self, position: Duration) {
        if let Some(player) = self.player.borrow().as_ref() {
            let (transport, seek) = self.transport.get().seeked();
            self.transport.set(transport);
            self.seeking.set(true);
            self.position.set(position);
            self.controls.set_position(position);
            if seek == Seek::PausedFirst {
                player.pause();
            }
            player.seek(position);
        }
    }

    fn set_volume(&self, volume: f64, muted: bool) {
        VOLUME.set((volume, muted));
        self.controls.set_volume(volume, muted);
        if let Some(player) = self.player.borrow().as_ref() {
            player.set_volume(volume);
            player.set_muted(muted);
        }
    }

    fn play_key(self: &Rc<Self>, key: PlayKey) {
        let (volume, muted) = VOLUME.get();
        match key {
            PlayKey::PlayPause => self.toggle_play(),
            PlayKey::Seek { forward } => self.seek(playback::seek_target(
                self.position.get(),
                self.length.get(),
                forward,
            )),
            PlayKey::Volume { up } => self.set_volume(playback::volume_step(volume, up), false),
            PlayKey::Mute => self.set_volume(volume, !muted),
            PlayKey::Fullscreen => self.toggle_fullscreen(),
        }
    }

    /// A control of the bar or its menus was used.
    fn control(self: &Rc<Self>, control: Control) {
        self.activity();
        let (volume, muted) = VOLUME.get();
        match control {
            Control::PlayPause => self.toggle_play(),
            Control::Seek(position) => self.seek(position),
            Control::Volume(volume) => self.set_volume(volume, muted && volume > 0.0),
            Control::Muted(muted) => self.set_volume(volume, muted),
            Control::Fullscreen => self.toggle_fullscreen(),
            Control::Repeat(on) => {
                self.repeat.set(on);
                (self.repeat_changed)(on);
            }
            Control::Speed(speed) => {
                if let Some(player) = self.player.borrow().as_ref() {
                    player.set_speed(speed);
                }
            }
            Control::AudioTrack(position) => {
                let track = self
                    .media
                    .borrow()
                    .audio
                    .get(position)
                    .map(|t| t.id.clone());
                if let (Some(player), Some(id)) = (self.player.borrow().as_ref(), track) {
                    player.set_audio_track(&id);
                }
            }
            Control::Subtitles(position) => {
                let track = position
                    .and_then(|p| self.media.borrow().subtitles.get(p).map(|t| t.id.clone()));
                if let Some(player) = self.player.borrow().as_ref() {
                    player.set_subtitles(track.as_deref());
                }
            }
        }
    }

    /// What the player of an item of `kind` reported.
    fn player_event(self: &Rc<Self>, kind: ItemKind, event: Event) {
        use gstreamer_play::PlayState;
        match event {
            Event::State(state) => {
                self.buffering.set(state == PlayState::Buffering);
                if matches!(state, PlayState::Playing | PlayState::Paused) && !self.seeking.get() {
                    self.file.set(FileState::Decoded);
                } else if state == PlayState::Buffering {
                    self.file.set(FileState::Fetching);
                }
            }
            Event::Position(position) => {
                // Paused at the end, GstPlay may report the start: the bar keeps the end.
                if !self.seeking.get() && !self.transport.get().ended() {
                    self.position.set(position);
                    self.controls.set_position(position);
                }
                return;
            }
            Event::Length(length) => {
                self.length.set(Some(length));
                self.controls.set_length(Some(length));
                return;
            }
            Event::SeekDone => {
                self.seeking.set(false);
                if !self.buffering.get() {
                    self.file.set(FileState::Decoded);
                }
            }
            Event::EndOfStream => {
                let (transport, at_end) = self.transport.get().at_end(self.repeat.get());
                self.transport.set(transport);
                match at_end {
                    AtEnd::Again => {
                        if let Some(player) = self.player.borrow().as_ref() {
                            player.seek(Duration::ZERO);
                            player.play();
                        }
                    }
                    AtEnd::Stop => {
                        self.controls.set_playing(false);
                        if let Some(length) = self.length.get() {
                            self.position.set(length);
                            self.controls.set_position(length);
                        }
                    }
                }
            }
            Event::Media(media) => {
                let languages =
                    |tracks: &[player::Track]| tracks.iter().map(|t| t.language.clone()).collect();
                self.controls
                    .set_tracks(languages(&media.audio), languages(&media.subtitles));
                let streams_known = media.video_streams != self.media.borrow().video_streams;
                *self.media.borrow_mut() = media;
                // A video file with no video stream shows the sound's page.
                if !streams_known {
                    return;
                }
            }
            Event::MissingDecoder {
                kind: missing,
                codec,
                description,
            } => {
                let ours = match kind {
                    ItemKind::Audio => "audio",
                    _ => "video",
                };
                if missing != ours {
                    return;
                }
                eprintln!(
                    "hoard-gnome: no {missing} decoder: {}",
                    description.as_deref().unwrap_or("unnamed")
                );
                *self.missing.borrow_mut() = codec;
                self.file.set(FileState::CouldNotDecode);
                self.stop_player();
            }
            Event::Error { error, read_failed } => {
                eprintln!("hoard-gnome: playback failed: {error}");
                // GstPlay gives every error its own domain; a missing decoder came
                // before it as `MissingDecoder`.
                self.file.set(match read_failed {
                    Some(failure) => FileState::CouldNotFetch(failure),
                    None => FileState::CouldNotPlay,
                });
                self.stop_player();
            }
            Event::Warning(error) => {
                eprintln!("hoard-gnome: playback: {error}");
                return;
            }
        }
        self.draw();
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

    /// A spinner over the media once it has been waited for for more than a second. A
    /// page that is not on screen, as in a hidden window, waits for none.
    fn wait_for(self: &Rc<Self>, waiting: bool) {
        if !waiting || !self.page.is_mapped() {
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
        self.stop_player();
        // What was typed goes to its item, and an edit that fails now names it and has
        // no Try Again.
        self.pane.leave_item(&self.item_name());
        if let Some(edits) = &self.edits {
            edits.shows(None);
        }
        self.viewer.unwatch(self.watch);
        for timer in [self.hide.take(), self.wait.take()].into_iter().flatten() {
            timer.remove();
        }
        self.stop_loading();
        self.drop_cover();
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

/// What the tag entry of the details asks of the page: the commands that edit the item
/// shown, and a chip's place.
fn tag_events(
    edits: Option<Rc<Edits>>,
    slot: Rc<RefCell<std::rc::Weak<ViewerPage>>>,
    go_to: Rc<dyn Fn(Place, String, Vec<PathStep>)>,
) -> DetailsEvents {
    let name_of = {
        let slot = slot.clone();
        move || {
            let page = slot.borrow().upgrade();
            page.map(|page| page.item_name()).unwrap_or_default()
        }
    };
    DetailsEvents {
        add: Box::new({
            let (edits, name_of) = (edits.clone(), name_of.clone());
            move |item, tag, name, suggested| {
                if let Some(edits) = &edits {
                    edits.add(item, name_of(), tag, name, suggested);
                }
            }
        }),
        remove: Box::new(move |item, tag, name| {
            if let Some(edits) = &edits {
                edits.remove(item, name_of(), tag, name);
            }
        }),
        go_to: Box::new(move |place, name, path| go_to(place, name, path)),
    }
}

/// The item actions by name, and whether each is on for `item`: the one shown, once it
/// has its file to hand over.
fn item_actions_on(item: Option<&ViewerItem>) -> [(&'static str, bool); 3] {
    let ready = item.is_some();
    let original = item.is_some_and(|item| item.original.is_some());
    [
        ("copy", ready),
        ("open-with", ready),
        ("open-original", original),
    ]
}

/// The item menu: Copy and Open in Another App, with Open Original in Another App for an
/// item with one, then Fullscreen. The section of
/// Fullscreen is given back, to change it while the window is fullscreen.
fn item_menu(fullscreen: bool) -> (gio::Menu, gio::Menu) {
    let menu = gio::Menu::new();
    let acting = gio::Menu::new();
    acting.append_item(&menu_item(
        strings::copy(),
        "viewer.copy",
        Some("<Control>c"),
    ));
    acting.append_item(&menu_item(
        strings::open_in_another_app(),
        "viewer.open-with",
        None,
    ));
    let original = menu_item(
        strings::open_original_in_another_app(),
        "viewer.open-original",
        None,
    );
    original.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    acting.append_item(&original);
    menu.append_section(None, &acting);
    let section = gio::Menu::new();
    section.append_item(&fullscreen_item(fullscreen));
    menu.append_section(None, &section);
    menu.append_section(None, &state_section("viewer", None));
    (menu, section)
}

/// Fullscreen's item, which reads Leave Fullscreen while the window is fullscreen.
fn fullscreen_item(fullscreen: bool) -> gio::MenuItem {
    menu_item(
        if fullscreen {
            strings::viewer_leave_fullscreen()
        } else {
            strings::viewer_fullscreen()
        },
        "viewer.fullscreen",
        Some("F11"),
    )
}

/// What the key being pressed, of `keycode`, gives with Shift in the layout in use.
fn same_key(keys: &gtk::EventControllerKey, keycode: u32) -> Vec<gdk::Key> {
    let current = keys.current_event();
    let Some(event) = current.and_then(|event| event.downcast::<gdk::KeyEvent>().ok()) else {
        return Vec::new();
    };
    let layout = event.layout();
    let keys = event
        .display()
        .and_then(|display| display.map_keycode(keycode))
        .into_iter()
        .flatten()
        .map(|(at, key)| (at.group(), at.level(), key));
    zoom::with_shift(keys, layout)
}

/// Whether the desktop's Reduced Motion is on.
fn reduced_motion() -> bool {
    gtk::Settings::default().is_some_and(|settings| {
        settings.gtk_interface_reduced_motion() == gtk::ReducedMotion::Reduce
    })
}

/// The desktop's double-click time.
fn double_click_time() -> Duration {
    let millis = gtk::Settings::default().map_or(400, |settings| settings.gtk_double_click_time());
    Duration::from_millis(u64::try_from(millis).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_actions_are_on_for_the_files_the_item_has() {
        let on = |item: Option<&ViewerItem>| item_actions_on(item).map(|(_, on)| on);
        let mut item = ViewerItem {
            id: "1".to_owned(),
            kind: ItemKind::Image,
            title: None,
            thumbnail: None,
            file: None,
            subtitles: Vec::new(),
            cover: None,
            original: None,
            in_inbox: None,
            trashed: None,
            sensitive: None,
        };
        assert_eq!(on(None), [false, false, false]);
        assert_eq!(on(Some(&item)), [true, true, false]);
        item.original = Some(hoard_core::viewer::ViewerOriginal {
            request: hoard_core::http::HttpRequest::new(
                hoard_core::http::HttpMethod::Get,
                "http://x/original".to_owned(),
            ),
            file_name: None,
            media_type: None,
            type_name: None,
            size: 1,
        });
        assert_eq!(on(Some(&item)), [true, true, true]);
        assert_eq!(item_actions_on(None)[2].0, "open-original");
    }

    #[test]
    fn open_original_follows_open_with_and_is_hidden_while_off() {
        let (menu, _) = item_menu(false);
        let acting = menu.item_link(0, "section").expect("a section");
        let attribute = |at, name| {
            acting
                .item_attribute_value(at, name, None)
                .and_then(|value| value.get::<String>())
        };
        assert_eq!(attribute(1, "action").as_deref(), Some("viewer.open-with"));
        assert_eq!(
            attribute(2, "action").as_deref(),
            Some("viewer.open-original")
        );
        assert_eq!(
            attribute(2, "hidden-when").as_deref(),
            Some("action-disabled")
        );
    }

    #[test]
    fn the_item_menu_ends_with_restore_then_delete_permanently() {
        let (menu, _) = item_menu(false);
        let last = menu
            .item_link(menu.n_items() - 1, "section")
            .expect("a section");
        let action = |from_end| {
            last.item_attribute_value(last.n_items() - from_end, "action", None)
                .and_then(|action| action.get::<String>())
        };
        assert_eq!(action(2).as_deref(), Some("viewer.restore"));
        assert_eq!(action(1).as_deref(), Some("viewer.delete"));
    }
}
