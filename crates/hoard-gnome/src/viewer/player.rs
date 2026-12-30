//! The player of one video or sound: GStreamer's GstPlay reading the item's file through
//! the app's own `hoard://` source, its pictures drawn by the runtime's
//! `gtk4paintablesink` (docs/design/gnome.md, Video and audio; decision 0065).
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
use gtk::{gdk, gio, glib};

use super::playback::Codec;
use super::shown::FileFailure;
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
    /// or `audio`), with the stream's format and GStreamer's description of the decoder.
    MissingDecoder {
        kind: String,
        codec: Option<Codec>,
        description: Option<String>,
    },
    /// A failure that stops playback, and why reading the file failed if that is what
    /// did.
    Error {
        error: glib::Error,
        read_failed: Option<FileFailure>,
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
    /// How many video streams the file has; `None` until the streams are known.
    pub video_streams: Option<usize>,
    /// The format of the first video and audio stream.
    pub video_codec: Option<Codec>,
    pub audio_codec: Option<Codec>,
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
            video_streams: Some(info.number_of_video_streams() as usize),
            video_codec: info
                .video_streams()
                .first()
                .and_then(|stream| stream.caps())
                .and_then(|caps| codec_of(&caps)),
            audio_codec: info
                .audio_streams()
                .first()
                .and_then(|stream| stream.caps())
                .and_then(|caps| codec_of(&caps)),
        }
    }
}

pub struct Player {
    /// Taken by `drop`, which tears it down off the main thread.
    running: Option<Running>,
    paintable: gdk::Paintable,
    bus: Option<(gst::Bus, glib::SignalHandlerId)>,
    events: glib::JoinHandle<()>,
}

/// What plays, all of it free to be torn down on another thread.
struct Running {
    play: gst_play::Play,
    /// Keeps the signals coming.
    _adapter: gst_play::PlaySignalAdapter,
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
            running: Some(Running {
                play,
                _adapter: adapter,
                _registered: registered,
            }),
            paintable,
            bus,
            events,
        })
    }

    /// The GstPlay, there until the player is dropped.
    fn engine(&self) -> &gst_play::Play {
        &self.running.as_ref().expect("running until dropped").play
    }

    /// What the video is drawn into.
    pub fn paintable(&self) -> &gdk::Paintable {
        &self.paintable
    }

    pub fn play(&self) {
        self.engine().play();
    }

    pub fn pause(&self) {
        self.engine().pause();
    }

    pub fn seek(&self, position: Duration) {
        self.engine()
            .seek(gst::ClockTime::from_nseconds(position.as_nanos() as u64));
    }

    pub fn set_volume(&self, volume: f64) {
        self.engine().set_volume(volume);
    }

    pub fn set_muted(&self, muted: bool) {
        self.engine().set_mute(muted);
    }

    pub fn set_speed(&self, speed: f64) {
        self.engine().set_rate(speed);
    }

    /// Plays the audio stream of this id.
    pub fn set_audio_track(&self, id: &str) {
        if let Err(error) = self.engine().set_audio_track_id(Some(id)) {
            eprintln!("hoard-gnome: no audio track {id}: {error}");
        }
    }

    /// Shows the subtitle stream of this id, or none.
    pub fn set_subtitles(&self, id: Option<&str>) {
        self.engine().set_subtitle_track_enabled(id.is_some());
        if let Some(id) = id
            && let Err(error) = self.engine().set_subtitle_track_id(Some(id))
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
        // Not on the main thread: GstPlay's thread may be in a state change of the sink
        // that waits for the main thread (its first, from Null to Ready, does), and
        // setting the pipeline's state or dropping GstPlay, which joins its thread,
        // would then wait for it in turn. The pipeline is set to Null before the address
        // is let go of, so that nothing reads the file after.
        if let Some(running) = self.running.take() {
            gio::spawn_blocking(move || {
                running.play.stop();
                let _ = running.play.pipeline().set_state(gst::State::Null);
                drop(running);
            });
        }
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
            read_failed: details
                .filter(|details| details.name() == source::READ_FAILED)
                .map(|details| FileFailure::of_name(details.get("reason").unwrap_or_default())),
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
        codec: codec_of(&caps),
        description: structure.get::<String>("name").ok(),
    })
}

/// The format of the first structure of `caps`.
fn codec_of(caps: &gst::CapsRef) -> Option<Codec> {
    let structure = caps.structure(0)?;
    Some(Codec {
        name: structure.name().to_string(),
        mpeg_version: structure.get::<i32>("mpegversion").ok(),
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
