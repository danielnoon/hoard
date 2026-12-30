//! The rules of playing a video or a sound, with no widgets
//! (docs/design/gnome-screens.md, Controls over the media, The two menus, Pointer and
//! keys, The viewer in a narrow window).

use std::time::Duration;

use gtk::gdk;
use hoard_core::grid::ItemKind;

use crate::strings;

/// The speeds of the playback menu, slowest first; 1 is Normal.
pub const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// How far Left and Right seek.
pub const SEEK_STEP: Duration = Duration::from_secs(10);

/// How much Up and Down change the volume, which runs from 0 to 1.
pub const VOLUME_STEP: f64 = 0.1;

/// A length or a position as the control bar shows it: "0:07", "12:34", "1:02:03".
pub fn time_text(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The time played and the total the control bar shows. The total is the library's
/// measured length, so that a file has one length wherever it is shown, else the
/// player's; the time played is held to it. A library length of 0 counts as none. With
/// neither, the total is 0.
pub fn shown_times(
    position: Duration,
    library: Option<Duration>,
    player: Option<Duration>,
) -> (Duration, Duration) {
    match library.filter(|length| !length.is_zero()).or(player) {
        Some(total) => (position.min(total), total),
        None => (position, Duration::ZERO),
    }
}

/// The volume button's icon for a level from 0 to 1.
pub fn volume_icon(volume: f64, muted: bool) -> &'static str {
    if muted || volume <= 0.0 {
        "audio-volume-muted-symbolic"
    } else if volume < 1.0 / 3.0 {
        "audio-volume-low-symbolic"
    } else if volume < 2.0 / 3.0 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

/// The volume one step up or down from `volume`, within 0 to 1.
pub fn volume_step(volume: f64, up: bool) -> f64 {
    let step = if up { VOLUME_STEP } else { -VOLUME_STEP };
    // Rounded to the step, so that ten steps up from silence is exactly full.
    ((volume + step) * 10.0).round().clamp(0.0, 10.0) / 10.0
}

/// A speed's item in the playback menu: "Normal" for 1, else "1.5×".
pub fn speed_label(speed: f64) -> String {
    if speed == 1.0 {
        strings::viewer_speed_normal().to_owned()
    } else {
        strings::viewer_speed_value(&speed.to_string())
    }
}

/// What a track is called in the subtitles' and audio track's menus: its language or
/// name, else "Track 2", counted from 1.
pub fn track_label(language: Option<&str>, index: usize) -> String {
    match language
        .map(str::trim)
        .filter(|language| !language.is_empty())
    {
        Some(language) => language.to_owned(),
        None => strings::viewer_track(index as u64 + 1),
    }
}

/// What a key does to a video or a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayKey {
    PlayPause,
    /// Ten seconds forward, or back.
    Seek {
        forward: bool,
    },
    Volume {
        up: bool,
    },
    Mute,
    Fullscreen,
}

/// Whether `key` is left to an open menu of the control bar: every key but Escape, F9
/// and F11 is the menu's while one is open.
pub fn left_to_menu(menu_open: bool, key: gdk::Key) -> bool {
    menu_open && !matches!(key, gdk::Key::Escape | gdk::Key::F9 | gdk::Key::F11)
}

/// What `key` does while a video or a sound is shown with its controls; `plain` is
/// whether no modifier is held. Page Up, Page Down, Home and End still step through the
/// items, so they are not here. M and F come as capitals with Caps Lock on, with no
/// modifier held; Shift+M and Shift+F do nothing.
pub fn play_key(key: gdk::Key, plain: bool) -> Option<PlayKey> {
    if !plain {
        return None;
    }
    Some(match key {
        gdk::Key::space | gdk::Key::KP_Space => PlayKey::PlayPause,
        gdk::Key::Left | gdk::Key::KP_Left => PlayKey::Seek { forward: false },
        gdk::Key::Right | gdk::Key::KP_Right => PlayKey::Seek { forward: true },
        gdk::Key::Up | gdk::Key::KP_Up => PlayKey::Volume { up: true },
        gdk::Key::Down | gdk::Key::KP_Down => PlayKey::Volume { up: false },
        gdk::Key::m | gdk::Key::M => PlayKey::Mute,
        gdk::Key::f | gdk::Key::F => PlayKey::Fullscreen,
        _ => return None,
    })
}

