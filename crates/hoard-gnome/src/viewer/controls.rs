//! The control bar of a video or a sound and its menus (docs/design/gnome-screens.md,
//! Controls over the media, The two menus, The viewer in a narrow window).
//!
//! The widgets only: what they do is the page's, told through [`Control`]. The menus'
//! items are actions of the group `player`, inserted on the bar.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use super::playback::{self, SPEEDS};
use crate::strings;

/// What a control asks of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    PlayPause,
    Seek(Duration),
    Volume(f64),
    Muted(bool),
    /// The subtitle track to show, or none.
    Subtitles(Option<usize>),
    AudioTrack(usize),
    Speed(f64),
    Repeat(bool),
    Fullscreen,
}

/// The volume's mute toggle and level, in the bar's popover or the playback menu.
struct VolumeBox {
    widget: gtk::Box,
    mute: gtk::ToggleButton,
    scale: gtk::Scale,
}

impl VolumeBox {
    fn new(on: &Rc<dyn Fn(Control)>, quiet: &Rc<Cell<bool>>) -> VolumeBox {
        let mute = gtk::ToggleButton::builder()
            .icon_name("audio-volume-muted-symbolic")
            .tooltip_text(strings::viewer_mute())
            .css_classes(["flat"])
            .build();
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.05);
        scale.set_draw_value(false);
        scale.set_hexpand(true);
        scale.set_width_request(150);
        scale.update_property(&[gtk::accessible::Property::Label(strings::viewer_volume())]);
        let widget = gtk::Box::builder()
            .spacing(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        widget.append(&mute);
        widget.append(&scale);
        mute.connect_toggled({
            let (on, quiet) = (on.clone(), quiet.clone());
            move |mute| {
                if !quiet.get() {
                    on(Control::Muted(mute.is_active()));
                }
            }
        });
        scale.connect_value_changed({
            let (on, quiet) = (on.clone(), quiet.clone());
            move |scale| {
                if !quiet.get() {
                    on(Control::Volume(scale.value()));
                }
            }
        });
        VolumeBox {
            widget,
            mute,
            scale,
        }
    }
}

/// The control bar.
pub struct Controls {
    /// What the overlay holds: the bar, at most 680 sp wide.
    clamp: adw::Clamp,
    bar: gtk::Box,
    play: gtk::Button,
    position: gtk::Label,
    seek: gtk::Scale,
    length: gtk::Label,
    /// Where the player is, and the length it has found, which the seek bar runs to.
    played: Cell<Duration>,
    player_length: Cell<Option<Duration>>,
    /// The length the library measured, which the total reads.
    library_length: Cell<Option<Duration>>,
    volume: gtk::MenuButton,
    volume_box: VolumeBox,
    menu_volume_box: VolumeBox,
    subtitles: gtk::MenuButton,
    options: gtk::MenuButton,
    options_menu: gtk::PopoverMenu,
    fullscreen: gtk::Button,
    actions: gio::SimpleActionGroup,
    /// Set while the controls are set from the player, so that they do not ask back.
    quiet: Rc<Cell<bool>>,
    narrow: Cell<bool>,
    subtitle_tracks: RefCell<Vec<Option<String>>>,
    audio_tracks: RefCell<Vec<Option<String>>>,
}

