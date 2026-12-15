//! The rules of playing a video or a sound, with no widgets
//! (docs/design/gnome-screens.md, Controls over the media, The two menus, Pointer and
//! keys, The viewer in a narrow window).

use std::time::Duration;

use gtk::gdk;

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

/// What `key` does while a video or a sound is shown with its controls; `plain` is
/// whether no modifier is held. Page Up, Page Down, Home and End still step through the
/// items, so they are not here.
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

/// What happens at the end of a video or a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtEnd {
    /// From the start again: Repeat is on.
    Again,
    /// It stops on its last frame.
    Stop,
}

pub fn at_end(repeat: bool) -> AtEnd {
    if repeat { AtEnd::Again } else { AtEnd::Stop }
}

/// What play or pause does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Play,
    Pause,
    /// It had stopped at its end: from the start.
    PlayFromStart,
}

/// What play or pause does, for whether it is playing and whether it stopped at its end.
pub fn toggle(playing: bool, ended: bool) -> Toggle {
    if ended {
        Toggle::PlayFromStart
    } else if playing {
        Toggle::Pause
    } else {
        Toggle::Play
    }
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

/// The codec a Can't Play page names: the one the missing-plugin message describes
/// ("AV1 decoder" names AV1), which is the stream that has no decoder, else the stream's
/// own as GStreamer names it; none when neither says.
pub fn missing_codec(missing_decoder: Option<&str>, stream_codec: Option<&str>) -> Option<String> {
    let named = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    missing_decoder
        .and_then(|description| named(description.strip_suffix(" decoder").unwrap_or(description)))
        .or_else(|| stream_codec.and_then(named))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(at_end(false), AtEnd::Stop);
        assert_eq!(at_end(true), AtEnd::Again);
    }

    #[test]
    fn play_after_the_end_starts_again_from_the_start() {
        assert_eq!(toggle(true, false), Toggle::Pause);
        assert_eq!(toggle(false, false), Toggle::Play);
        assert_eq!(toggle(false, true), Toggle::PlayFromStart);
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

    #[test]
    fn the_missing_codec_is_the_missing_decoders_else_the_streams() {
        assert_eq!(
            missing_codec(Some("AV1 decoder"), Some("AV1 (Main Profile)")).as_deref(),
            Some("AV1")
        );
        assert_eq!(missing_codec(None, Some("VP9")).as_deref(), Some("VP9"));
        assert_eq!(
            missing_codec(Some(" decoder"), Some("VP9")).as_deref(),
            Some("VP9")
        );
        assert_eq!(missing_codec(Some("AV1"), None).as_deref(), Some("AV1"));
        assert_eq!(missing_codec(None, Some("")), None);
        assert_eq!(missing_codec(None, None), None);
    }
}