/// Where a seek of [`SEEK_STEP`] from `position` lands, within the length when it is known.
pub fn seek_target(position: Duration, length: Option<Duration>, forward: bool) -> Duration {
    let target = if forward {
        position.saturating_add(SEEK_STEP)
    } else {
        position.saturating_sub(SEEK_STEP)
    };
    match length {
        Some(length) => target.min(length),
        None => target,
    }
}

/// What the player is told at the end of a video or a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtEnd {
    /// From the start again: Repeat is on.
    Again,
    /// It stops on its last frame. The player is left as it is: GstPlay's pause at its
    /// end goes back to the start.
    Stop,
}

/// What play or pause tells the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Play,
    Pause,
    /// It had stopped at its end: from the start.
    PlayFromStart,
}

/// How the player seeks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seek {
    /// Playing or paused, it stays so.
    AsItIs,
    /// Paused, then seeked: at its end GstPlay would play on from where it seeks to.
    PausedFirst,
}

/// Whether a video or a sound is to play, and whether it stopped at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transport {
    wants_play: bool,
    ended: bool,
}

impl Transport {
    /// A fresh item, which plays at once.
    pub fn started() -> Transport {
        Transport {
            wants_play: true,
            ended: false,
        }
    }

    /// Whether it plays, or is to play once its stream flows.
    pub fn plays(self) -> bool {
        self.wants_play && !self.ended
    }

    /// Whether it stopped at its end, where it shows its whole length as played.
    pub fn ended(self) -> bool {
        self.ended
    }

    /// The end of the stream: from the start again with Repeat on, else stopped.
    pub fn at_end(self, repeat: bool) -> (Transport, AtEnd) {
        if repeat {
            (self, AtEnd::Again)
        } else {
            (
                Transport {
                    wants_play: false,
                    ended: true,
                },
                AtEnd::Stop,
            )
        }
    }

    /// Play or pause.
    pub fn toggled(self) -> (Transport, Toggle) {
        let toggle = if self.ended {
            Toggle::PlayFromStart
        } else if self.wants_play {
            Toggle::Pause
        } else {
            Toggle::Play
        };
        let after = Transport {
            wants_play: toggle != Toggle::Pause,
            ended: false,
        };
        (after, toggle)
    }

    /// A seek: no longer at the end, and playing or paused as it was; how the player
    /// is to seek.
    pub fn seeked(self) -> (Transport, Seek) {
        let seek = if self.ended {
            Seek::PausedFirst
        } else {
            Seek::AsItIs
        };
        let after = Transport {
            ended: false,
            ..self
        };
        (after, seek)
    }
}

/// Whether an item shows the sound's page: a sound, or a video whose file turned out to
/// have no video stream (`video_streams` once the player knows the streams).
pub fn plays_as_sound(kind: ItemKind, video_streams: Option<usize>) -> bool {
    kind == ItemKind::Audio || video_streams == Some(0)
}

/// Where the volume and the subtitles are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The volume's button in the control bar; else a section of the playback menu.
    pub volume_in_bar: bool,
    /// The subtitles' button in the control bar.
    pub subtitles_in_bar: bool,
    /// The subtitles as a section of the playback menu.
    pub subtitles_in_menu: bool,
}

/// Where the volume and the subtitles go: in the control bar, but in the playback menu
/// while the page is narrow (under 500 sp). Subtitles show only when there are any.
pub fn placement(narrow: bool, has_subtitles: bool) -> Placement {
    Placement {
        volume_in_bar: !narrow,
        subtitles_in_bar: !narrow && has_subtitles,
        subtitles_in_menu: narrow && has_subtitles,
    }
}

/// A stream's format as its caps give it: the structure's name, and `mpegversion` for
/// the names that need it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Codec {
    pub name: String,
    pub mpeg_version: Option<i32>,
}