impl Controls {
    pub fn new(on: impl Fn(Control) + 'static) -> Rc<Controls> {
        let on: Rc<dyn Fn(Control)> = Rc::new(on);
        let quiet = Rc::new(Cell::new(false));
        let flat = |icon: &str, tooltip: &str| {
            gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .css_classes(["flat"])
                .focus_on_click(false)
                .valign(gtk::Align::Center)
                .build()
        };
        let menu_button = |icon: &str, tooltip: &str| {
            gtk::MenuButton::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .focus_on_click(false)
                .valign(gtk::Align::Center)
                // The bar is at the bottom: its menus open above it.
                .direction(gtk::ArrowType::Up)
                .build()
        };
        let time = || {
            gtk::Label::builder()
                .label(playback::time_text(Duration::ZERO))
                .css_classes(["numeric", "hoard-viewer-time"])
                .build()
        };
        let play = flat("media-playback-start-symbolic", strings::viewer_play());
        let position = time();
        let seek = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        seek.set_draw_value(false);
        seek.set_hexpand(true);
        seek.set_focus_on_click(false);
        let length = time();
        let volume_box = VolumeBox::new(&on, &quiet);
        let menu_volume_box = VolumeBox::new(&on, &quiet);
        let volume = menu_button("audio-volume-high-symbolic", strings::viewer_volume());
        volume.set_popover(Some(
            &gtk::Popover::builder().child(&volume_box.widget).build(),
        ));
        let subtitles = menu_button("media-view-subtitles-symbolic", strings::viewer_subtitles());
        let options = menu_button("emblem-system-symbolic", strings::viewer_playback_options());
        let options_menu = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        options.set_popover(Some(&options_menu));
        let fullscreen = flat("view-fullscreen-symbolic", strings::viewer_fullscreen());

        let bar = gtk::Box::builder()
            .spacing(6)
            .css_classes(["osd", "toolbar", "hoard-viewer-bar", "hoard-viewer-control"])
            .build();
        bar.append(&play);
        bar.append(&position);
        bar.append(&seek);
        bar.append(&length);
        bar.append(&volume);
        bar.append(&subtitles);
        bar.append(&options);
        bar.append(&fullscreen);
        let clamp = adw::Clamp::builder()
            .maximum_size(680)
            .tightening_threshold(680)
            .unit(adw::LengthUnit::Sp)
            .child(&bar)
            .valign(gtk::Align::End)
            .margin_start(12)
            .margin_end(12)
            .margin_bottom(12)
            .visible(false)
            .build();

        let actions = gio::SimpleActionGroup::new();
        let speed = gio::SimpleAction::new_stateful(
            "speed",
            Some(glib::VariantTy::INT32),
            &speed_index(1.0).to_variant(),
        );
        speed.connect_activate({
            let on = on.clone();
            move |action, target| {
                if let Some(index) = target.and_then(|t| t.get::<i32>()) {
                    action.set_state(&index.to_variant());
                    on(Control::Speed(SPEEDS[index as usize]));
                }
            }
        });
        let audio_track = gio::SimpleAction::new_stateful(
            "audio-track",
            Some(glib::VariantTy::INT32),
            &0.to_variant(),
        );
        audio_track.connect_activate({
            let on = on.clone();
            move |action, target| {
                if let Some(index) = target.and_then(|t| t.get::<i32>()) {
                    action.set_state(&index.to_variant());
                    on(Control::AudioTrack(index as usize));
                }
            }
        });
        let subtitle_track = gio::SimpleAction::new_stateful(
            "subtitles",
            Some(glib::VariantTy::INT32),
            &(-1).to_variant(),
        );
        subtitle_track.connect_activate({
            let on = on.clone();
            move |action, target| {
                if let Some(index) = target.and_then(|t| t.get::<i32>()) {
                    action.set_state(&index.to_variant());
                    on(Control::Subtitles(usize::try_from(index).ok()));
                }
            }
        });
        let repeat = gio::SimpleAction::new_stateful("repeat", None, &false.to_variant());
        repeat.connect_activate({
            let on = on.clone();
            move |action, _| {
                let on_now = !action
                    .state()
                    .and_then(|s| s.get::<bool>())
                    .unwrap_or(false);
                action.set_state(&on_now.to_variant());
                on(Control::Repeat(on_now));
            }
        });
        actions.add_action(&speed);
        actions.add_action(&audio_track);
        actions.add_action(&subtitle_track);
        actions.add_action(&repeat);
        bar.insert_action_group("player", Some(&actions));

        let controls = Rc::new(Controls {
            clamp,
            bar,
            play,
            position,
            seek,
            length,
            played: Cell::new(Duration::ZERO),
            player_length: Cell::new(None),
            library_length: Cell::new(None),
            volume,
            volume_box,
            menu_volume_box,
            subtitles,
            options,
            options_menu,
            fullscreen,
            actions,
            quiet,
            narrow: Cell::new(false),
            subtitle_tracks: RefCell::new(Vec::new()),
            audio_tracks: RefCell::new(Vec::new()),
        });
        controls.play.connect_clicked({
            let on = on.clone();
            move |_| on(Control::PlayPause)
        });
        controls.fullscreen.connect_clicked({
            let on = on.clone();
            move |_| on(Control::Fullscreen)
        });
        controls.seek.connect_change_value({
            let on = on.clone();
            move |scale, _, value| {
                let adjustment = scale.adjustment();
                let value = value.clamp(adjustment.lower(), adjustment.upper());
                on(Control::Seek(Duration::from_secs_f64(value.max(0.0))));
                glib::Propagation::Proceed
            }
        });
        controls.rebuild_menus();
        controls
    }

