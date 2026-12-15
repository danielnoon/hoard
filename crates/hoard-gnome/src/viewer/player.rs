//! The player of one video or sound: GStreamer's GstPlay reading the item's file through
//! the app's own `hoard://` source, its pictures drawn by the runtime's
//! `gtk4paintablesink` (docs/design/gnome.md, Video and audio; decision 0064).
//!
//! GstPlay's signals are emitted on the default main context by its signal adapter;
//! they cross to the page as [`Event`]s over a channel, since its handlers must be
//! `Send`. A missing decoder is read from the pipeline's bus, whose messages GstPlay
//! emits as signals on its own thread. Dropping the player stops it: no pipeline
//! outlives its page.

use std::time::Duration;

use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt;
use gst::prelude::*;
use gst_play::prelude::*;
use gstreamer as gst;
use gstreamer_play as gst_play;
use gtk::{gdk, glib};

use super::source::{self, Registered, Source, register};

/// What the player reports to the page.
#[derive(Debug)]
pub enum Event {
    /// Playing, paused, buffering or stopped.
    State(gst_play::PlayState),
    Position(Duration),
    Length(Duration),
    SeekDone,
    EndOfStream,
    /// The streams, once they are known.
    Media(Media),
    /// No decoder for a stream of this kind (the top level of its media type, `video`
    /// or `audio`), with the decoder's description when GStreamer has one.
    MissingDecoder {
        kind: String,
        description: Option<String>,
    },
    /// A failure that stops playback, and whether it was reading the file that failed.
    Error {
        error: glib::Error,
        read_failed: bool,
    },
    /// A failure it plays on through.
    Warning(glib::Error),
}

/// An audio or subtitle stream of the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// The stream's id, which playbin3 selects it by.
    pub id: String,
    pub language: Option<String>,
}

/// The streams of the file.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Media {
    pub audio: Vec<Track>,
    pub subtitles: Vec<Track>,
    /// The codec of the first video and audio stream, as GStreamer names it.
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

impl Media {
    fn of(info: &gst_play::PlayMediaInfo) -> Media {
        let track = |id: glib::GString, language: Option<glib::GString>| Track {
            id: id.to_string(),
            language: language.map(|language| language.to_string()),
        };
        Media {
            audio: info
                .audio_streams()
                .iter()
                .map(|stream| track(stream.stream_id(), stream.language()))
                .collect(),
            subtitles: info
                .subtitle_streams()
                .iter()
                .map(|stream| track(stream.stream_id(), stream.language()))
                .collect(),
            video_codec: info
                .video_streams()
                .first()
                .and_then(|stream| stream.codec())
                .map(|codec| codec.to_string()),
            audio_codec: info
                .audio_streams()
                .first()
                .and_then(|stream| stream.codec())
                .map(|codec| codec.to_string()),
        }
    }
}

pub struct Player {
    play: gst_play::Play,
    /// Keeps the signals coming; dropped with the player.
    _adapter: gst_play::PlaySignalAdapter,
    paintable: gdk::Paintable,
    bus: Option<(gst::Bus, glib::SignalHandlerId)>,
    events: glib::JoinHandle<()>,
    /// The file's address, for as long as the player reads it.
    _registered: Registered,
}

impl Player {
    /// A player of `source`'s file, which starts at once; its events go to `on_event`
    /// on the main loop until it is dropped.
    pub fn new(source: Source, on_event: impl Fn(Event) + 'static) -> Result<Player, String> {
        let sink = gst::ElementFactory::make("gtk4paintablesink")
            .build()
            .map_err(|error| format!("no video sink: {error}"))?;
        let paintable = sink.property::<gdk::Paintable>("paintable");
        let renderer = gst_play::PlayVideoOverlayVideoRenderer::with_sink(&sink);
        let play = gst_play::Play::new(Some(renderer.upcast::<gst_play::PlayVideoRenderer>()));
        set_debug_audio_sink(&play);
        let adapter = gst_play::PlaySignalAdapter::new(&play);
        let (send, mut received) = unbounded();
        connect(&adapter, &send);
        let bus = play.pipeline().bus().map(|bus| {
            let send = send.clone();
            let handler = bus.connect_message(Some("element"), move |_, message| {
                if let Some(event) = missing_decoder(message) {
                    let _ = send.unbounded_send(event);
                }
            });
            (bus, handler)
        });
        let events = glib::spawn_future_local(async move {
            while let Some(event) = received.next().await {
                on_event(event);
            }
        });
        let registered = register(source);
        play.set_uri(Some(&registered.uri()));
        // Subtitles start off, as the subtitles menu says, until one is chosen.
        play.set_subtitle_track_enabled(false);
        play.play();
        Ok(Player {
            play,
            _adapter: adapter,
            paintable,
            bus,
            events,
            _registered: registered,
        })
    }