/// The name a Can't Play page gives a codec; none for one it does not know, which then
/// gets the page's generic body. Codec names are the same in every language.
pub fn codec_name(codec: &Codec) -> Option<&'static str> {
    Some(match (codec.name.as_str(), codec.mpeg_version) {
        ("video/x-av1", _) => "AV1",
        ("video/x-h264", _) => "H.264",
        ("video/x-h265", _) => "H.265",
        ("video/x-h266", _) => "H.266",
        ("video/x-vp8", _) => "VP8",
        ("video/x-vp9", _) => "VP9",
        ("video/x-theora", _) => "Theora",
        ("video/x-prores", _) => "ProRes",
        ("video/x-wmv", _) => "WMV",
        ("video/mpeg", Some(1)) => "MPEG-1",
        ("video/mpeg", Some(2)) => "MPEG-2",
        ("video/mpeg", Some(4)) => "MPEG-4",
        ("audio/x-opus", _) => "Opus",
        ("audio/x-vorbis", _) => "Vorbis",
        ("audio/x-flac", _) => "FLAC",
        ("audio/x-alac", _) => "ALAC",
        ("audio/x-ac3", _) => "AC-3",
        ("audio/x-eac3", _) => "E-AC-3",
        ("audio/x-dts", _) => "DTS",
        ("audio/x-wma", _) => "WMA",
        ("audio/mpeg", Some(1)) => "MP3",
        ("audio/mpeg", Some(2 | 4)) => "AAC",
        _ => return None,
    })
}