    /// What goes into the overlay over the media.
    pub fn widget(&self) -> &adw::Clamp {
        &self.clamp
    }

    /// The bar, which fades with the header.
    pub fn bar(&self) -> &gtk::Box {
        &self.bar
    }

    /// Whether one of the bar's menus or popovers is open.
    pub fn menu_open(&self) -> bool {
        [&self.volume, &self.subtitles, &self.options]
            .iter()
            .any(|button| button.is_active())
    }

    /// Closes whichever of the bar's menus or popovers is open.
    pub fn close_menus(&self) {
        for button in [&self.volume, &self.subtitles, &self.options] {
            button.popdown();
        }
    }

    /// Calls `f` when a menu or popover opens or closes.
    pub fn connect_menu_toggled(&self, f: impl Fn() + Clone + 'static) {
        for button in [&self.volume, &self.subtitles, &self.options] {
            let f = f.clone();
            button.connect_active_notify(move |_| f());
        }
    }

    /// Sets the controls without their asking anything of the page.
    fn quietly(&self, f: impl FnOnce()) {
        let was = self.quiet.replace(true);
        f();
        self.quiet.set(was);
    }

    /// A fresh item: playing from the start at normal speed, with no tracks known yet.
    pub fn reset(&self, repeat: bool) {
        self.set_playing(true);
        self.set_length(None);
        self.set_position(Duration::ZERO);
        self.set_action_state("speed", speed_index(1.0).to_variant());
        self.set_action_state("audio-track", 0.to_variant());
        self.set_action_state("subtitles", (-1).to_variant());
        self.set_action_state("repeat", repeat.to_variant());
        self.set_tracks(Vec::new(), Vec::new());
    }