    /// What the video is drawn into.
    pub fn paintable(&self) -> &gdk::Paintable {
        &self.paintable
    }

    pub fn play(&self) {
        self.play.play();
    }

    pub fn pause(&self) {
        self.play.pause();
    }

    pub fn seek(&self, position: Duration) {
        self.play
            .seek(gst::ClockTime::from_nseconds(position.as_nanos() as u64));
    }

    pub fn set_volume(&self, volume: f64) {
        self.play.set_volume(volume);
    }

    pub fn set_muted(&self, muted: bool) {
        self.play.set_mute(muted);
    }

    pub fn set_speed(&self, speed: f64) {
        self.play.set_rate(speed);
    }

    /// Plays the audio stream of this id.
    pub fn set_audio_track(&self, id: &str) {
        if let Err(error) = self.play.set_audio_track_id(Some(id)) {
            eprintln!("hoard-gnome: no audio track {id}: {error}");
        }
    }

    /// Shows the subtitle stream of this id, or none.
    pub fn set_subtitles(&self, id: Option<&str>) {
        self.play.set_subtitle_track_enabled(id.is_some());
        if let Some(id) = id
            && let Err(error) = self.play.set_subtitle_track_id(Some(id))
        {
            eprintln!("hoard-gnome: no subtitle track {id}: {error}");
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.events.abort();
        if let Some((bus, handler)) = self.bus.take() {
            bus.disconnect(handler);
        }
        self.play.stop();
        // `stop` is asynchronous, on GstPlay's own thread; the pipeline itself is set to
        // Null here, so that nothing reads the file once the page has let go of it.
        let _ = self.play.pipeline().set_state(gst::State::Null);
    }
}

/// Sends the adapter's signals as events.
fn connect(adapter: &gst_play::PlaySignalAdapter, send: &UnboundedSender<Event>) {
    let sender = || {
        let send = send.clone();
        move |event: Event| {
            // The receiver is gone only once the player is.
            let _ = send.unbounded_send(event);
        }
    };
    let duration = |time: gst::ClockTime| Duration::from_nanos(time.nseconds());
    let send = sender();
    adapter.connect_state_changed(move |_, state| send(Event::State(state)));
    let send = sender();
    adapter.connect_position_updated(move |_, position| {
        if let Some(position) = position {
            send(Event::Position(duration(position)));
        }
    });
    let send = sender();
    adapter.connect_duration_changed(move |_, length| {
        if let Some(length) = length {
            send(Event::Length(duration(length)));
        }
    });
    let send = sender();
    adapter.connect_seek_done(move |_, _| send(Event::SeekDone));
    let send = sender();
    adapter.connect_end_of_stream(move |_| send(Event::EndOfStream));
    let send = sender();
    adapter.connect_media_info_updated(move |_, info| send(Event::Media(Media::of(info))));
    let send = sender();
    adapter.connect_error(move |_, error, details| {
        // GstPlay passes on the details of the element's error message, not its domain.
        send(Event::Error {
            error: error.clone(),
            read_failed: details.is_some_and(|details| details.name() == source::READ_FAILED),
        })
    });
    let send = sender();
    adapter.connect_warning(move |_, error, _| send(Event::Warning(error.clone())));
}

/// The event of a missing-plugin message for a decoder.
fn missing_decoder(message: &gst::Message) -> Option<Event> {
    let structure = message.structure()?;
    if structure.name() != "missing-plugin" || structure.get::<&str>("type").ok() != Some("decoder")
    {
        return None;
    }
    let caps = structure.get::<gst::Caps>("detail").ok()?;
    let kind = caps.structure(0)?.name().split('/').next()?.to_owned();
    Some(Event::MissingDecoder {
        kind,
        description: structure.get::<String>("name").ok(),
    })
}

/// A build for development plays through the audio sink `HOARD_AUDIO_SINK` describes,
/// such as `fakesink sync=true`, where the machine has no sound to play to.
fn set_debug_audio_sink(play: &gst_play::Play) {
    #[cfg(debug_assertions)]
    if let Some(description) = std::env::var_os("HOARD_AUDIO_SINK") {
        match gst::parse::bin_from_description(&description.to_string_lossy(), true) {
            Ok(sink) => play.pipeline().set_property("audio-sink", sink),
            Err(error) => eprintln!("hoard-gnome: HOARD_AUDIO_SINK: {error}"),
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = play;
}