/// The codec a Can't Play page names: the one the missing-plugin message is for, which
/// is the stream that has no decoder, else the stream's own; none when neither has a
/// name.
pub fn missing_codec(missing: Option<&Codec>, stream: Option<&Codec>) -> Option<&'static str> {
    missing
        .and_then(codec_name)
        .or_else(|| stream.and_then(codec_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_total_is_the_librarys_length_and_the_time_played_is_held_to_it() {
        let ms = Duration::from_millis;
        let library = Some(ms(20_000));
        let player = Some(ms(19_980));
        assert_eq!(
            shown_times(ms(5_000), library, player),
            (ms(5_000), ms(20_000))
        );
        assert_eq!(
            shown_times(ms(19_980), library, player),
            (ms(19_980), ms(20_000))
        );
        // A player that runs past the library's length.
        assert_eq!(
            shown_times(ms(20_040), library, Some(ms(20_040))),
            (ms(20_000), ms(20_000))
        );
        // The library's length shows before the player has one.
        assert_eq!(
            shown_times(Duration::ZERO, library, None),
            (ms(0), ms(20_000))
        );
        // With none from the library, the player's.
        assert_eq!(
            shown_times(ms(5_000), None, player),
            (ms(5_000), ms(19_980))
        );
        // A length of 0 from the library is none.
        assert_eq!(
            shown_times(ms(5_000), Some(ms(0)), player),
            (ms(5_000), ms(19_980))
        );
        // With neither, the time played is all there is.
        assert_eq!(shown_times(ms(5_000), None, None), (ms(5_000), ms(0)));
    }

    #[test]
    fn times_are_minutes_and_seconds_with_hours_only_when_there_are_any() {
        assert_eq!(time_text(Duration::ZERO), "0:00");
        assert_eq!(time_text(Duration::from_millis(7_900)), "0:07");
        assert_eq!(time_text(Duration::from_secs(62)), "1:02");
        assert_eq!(time_text(Duration::from_secs(59 * 60 + 59)), "59:59");
        assert_eq!(time_text(Duration::from_secs(3723)), "1:02:03");
        assert_eq!(time_text(Duration::from_secs(36_000)), "10:00:00");
    }

    #[test]
    fn the_volume_icon_follows_the_level_and_mute() {
        assert_eq!(volume_icon(1.0, false), "audio-volume-high-symbolic");
        assert_eq!(volume_icon(0.7, false), "audio-volume-high-symbolic");
        assert_eq!(volume_icon(0.5, false), "audio-volume-medium-symbolic");
        assert_eq!(volume_icon(0.2, false), "audio-volume-low-symbolic");
        assert_eq!(volume_icon(0.0, false), "audio-volume-muted-symbolic");
        assert_eq!(volume_icon(1.0, true), "audio-volume-muted-symbolic");
    }

    #[test]
    fn volume_steps_stay_within_silence_and_full() {
        assert_eq!(volume_step(0.5, true), 0.6);
        assert_eq!(volume_step(0.5, false), 0.4);
        assert_eq!(volume_step(1.0, true), 1.0);
        assert_eq!(volume_step(0.0, false), 0.0);
        assert_eq!(volume_step(0.95, true), 1.0);
        let mut volume = 0.0;
        for _ in 0..10 {
            volume = volume_step(volume, true);
        }
        assert_eq!(volume, 1.0);
    }

    #[test]
    fn the_speeds_are_named_with_normal_for_one() {
        let labels: Vec<String> = SPEEDS.iter().map(|speed| speed_label(*speed)).collect();
        assert_eq!(labels, ["0.5×", "0.75×", "Normal", "1.25×", "1.5×", "2×"]);
    }

    #[test]
    fn a_track_is_its_language_else_its_number() {
        assert_eq!(track_label(Some("English"), 0), "English");
        assert_eq!(track_label(Some(" "), 1), "Track 2");
        assert_eq!(track_label(None, 0), "Track 1");
    }

    #[test]
    fn keys_play_seek_and_change_the_volume() {
        assert_eq!(play_key(gdk::Key::space, true), Some(PlayKey::PlayPause));
        assert_eq!(
            play_key(gdk::Key::Left, true),
            Some(PlayKey::Seek { forward: false })
        );
        assert_eq!(
            play_key(gdk::Key::Right, true),
            Some(PlayKey::Seek { forward: true })
        );
        assert_eq!(
            play_key(gdk::Key::Up, true),
            Some(PlayKey::Volume { up: true })
        );
        assert_eq!(
            play_key(gdk::Key::Down, true),
            Some(PlayKey::Volume { up: false })
        );
        assert_eq!(play_key(gdk::Key::m, true), Some(PlayKey::Mute));
        assert_eq!(play_key(gdk::Key::f, true), Some(PlayKey::Fullscreen));
    }

    #[test]
    fn keys_that_step_items_and_keys_with_modifiers_are_not_playbacks() {
        for key in [
            gdk::Key::Page_Up,
            gdk::Key::Page_Down,
            gdk::Key::Home,
            gdk::Key::End,
            gdk::Key::F11,
            gdk::Key::Escape,
        ] {
            assert_eq!(play_key(key, true), None, "{key:?}");
        }
        assert_eq!(play_key(gdk::Key::Left, false), None);
        assert_eq!(play_key(gdk::Key::space, false), None);
    }

    #[test]
    fn a_seek_stays_within_the_length() {
        let second = Duration::from_secs(1);
        assert_eq!(seek_target(5 * second, None, false), Duration::ZERO);
        assert_eq!(seek_target(5 * second, None, true), 15 * second);
        assert_eq!(
            seek_target(15 * second, Some(20 * second), true),
            20 * second
        );
        assert_eq!(
            seek_target(15 * second, Some(20 * second), false),
            5 * second
        );
    }

    #[test]
    fn at_the_end_it_stops_unless_repeat_is_on() {
        let (after, at_end) = Transport::started().at_end(false);
        assert_eq!(at_end, AtEnd::Stop);
        assert!(!after.plays());
        let (after, at_end) = Transport::started().at_end(true);
        assert_eq!(at_end, AtEnd::Again);
        assert!(after.plays());
    }

    #[test]
    fn play_or_pause_toggles_and_after_the_end_starts_from_the_start() {
        let (paused, toggle) = Transport::started().toggled();
        assert_eq!(toggle, Toggle::Pause);
        assert!(!paused.plays());
        let (playing, toggle) = paused.toggled();
        assert_eq!(toggle, Toggle::Play);
        assert!(playing.plays());
        let (ended, _) = Transport::started().at_end(false);
        let (again, toggle) = ended.toggled();
        assert_eq!(toggle, Toggle::PlayFromStart);
        assert!(again.plays());
    }

    #[test]
    fn a_seek_after_the_end_stays_paused_until_play() {
        let (ended, _) = Transport::started().at_end(false);
        assert!(ended.ended());
        let (seeked, seek) = ended.seeked();
        assert_eq!(seek, Seek::PausedFirst);
        assert!(!seeked.plays());
        assert!(!seeked.ended());
        let (playing, toggle) = seeked.toggled();
        assert_eq!(toggle, Toggle::Play);
        assert!(playing.plays());
    }

    #[test]
    fn a_seek_while_playing_or_paused_keeps_it_so() {
        assert_eq!(
            Transport::started().seeked(),
            (Transport::started(), Seek::AsItIs)
        );
        let (paused, _) = Transport::started().toggled();
        assert_eq!(paused.seeked(), (paused, Seek::AsItIs));
    }

    #[test]
    fn with_a_menu_open_only_escape_f9_and_f11_are_the_pages() {
        for key in [
            gdk::Key::Left,
            gdk::Key::Right,
            gdk::Key::Up,
            gdk::Key::Down,
            gdk::Key::space,
            gdk::Key::Page_Up,
            gdk::Key::Page_Down,
            gdk::Key::Home,
            gdk::Key::End,
            gdk::Key::m,
            gdk::Key::f,
        ] {
            assert!(left_to_menu(true, key), "{key:?}");
            assert!(!left_to_menu(false, key), "{key:?}");
        }
        for key in [gdk::Key::Escape, gdk::Key::F9, gdk::Key::F11] {
            assert!(!left_to_menu(true, key), "{key:?}");
        }
    }

    #[test]
    fn caps_lock_capitals_are_the_same_keys_but_shift_is_not() {
        // Caps Lock gives the capital with no modifier held.
        assert_eq!(play_key(gdk::Key::M, true), Some(PlayKey::Mute));
        assert_eq!(play_key(gdk::Key::F, true), Some(PlayKey::Fullscreen));
        assert_eq!(play_key(gdk::Key::M, false), None);
        assert_eq!(play_key(gdk::Key::F, false), None);
    }

    #[test]
    fn a_video_with_no_video_stream_shows_as_a_sound() {
        assert!(plays_as_sound(ItemKind::Audio, None));
        assert!(plays_as_sound(ItemKind::Audio, Some(1)));
        assert!(!plays_as_sound(ItemKind::Video, None));
        assert!(!plays_as_sound(ItemKind::Video, Some(1)));
        assert!(plays_as_sound(ItemKind::Video, Some(0)));
    }

    #[test]
    fn narrow_moves_the_volume_and_subtitles_into_the_menu() {
        assert_eq!(
            placement(false, true),
            Placement {
                volume_in_bar: true,
                subtitles_in_bar: true,
                subtitles_in_menu: false
            }
        );
        assert_eq!(
            placement(true, true),
            Placement {
                volume_in_bar: false,
                subtitles_in_bar: false,
                subtitles_in_menu: true
            }
        );
        assert!(!placement(false, false).subtitles_in_bar);
        assert!(!placement(true, false).subtitles_in_menu);
    }

    fn codec(name: &str) -> Codec {
        Codec {
            name: name.to_owned(),
            mpeg_version: None,
        }
    }

    fn mpeg(name: &str, version: i32) -> Codec {
        Codec {
            name: name.to_owned(),
            mpeg_version: Some(version),
        }
    }

    #[test]
    fn codecs_are_named_from_their_caps() {
        assert_eq!(codec_name(&codec("video/x-av1")), Some("AV1"));
        assert_eq!(codec_name(&codec("video/x-h264")), Some("H.264"));
        assert_eq!(codec_name(&codec("video/x-h265")), Some("H.265"));
        assert_eq!(codec_name(&codec("video/x-vp9")), Some("VP9"));
        assert_eq!(codec_name(&codec("audio/x-opus")), Some("Opus"));
        assert_eq!(codec_name(&codec("audio/x-flac")), Some("FLAC"));
        assert_eq!(codec_name(&mpeg("audio/mpeg", 1)), Some("MP3"));
        assert_eq!(codec_name(&mpeg("audio/mpeg", 4)), Some("AAC"));
        assert_eq!(codec_name(&mpeg("video/mpeg", 2)), Some("MPEG-2"));
        assert_eq!(codec_name(&codec("audio/mpeg")), None);
        assert_eq!(codec_name(&codec("video/x-unknown")), None);
    }

    #[test]
    fn the_missing_codec_is_the_missing_decoders_else_the_streams() {
        assert_eq!(
            missing_codec(Some(&codec("video/x-av1")), Some(&codec("video/x-h264"))),
            Some("AV1")
        );
        assert_eq!(
            missing_codec(None, Some(&codec("video/x-vp9"))),
            Some("VP9")
        );
        assert_eq!(
            missing_codec(Some(&codec("video/x-unknown")), Some(&codec("video/x-vp9"))),
            Some("VP9")
        );
        assert_eq!(missing_codec(Some(&codec("video/x-unknown")), None), None);
        assert_eq!(missing_codec(None, None), None);
    }
}