    fn set_action_state(&self, name: &str, state: glib::Variant) {
        if let Some(action) = self
            .actions
            .lookup_action(name)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_state(&state);
        }
    }

    pub fn set_visible(&self, visible: bool) {
        self.clamp.set_visible(visible);
    }

    pub fn set_playing(&self, playing: bool) {
        let (icon, tooltip) = if playing {
            ("media-playback-pause-symbolic", strings::viewer_pause())
        } else {
            ("media-playback-start-symbolic", strings::viewer_play())
        };
        self.play.set_icon_name(icon);
        self.play.set_tooltip_text(Some(tooltip));
    }

    pub fn set_position(&self, position: Duration) {
        self.played.set(position);
        self.show_times();
        self.quietly(|| self.seek.set_value(position.as_secs_f64()));
    }

    /// The length the player has found: how far the seek bar runs.
    pub fn set_length(&self, length: Option<Duration>) {
        self.player_length.set(length);
        self.show_times();
        let seconds = length.map_or(0.0, |length| length.as_secs_f64());
        self.quietly(|| self.seek.set_range(0.0, seconds.max(0.001)));
        self.seek.set_sensitive(length.is_some());
    }

    /// The length the library measured of the item's file.
    pub fn set_library_length(&self, length: Option<Duration>) {
        self.library_length.set(length);
        self.show_times();
    }

    fn show_times(&self) {
        let (played, total) = playback::shown_times(
            self.played.get(),
            self.library_length.get(),
            self.player_length.get(),
        );
        self.position.set_label(&playback::time_text(played));
        self.length.set_label(&playback::time_text(total));
    }

    pub fn set_volume(&self, volume: f64, muted: bool) {
        self.volume
            .set_icon_name(playback::volume_icon(volume, muted));
        self.quietly(|| {
            for volume_box in [&self.volume_box, &self.menu_volume_box] {
                volume_box.scale.set_value(volume);
                volume_box.mute.set_active(muted);
            }
        });
    }

    pub fn set_fullscreen(&self, on: bool) {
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
    }

    /// The file's audio and subtitle tracks, each by its language.
    pub fn set_tracks(&self, audio: Vec<Option<String>>, subtitles: Vec<Option<String>>) {
        if *self.audio_tracks.borrow() == audio && *self.subtitle_tracks.borrow() == subtitles {
            return;
        }
        *self.audio_tracks.borrow_mut() = audio;
        *self.subtitle_tracks.borrow_mut() = subtitles;
        self.rebuild_menus();
    }

    /// Under 500 sp the bar spans the window, and the volume and subtitles are sections of
    /// the playback menu.
    pub fn set_narrow(&self, narrow: bool) {
        if self.narrow.replace(narrow) != narrow {
            self.clamp.set_margin_start(if narrow { 6 } else { 12 });
            self.clamp.set_margin_end(if narrow { 6 } else { 12 });
            self.rebuild_menus();
        }
    }

    fn rebuild_menus(&self) {
        let subtitles = self.subtitle_tracks.borrow();
        let audio = self.audio_tracks.borrow();
        let placement = playback::placement(self.narrow.get(), !subtitles.is_empty());
        self.volume.set_visible(placement.volume_in_bar);
        self.subtitles.set_visible(placement.subtitles_in_bar);

        let subtitle_items = gio::Menu::new();
        subtitle_items.append_item(&radio(
            strings::viewer_subtitles_off(),
            "player.subtitles",
            -1,
        ));
        for (index, language) in subtitles.iter().enumerate() {
            subtitle_items.append_item(&radio(
                &playback::track_label(language.as_deref(), index),
                "player.subtitles",
                index as i32,
            ));
        }
        self.subtitles.set_menu_model(Some(&subtitle_items));

        let menu = gio::Menu::new();
        if !placement.volume_in_bar {
            let section = gio::Menu::new();
            let item = gio::MenuItem::new(None, None);
            item.set_attribute_value("custom", Some(&"volume".to_variant()));
            section.append_item(&item);
            menu.append_section(Some(strings::viewer_volume()), &section);
        }
        if placement.subtitles_in_menu {
            menu.append_section(Some(strings::viewer_subtitles()), &subtitle_items);
        }
        let speeds = gio::Menu::new();
        for (index, speed) in SPEEDS.iter().enumerate() {
            speeds.append_item(&radio(
                &playback::speed_label(*speed),
                "player.speed",
                index as i32,
            ));
        }
        menu.append_section(Some(strings::viewer_speed()), &speeds);
        if audio.len() > 1 {
            let tracks = gio::Menu::new();
            for (index, language) in audio.iter().enumerate() {
                tracks.append_item(&radio(
                    &playback::track_label(language.as_deref(), index),
                    "player.audio-track",
                    index as i32,
                ));
            }
            menu.append_section(Some(strings::viewer_audio_track()), &tracks);
        }
        let repeat = gio::Menu::new();
        repeat.append(Some(strings::viewer_repeat()), Some("player.repeat"));
        menu.append_section(None, &repeat);

        // The custom child is let go of when the model changes; it is added again.
        if let Some(parent) = self.menu_volume_box.widget.parent() {
            self.options_menu.remove_child(&self.menu_volume_box.widget);
            let _ = parent;
        }
        self.options_menu.set_menu_model(Some(&menu));
        if !placement.volume_in_bar {
            self.options_menu
                .add_child(&self.menu_volume_box.widget, "volume");
        }
    }
}

/// A radio item of `action` with the target `index`.
fn radio(label: &str, action: &str, index: i32) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(&index.to_variant()));
    item
}

/// The index of `speed` in [`SPEEDS`].
fn speed_index(speed: f64) -> i32 {
    SPEEDS
        .iter()
        .position(|candidate| *candidate == speed)
        .unwrap_or(2) as i32
}
