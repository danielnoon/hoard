//! The set of formats Hoard shows, and the judgement of a file against it
//! (docs/design/server.md, "The set"; decision 0071).
//!
//! [`judge`] reads what `ffprobe` reported of a file, with the probe's facts, and answers
//! whether the file is in the set, convertible into it, or neither; [`conversion`], what
//! a convertible file becomes (docs/design/server.md, "Converting").

pub mod jxl;

use hoard_api::Kind;

use crate::probe::{self, Facts, Report, Stream};

/// What a file is, against the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judgement {
    /// Stored and shown as it was added.
    InSet,
    /// Outside the set, and to be converted into it.
    Convertible,
    /// Not media Hoard takes: its item is refused.
    Neither,
}

/// Judges a file by `report` and `facts`, the probe's after its animated-WebP correction,
/// by the rule of docs/design/server.md, "The set".
pub fn judge(report: &Report, facts: &Facts) -> Judgement {
    let pictures: Vec<&Stream> = report.streams().iter().filter(|s| s.is_picture()).collect();
    let sounds: Vec<&Stream> = report.streams().iter().filter(|s| s.is_sound()).collect();
    if pictures
        .iter()
        .any(|stream| stream.codec_name() == Some("svg"))
    {
        return Judgement::Neither;
    }
    // The kind is read from the streams that count: none, and the file is no media.
    let Some(kind) = facts
        .kind
        .filter(|_| !pictures.is_empty() || !sounds.is_empty())
    else {
        return Judgement::Neither;
    };
    let container = container(report);
    let in_set = match kind {
        Kind::Image => match container {
            Container::Named("jpeg_pipe" | "png_pipe" | "webp_pipe" | "webp" | "gif") => true,
            Container::Avif => pictures
                .first()
                .and_then(|stream| stream.pix_fmt())
                .is_some_and(|format| !has_bit_depth(format)),
            _ => false,
        },
        Kind::Animation => matches!(
            container,
            Container::Named("gif" | "webp_pipe" | "webp" | "webp_anim")
        ),
        Kind::Audio => {
            let all = |codecs: &[&str]| {
                sounds.iter().all(|stream| {
                    stream
                        .codec_name()
                        .is_some_and(|name| codecs.contains(&name))
                })
            };
            match container {
                Container::Named("mp3") => all(&["mp3"]),
                Container::Mp4 => all(&["aac"]),
                Container::Named("ogg") => all(&["opus"]) || all(&["vorbis"]),
                Container::Named("flac") => true,
                Container::Named("wav") => sounds.iter().all(|stream| {
                    stream
                        .codec_name()
                        .is_some_and(|name| name.starts_with("pcm_"))
                }),
                _ => false,
            }
        }
        Kind::Video => {
            matches!(container, Container::Mp4 | Container::Matroska)
                && matches!(pictures.as_slice(), [picture] if video_in_set(picture))
                && sounds.iter().all(|stream| {
                    matches!(
                        stream.codec_name(),
                        Some("aac" | "mp3" | "opus" | "vorbis" | "flac")
                    )
                })
        }
        // The probe never answers a kind this build does not know.
        Kind::Unknown => false,
    };
    if in_set {
        Judgement::InSet
    } else {
        Judgement::Convertible
    }
}

/// What a convertible file becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// A still picture stored without loss, or one the server cannot tell.
    Png,
    /// Any other still picture.
    Avif,
    /// An animation, lossless when the source is.
    AnimatedWebp { lossless: bool },
    /// A video: an MP4 of the streams its plan keeps.
    Video(VideoPlan),
    /// A sound: its first sound stream, in the container its plan names.
    Sound(SoundPlan),
}

/// What a video's conversion keeps of it, each stream by its index in the file (ffmpeg's
/// `0:N`), in an MP4 with the file's tags and chapters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoPlan {
    /// The first picture stream; any other, and every attached picture, is dropped.
    pub picture: usize,
    /// How it is encoded; `None` when it is copied.
    pub encode: Option<Av1>,
    /// Whether it is HEVC, which a copy tags `hvc1`.
    pub hevc: bool,
    /// Every sound stream, copied or encoded.
    pub sounds: Vec<(usize, Sound)>,
    /// The text subtitle streams, made MP4's `mov_text`; other subtitles are dropped.
    pub subtitles: Vec<usize>,
}

/// A picture stream encoded as AV1 by SVT-AV1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Av1 {
    /// 10 bits a channel (`yuv420p10le`) when the source has more than 8, else 8.
    pub ten_bit: bool,
    /// Deinterlaced first, by `bwdif`.
    pub deinterlace: bool,
    /// A side is under 4 pixels, which SVT-AV1 does not take: it is scaled to 4.
    pub small: bool,
    /// Its times start at 0 (`setpts=PTS-STARTPTS`): an AVI's picture with B-frames,
    /// which would otherwise start that many frames after its sound.
    pub from_zero: bool,
    /// The source's colour primaries, transfer, matrix and range, passed on where known.
    pub colour: [Option<String>; 4],
}

/// What becomes of a sound stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Copied as it is.
    Copy,
    /// Encoded as FLAC, keeping its sample format where FLAC holds it; DSD, which has
    /// none, at 24 bits and 88.2 kHz.
    Flac { dsd: bool },
    /// Encoded as Opus at `kbits` kbit/s, in `channels` channels (1 to 8) of the layout
    /// libopus takes for that count ([`opus_layout`]).
    Opus { kbits: u32, channels: u32 },
}

/// What a sound's conversion keeps of it: its first sound stream, with the file's tags,
/// and its cover pictures where the container carries them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundPlan {
    /// The first sound stream, by its index in the file.
    pub stream: usize,
    pub sound: Sound,
    pub into: SoundContainer,
    /// The attached pictures kept, into FLAC, M4A and MP3, by index, each with whether
    /// it is encoded as PNG, as any but a PNG or a JPEG is.
    pub covers: Vec<(usize, bool)>,
}

/// The container a sound is converted into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundContainer {
    /// AAC in MP4.
    M4a,
    /// Opus in Ogg.
    OggOpus,
    /// Vorbis in Ogg.
    OggVorbis,
    Flac,
    Mp3,
}

impl SoundContainer {
    /// ffmpeg's muxer for it.
    pub fn muxer(self) -> &'static str {
        match self {
            SoundContainer::M4a => "ipod",
            SoundContainer::OggOpus | SoundContainer::OggVorbis => "ogg",
            SoundContainer::Flac => "flac",
            SoundContainer::Mp3 => "mp3",
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            SoundContainer::M4a => "audio/mp4",
            SoundContainer::OggOpus | SoundContainer::OggVorbis => "audio/ogg",
            SoundContainer::Flac => "audio/flac",
            SoundContainer::Mp3 => "audio/mpeg",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            SoundContainer::M4a => "m4a",
            SoundContainer::OggOpus => "opus",
            SoundContainer::OggVorbis => "ogg",
            SoundContainer::Flac => "flac",
            SoundContainer::Mp3 => "mp3",
        }
    }
}

/// What the convertible file of `report` and `facts` becomes, by the rules of
/// docs/design/server.md, "Converting". `jxl_lossless` is what [`jxl::lossless`] says of
/// a JPEG XL; for any other file it is not read.
pub fn conversion(
    report: &Report,
    facts: &Facts,
    jxl_lossless: Option<bool>,
) -> Option<Conversion> {
    let codec = report
        .streams()
        .iter()
        .find(|stream| stream.is_picture())
        .and_then(Stream::codec_name)
        .unwrap_or_default();
    let jxl_lossless = jxl_lossless != Some(false);
    match facts.kind? {
        Kind::Image => Some(match codec {
            // A HEIF or AVIF is stored with loss whatever its codec but raw video.
            _ if probe::by_brand(report).is_some() && codec != "rawvideo" => Conversion::Avif,
            "hevc" | "av1" | "jpeg2000" => Conversion::Avif,
            "jpegxl" if !jxl_lossless => Conversion::Avif,
            _ => Conversion::Png,
        }),
        Kind::Animation => Some(Conversion::AnimatedWebp {
            lossless: match codec {
                "jpegxl" | "jpegxl_anim" => jxl_lossless,
                "av1" | "hevc" => false,
                _ => true,
            },
        }),
        Kind::Video => video_plan(report).map(Conversion::Video),
        Kind::Audio => sound_plan(report).map(Conversion::Sound),
        Kind::Unknown => None,
    }
}

/// The sound codecs an MP4 of the set holds, copied into a video's conversion.
const VIDEO_SOUND_COPIED: [&str; 4] = ["aac", "mp3", "opus", "flac"];

/// The subtitle codecs that are text, made `mov_text`.
const TEXT_SUBTITLES: [&str; 6] = ["subrip", "ass", "ssa", "webvtt", "mov_text", "text"];

/// The sound codecs stored without loss, made FLAC; and any `pcm_*`.
const LOSSLESS_SOUND: [&str; 10] = [
    "alac",
    "wavpack",
    "ape",
    "tak",
    "tta",
    "shorten",
    "mlp",
    "truehd",
    "wmalossless",
    "mp4als",
];

/// Opus's bit rate for `channels` channels: 80 kbit/s a channel, at most 512; stereo
/// when the count is unknown.
pub fn opus_kbits(channels: Option<u32>) -> u32 {
    80u32.saturating_mul(channels.unwrap_or(2).max(1)).min(512)
}

/// Opus for a sound of `channels` channels: at [`opus_kbits`], in as many channels up to
/// eight, which is as many as libopus lays out; stereo when the count is unknown.
fn opus(channels: Option<u32>) -> Sound {
    Sound::Opus {
        kbits: opus_kbits(channels),
        channels: channels.unwrap_or(2).clamp(1, 8),
    }
}

/// The channel layout libopus takes for `channels` channels, by ffmpeg's name: any
/// other layout of that count (`5.1(side)`, as AC-3 has, `2.1`, `4.0`) fails its encode.
pub fn opus_layout(channels: u32) -> &'static str {
    match channels {
        0 | 1 => "mono",
        2 => "stereo",
        3 => "3.0",
        4 => "quad",
        5 => "5.0",
        6 => "5.1",
        7 => "6.1",
        _ => "7.1",
    }
}

/// ffmpeg's names of the colour primaries, transfers and matrices its encoder options
/// take; a picture stream's tag outside them, an RGB matrix (`gbr`) among them, is not
/// carried onto its AV1.
const PRIMARIES: [&str; 11] = [
    "bt709",
    "bt470m",
    "bt470bg",
    "smpte170m",
    "smpte240m",
    "film",
    "bt2020",
    "smpte428",
    "smpte431",
    "smpte432",
    "ebu3213",
];
const TRANSFERS: [&str; 16] = [
    "bt709",
    "gamma22",
    "gamma28",
    "smpte170m",
    "smpte240m",
    "linear",
    "log100",
    "log316",
    "iec61966-2-4",
    "bt1361e",
    "iec61966-2-1",
    "bt2020-10",
    "bt2020-12",
    "smpte2084",
    "smpte428",
    "arib-std-b67",
];
const MATRICES: [&str; 12] = [
    "bt709",
    "fcc",
    "bt470bg",
    "smpte170m",
    "smpte240m",
    "ycgco",
    "bt2020nc",
    "bt2020c",
    "smpte2085",
    "chroma-derived-nc",
    "chroma-derived-c",
    "ictcp",
];

/// The colour tags of `stream` an AV1 encode is given: its primaries, transfer, matrix
/// and range, each where ffmpeg's options name it. An RGB source (`gbr`) gives neither
/// its matrix nor its range, which describe RGB and not the YUV it becomes.
fn colour_tags(stream: &Stream) -> [Option<String>; 4] {
    let [primaries, transfer, matrix, range] = stream.colour();
    let rgb = matrix == Some("gbr");
    let named = |tag: Option<&str>, names: &[&str]| {
        tag.filter(|tag| names.contains(tag)).map(str::to_owned)
    };
    [
        named(primaries, &PRIMARIES),
        named(transfer, &TRANSFERS),
        named(matrix, &MATRICES),
        named(range.filter(|_| !rgb), &["tv", "pc"]),
    ]
}

fn video_plan(report: &Report) -> Option<VideoPlan> {
    let streams = report.streams();
    let (picture, stream) = streams
        .iter()
        .enumerate()
        .find(|(_, stream)| stream.is_picture())?;
    // MP4 holds no VP8: such a stream is encoded too.
    // AVI holds no presentation times: a copy of a picture with B-frames would show its
    // frames in the order they are decoded.
    let unordered = report.format_name() == Some("avi") && stream.has_b_frames();
    let copied = video_in_set(stream) && stream.codec_name() != Some("vp8") && !unordered;
    let encode = (!copied).then(|| Av1 {
        ten_bit: stream.pix_fmt().is_some_and(has_bit_depth),
        deinterlace: !progressive(stream),
        small: matches!(stream.size(), (Some(w), _) if w < 4)
            || matches!(stream.size(), (_, Some(h)) if h < 4),
        from_zero: unordered,
        colour: colour_tags(stream),
    });
    let sounds = streams
        .iter()
        .enumerate()
        .filter(|(_, stream)| stream.is_sound())
        .map(|(index, stream)| {
            let copied = stream
                .codec_name()
                .is_some_and(|codec| VIDEO_SOUND_COPIED.contains(&codec));
            let sound = if copied {
                Sound::Copy
            } else {
                opus(stream.channels())
            };
            (index, sound)
        })
        .collect();
    let subtitles = streams
        .iter()
        .enumerate()
        .filter(|(_, stream)| {
            stream.is_subtitle()
                && stream
                    .codec_name()
                    .is_some_and(|codec| TEXT_SUBTITLES.contains(&codec))
        })
        .map(|(index, _)| index)
        .collect();
    let hevc = stream.codec_name() == Some("hevc");
    Some(VideoPlan {
        picture,
        encode,
        hevc,
        sounds,
        subtitles,
    })
}

fn sound_plan(report: &Report) -> Option<SoundPlan> {
    let streams = report.streams();
    let (stream, sound) = streams
        .iter()
        .enumerate()
        .find(|(_, stream)| stream.is_sound())?;
    let codec = sound.codec_name().unwrap_or_default();
    let (sound, into) = match codec {
        "aac" => (Sound::Copy, SoundContainer::M4a),
        "opus" => (Sound::Copy, SoundContainer::OggOpus),
        "vorbis" => (Sound::Copy, SoundContainer::OggVorbis),
        // Encoded again, without loss: a copied stream carries no length into FLAC.
        "flac" => (Sound::Flac { dsd: false }, SoundContainer::Flac),
        "mp3" => (Sound::Copy, SoundContainer::Mp3),
        "dst" => (Sound::Flac { dsd: true }, SoundContainer::Flac),
        _ if codec.starts_with("dsd_") => (Sound::Flac { dsd: true }, SoundContainer::Flac),
        "dts"
            if sound
                .profile()
                .is_some_and(|profile| profile.starts_with("DTS-HD MA")) =>
        {
            (Sound::Flac { dsd: false }, SoundContainer::Flac)
        }
        _ if LOSSLESS_SOUND.contains(&codec) || codec.starts_with("pcm_") => {
            (Sound::Flac { dsd: false }, SoundContainer::Flac)
        }
        _ => (opus(sound.channels()), SoundContainer::OggOpus),
    };
    let covers = match into {
        SoundContainer::OggOpus | SoundContainer::OggVorbis => Vec::new(),
        _ => streams
            .iter()
            .enumerate()
            .filter(|(_, stream)| stream.is_video() && !stream.is_picture())
            .map(|(index, stream)| {
                let kept = matches!(stream.codec_name(), Some("png" | "mjpeg"));
                (index, !kept)
            })
            .collect(),
    };
    Some(SoundPlan {
        stream,
        sound,
        into,
        covers,
    })
}

/// The container a file is in, as far as the set tells them apart.
#[derive(Debug, PartialEq, Eq)]
enum Container<'a> {
    /// The MP4 family with any brand but MOV's, 3GP's and the pictures', or none.
    Mp4,
    /// The MP4 family as an AVIF picture (brand `avif`).
    Avif,
    /// WebM or Matroska, which `ffprobe` names alike.
    Matroska,
    /// MOV, 3GP and the MP4 family's other pictures: outside the set.
    Outside,
    /// Any other, by `ffprobe`'s format name.
    Named(&'a str),
}

fn container(report: &Report) -> Container<'_> {
    let format = report.format_name().unwrap_or_default();
    let has = |name: &str| format.split(',').any(|part| part == name);
    if has("mov") {
        return match report.major_brand() {
            Some("avif") => Container::Avif,
            Some(brand) if brand == "qt" || brand.starts_with("3g") => Container::Outside,
            _ if probe::by_brand(report).is_some() => Container::Outside,
            _ => Container::Mp4,
        };
    }
    if has("matroska") || has("webm") {
        return Container::Matroska;
    }
    Container::Named(format)
}

/// Whether a picture stream is one the set holds: its codec and profile, its pixel
/// format, and not interlaced.
fn video_in_set(stream: &Stream) -> bool {
    let codec = stream.codec_name().unwrap_or_default();
    let profile = stream.profile().unwrap_or_default();
    let codec_in_set = match codec {
        "h264" => matches!(
            profile,
            "Baseline" | "Constrained Baseline" | "Main" | "High"
        ),
        "hevc" => profile == "Main",
        "vp8" => true,
        "vp9" => profile == "Profile 0",
        "av1" => profile == "Main",
        _ => false,
    };
    let pixels_in_set = match stream.pix_fmt() {
        Some("yuv420p" | "yuvj420p") => true,
        Some("yuv420p10le") => codec == "av1",
        _ => false,
    };
    codec_in_set && pixels_in_set && progressive(stream)
}

/// Whether a picture stream is not interlaced: its `field_order` absent, `progressive`
/// or `unknown`.
fn progressive(stream: &Stream) -> bool {
    matches!(stream.field_order(), None | Some("progressive" | "unknown"))
}

/// Whether a pixel format's name ends in a bit depth (`yuv420p10le`), as one of more than
/// 8 bits a channel does; `yuv420p` and `gray` do not.
pub(crate) fn has_bit_depth(format: &str) -> bool {
    format
        .strip_suffix("le")
        .or_else(|| format.strip_suffix("be"))
        .is_some_and(|rest| rest.ends_with(|c: char| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use Judgement::{Convertible, InSet, Neither};

    const MP4: &str = "mov,mp4,m4a,3gp,3g2,mj2";
    const MKV: &str = "matroska,webm";

    fn report(value: Value) -> Report {
        serde_json::from_value(value).unwrap()
    }

    /// The judgement of a report, with the facts the probe reads from it.
    fn judged(value: Value) -> Judgement {
        let report = report(value);
        judge(&report, &probe::facts(&report))
    }

    fn picture(codec: &str, extra: Value) -> Value {
        let mut stream = json!({"codec_type": "video", "codec_name": codec, "width": 64,
                                "height": 48, "disposition": {"attached_pic": 0}});
        for (key, value) in extra.as_object().unwrap() {
            stream[key] = value.clone();
        }
        stream
    }

    fn sound(codec: &str) -> Value {
        json!({"codec_type": "audio", "codec_name": codec})
    }

    fn file(format: &str, brand: Option<&str>, streams: Vec<Value>) -> Value {
        let tags = match brand {
            Some(brand) => json!({"major_brand": brand}),
            None => json!({}),
        };
        json!({"streams": streams, "format": {"format_name": format, "tags": tags}})
    }

    fn video(codec: &str, profile: &str, pix_fmt: &str) -> Value {
        picture(
            codec,
            json!({"profile": profile, "pix_fmt": pix_fmt, "nb_frames": "30",
                   "field_order": "progressive"}),
        )
    }

    #[test]
    fn jpeg_png_a_still_webp_and_a_gif_of_one_frame_are_in_the_set() {
        let one = json!({"nb_frames": "1"});
        for (format, codec) in [
            ("jpeg_pipe", "mjpeg"),
            ("png_pipe", "png"),
            ("webp_pipe", "webp"),
            ("gif", "gif"),
        ] {
            assert_eq!(
                judged(file(format, None, vec![picture(codec, one.clone())])),
                InSet,
                "{format}"
            );
        }
    }

    #[test]
    fn an_avif_of_8_bits_a_channel_is_in_the_set_and_of_more_convertible() {
        for (pix_fmt, judgement) in [
            ("yuv420p", InSet),
            ("yuv444p", InSet),
            ("gray", InSet),
            ("rgb24", InSet),
            ("gbrp", InSet),
            ("gbrp10le", Convertible),
            ("yuv420p10le", Convertible),
            ("yuv444p12le", Convertible),
        ] {
            let avif = file(
                MP4,
                Some("avif"),
                vec![picture(
                    "av1",
                    json!({"pix_fmt": pix_fmt, "nb_frames": "1"}),
                )],
            );
            assert_eq!(judged(avif), judgement, "{pix_fmt}");
        }
    }

    #[test]
    fn other_still_pictures_are_convertible() {
        assert_eq!(
            judged(file("tiff_pipe", None, vec![picture("tiff", json!({}))])),
            Convertible
        );
        assert_eq!(
            judged(file("bmp_pipe", None, vec![picture("bmp", json!({}))])),
            Convertible
        );
        let heic = file(MP4, Some("heic"), vec![picture("hevc", json!({}))]);
        assert_eq!(judged(heic), Convertible);
    }

    #[test]
    fn a_gif_of_frames_and_an_animated_webp_are_in_the_set() {
        let gif = file("gif", None, vec![picture("gif", json!({"nb_frames": "3"}))]);
        assert_eq!(judged(gif), InSet);
        // ffprobe does not see a WebP's animation: the probe's facts say it.
        let webp = report(file("webp_pipe", None, vec![picture("webp", json!({}))]));
        let mut facts = probe::facts(&webp);
        facts.kind = Some(Kind::Animation);
        assert_eq!(judge(&webp, &facts), InSet);
        // From 9.0 on it does.
        let webp = file("webp_anim", None, vec![picture("webp_anim", json!({}))]);
        assert_eq!(judged(webp), InSet);
    }

    #[test]
    fn a_webp_named_webp_is_in_the_set_as_one_named_webp_pipe_is() {
        let one = json!({"nb_frames": "1"});
        let still = file("webp", None, vec![picture("webp", one)]);
        assert_eq!(judged(still), InSet);
        let animated = file(
            "webp",
            None,
            vec![picture("webp", json!({"nb_frames": "4"}))],
        );
        assert_eq!(judged(animated.clone()), InSet);
        let animated = report(animated);
        let mut facts = probe::facts(&animated);
        facts.kind = Some(Kind::Animation);
        assert_eq!(judge(&animated, &facts), InSet);
    }

    #[test]
    fn other_animations_are_convertible() {
        let apng = file("apng", None, vec![picture("apng", json!({}))]);
        assert_eq!(judged(apng), Convertible);
        let avis = file(MP4, Some("avis"), vec![picture("av1", json!({}))]);
        assert_eq!(judged(avis), Convertible);
    }

    #[test]
    fn mp3_m4a_ogg_flac_and_wav_of_pcm_are_in_the_set() {
        for (format, brand, codecs) in [
            ("mp3", None, vec!["mp3"]),
            (MP4, Some("M4A"), vec!["aac"]),
            (MP4, None, vec!["aac", "aac"]),
            ("ogg", None, vec!["opus"]),
            ("ogg", None, vec!["vorbis", "vorbis"]),
            ("flac", None, vec!["flac"]),
            ("wav", None, vec!["pcm_s16le"]),
            ("wav", None, vec!["pcm_s24le"]),
        ] {
            let streams = codecs.iter().map(|codec| sound(codec)).collect();
            assert_eq!(
                judged(file(format, brand, streams)),
                InSet,
                "{format} {codecs:?}"
            );
        }
    }

    #[test]
    fn other_sound_is_convertible() {
        for (format, brand, codecs) in [
            (MP4, Some("M4A"), vec!["alac"]),
            (MP4, Some("qt"), vec!["aac"]),
            ("aac", None, vec!["aac"]),
            ("ogg", None, vec!["flac"]),
            ("ogg", None, vec!["opus", "vorbis"]),
            (MKV, None, vec!["opus"]),
            ("wav", None, vec!["adpcm_ms"]),
            ("mp3", None, vec!["mp2"]),
            ("asf", None, vec!["wmav2"]),
        ] {
            let streams = codecs.iter().map(|codec| sound(codec)).collect();
            assert_eq!(
                judged(file(format, brand, streams)),
                Convertible,
                "{format} {brand:?} {codecs:?}"
            );
        }
    }

    #[test]
    fn each_video_codec_of_the_set_in_mp4_or_webm_or_matroska_is_in_it() {
        for (format, brand, codec, profile, pix_fmt) in [
            (MP4, Some("isom"), "h264", "Constrained Baseline", "yuv420p"),
            (MP4, Some("mp42"), "h264", "Baseline", "yuv420p"),
            (MP4, None, "h264", "Main", "yuvj420p"),
            (MKV, None, "h264", "High", "yuv420p"),
            (MP4, Some("isom"), "hevc", "Main", "yuv420p"),
            (MKV, None, "vp8", "", "yuv420p"),
            (MKV, None, "vp9", "Profile 0", "yuv420p"),
            (MP4, Some("isom"), "av1", "Main", "yuv420p"),
            (MKV, None, "av1", "Main", "yuv420p10le"),
        ] {
            let streams = vec![video(codec, profile, pix_fmt)];
            assert_eq!(
                judged(file(format, brand, streams)),
                InSet,
                "{codec} {profile} {pix_fmt}"
            );
        }
    }

    #[test]
    fn a_video_with_sound_of_the_set_is_in_it_and_with_other_sound_convertible() {
        for codec in ["aac", "mp3", "opus", "vorbis", "flac"] {
            let streams = vec![video("h264", "High", "yuv420p"), sound(codec), sound("aac")];
            assert_eq!(judged(file(MP4, None, streams)), InSet, "{codec}");
        }
        for codec in ["ac3", "pcm_s16le", "alac"] {
            let streams = vec![video("h264", "High", "yuv420p"), sound(codec)];
            assert_eq!(judged(file(MKV, None, streams)), Convertible, "{codec}");
        }
    }

    #[test]
    fn a_mov_and_a_3gp_are_convertible_by_their_brand() {
        for brand in ["qt", "3gp4", "3gp5", "3g2a"] {
            let streams = vec![video("h264", "High", "yuv420p")];
            assert_eq!(
                judged(file(MP4, Some(brand), streams)),
                Convertible,
                "{brand}"
            );
        }
    }

    #[test]
    fn a_video_in_another_container_is_convertible() {
        for format in ["avi", "mpegts", "ogg", "flv"] {
            let streams = vec![video("h264", "High", "yuv420p")];
            assert_eq!(judged(file(format, None, streams)), Convertible, "{format}");
        }
    }

    #[test]
    fn a_second_picture_stream_makes_a_video_convertible() {
        let streams = vec![
            video("h264", "High", "yuv420p"),
            video("h264", "High", "yuv420p"),
        ];
        assert_eq!(judged(file(MP4, None, streams)), Convertible);
    }

    #[test]
    fn an_interlaced_video_is_convertible() {
        for field_order in ["tt", "bb", "tb", "bt"] {
            let mut stream = video("h264", "High", "yuv420p");
            stream["field_order"] = json!(field_order);
            assert_eq!(
                judged(file(MP4, None, vec![stream])),
                Convertible,
                "{field_order}"
            );
        }
        for field_order in [Some("progressive"), Some("unknown"), None] {
            let mut stream = video("h264", "High", "yuv420p");
            stream["field_order"] = json!(field_order);
            assert_eq!(
                judged(file(MP4, None, vec![stream])),
                InSet,
                "{field_order:?}"
            );
        }
    }

    #[test]
    fn profiles_and_depths_outside_the_set_are_convertible() {
        for (codec, profile, pix_fmt) in [
            ("h264", "High 10", "yuv420p10le"),
            ("h264", "High 4:4:4 Predictive", "yuv444p"),
            ("h264", "High", "yuv422p"),
            ("hevc", "Main 10", "yuv420p10le"),
            ("vp9", "Profile 1", "yuv444p"),
            ("vp9", "Profile 2", "yuv420p10le"),
            ("av1", "Main", "yuv420p12le"),
            ("av1", "High", "yuv444p"),
            ("mpeg4", "Simple Profile", "yuv420p"),
        ] {
            let streams = vec![video(codec, profile, pix_fmt)];
            assert_eq!(
                judged(file(MKV, None, streams)),
                Convertible,
                "{codec} {profile} {pix_fmt}"
            );
        }
    }

    #[test]
    fn a_cover_a_subtitle_and_a_data_stream_decide_nothing() {
        let cover = picture("mjpeg", json!({"disposition": {"attached_pic": 1}}));
        let mp3 = file("mp3", None, vec![sound("mp3"), cover.clone()]);
        assert_eq!(judged(mp3), InSet);
        let streams = vec![
            video("h264", "High", "yuv420p"),
            sound("aac"),
            json!({"codec_type": "subtitle", "codec_name": "mov_text"}),
            json!({"codec_type": "data", "codec_name": "bin_data"}),
            cover,
        ];
        assert_eq!(judged(file(MP4, None, streams)), InSet);
    }

    /// What the convertible file of `value` becomes, its head `head`.
    fn converted(value: Value, head: &[u8]) -> Option<Conversion> {
        let report = report(value);
        let lossless = jxl::lossless(std::io::Cursor::new(head));
        conversion(&report, &probe::facts(&report), lossless)
    }

    /// A bare JPEG XL codestream, small, whose metadata is all default but `xyb_encoded`.
    fn jxl(xyb: bool) -> Vec<u8> {
        // small, 8 high, ratio 1; not all default, no extra fields; 8 bits; modular 16;
        // no extra channels; then xyb_encoded.
        let bits: u32 = 0b1 | 0b001 << 6 | 1 << 14 | u32::from(xyb) << 17;
        let mut head = b"\xff\x0a".to_vec();
        head.extend(bits.to_le_bytes());
        head
    }

    #[test]
    fn a_still_picture_stored_without_loss_becomes_png_and_another_avif() {
        let still = |format: &str, brand: Option<&str>, codec: &str| {
            file(
                format,
                brand,
                vec![picture(codec, json!({"nb_frames": "1"}))],
            )
        };
        assert_eq!(
            converted(still("tiff_pipe", None, "tiff"), b""),
            Some(Conversion::Png)
        );
        assert_eq!(
            converted(still("bmp_pipe", None, "bmp"), b""),
            Some(Conversion::Png)
        );
        assert_eq!(
            converted(still(MP4, Some("heic"), "hevc"), b""),
            Some(Conversion::Avif)
        );
        assert_eq!(
            converted(still(MP4, Some("avif"), "av1"), b""),
            Some(Conversion::Avif)
        );
        assert_eq!(
            converted(still("j2k_pipe", None, "jpeg2000"), b""),
            Some(Conversion::Avif)
        );
        let jpegxl = still("jpegxl_pipe", None, "jpegxl");
        assert_eq!(
            converted(jpegxl.clone(), &jxl(false)),
            Some(Conversion::Png)
        );
        assert_eq!(
            converted(jpegxl.clone(), &jxl(true)),
            Some(Conversion::Avif)
        );
        // Where the server cannot tell, a PNG.
        assert_eq!(converted(jpegxl, b"\xff\x0a"), Some(Conversion::Png));
    }

    #[test]
    fn an_animation_becomes_animated_webp_lossless_when_the_source_is() {
        let apng = file("apng", None, vec![picture("apng", json!({}))]);
        assert_eq!(
            converted(apng, b""),
            Some(Conversion::AnimatedWebp { lossless: true })
        );
        let avis = file(MP4, Some("avis"), vec![picture("av1", json!({}))]);
        assert_eq!(
            converted(avis, b""),
            Some(Conversion::AnimatedWebp { lossless: false })
        );
        let heif = file(MP4, Some("msf1"), vec![picture("hevc", json!({}))]);
        assert_eq!(
            converted(heif, b""),
            Some(Conversion::AnimatedWebp { lossless: false })
        );
    }

    #[test]
    fn a_heif_or_avif_still_is_avif_whatever_codec_it_holds_but_raw_video() {
        for brand in ["heic", "mif1", "avif", "avci", "vvic", "jpeg"] {
            for codec in ["h264", "vvc", "mjpeg", "hevc", "av1"] {
                let still = file(
                    MP4,
                    Some(brand),
                    vec![picture(codec, json!({"nb_frames": "1"}))],
                );
                assert_eq!(converted(still, b""), Some(Conversion::Avif), "{codec}");
            }
        }
        let raw = file(
            MP4,
            Some("mif1"),
            vec![picture("rawvideo", json!({"nb_frames": "1"}))],
        );
        assert_eq!(converted(raw, b""), Some(Conversion::Png));
    }

    #[test]
    fn a_videos_tiny_picture_is_enlarged_and_an_avi_copy_gets_its_times_made() {
        let mut tiny = video("ffv1", "", "yuv420p");
        tiny["width"] = json!(2);
        let plan = video_planned(MKV, None, vec![tiny]);
        assert!(plan.encode.unwrap().small);
        let plan = video_planned(MKV, None, vec![video("ffv1", "", "yuv420p")]);
        assert!(!plan.encode.unwrap().small);
    }

    #[test]
    fn an_avis_picture_with_b_frames_is_encoded_from_0_and_one_without_copied() {
        let mut h264 = video("h264", "High", "yuv420p");
        h264["has_b_frames"] = json!(2);
        assert!(
            video_planned("avi", None, vec![h264.clone()])
                .encode
                .unwrap()
                .from_zero
        );
        assert_eq!(video_planned(MKV, None, vec![h264.clone()]).encode, None);
        h264["has_b_frames"] = json!(0);
        assert_eq!(video_planned("avi", None, vec![h264]).encode, None);
        let mpeg4 = video("mpeg4", "Simple Profile", "yuv420p");
        let plan = video_planned("avi", None, vec![mpeg4]);
        assert!(!plan.encode.unwrap().from_zero);
    }

    fn channels(codec: &str, channels: u32) -> Value {
        json!({"codec_type": "audio", "codec_name": codec, "channels": channels})
    }

    fn subtitle(codec: &str) -> Value {
        json!({"codec_type": "subtitle", "codec_name": codec})
    }

    fn cover(codec: &str) -> Value {
        picture(codec, json!({"disposition": {"attached_pic": 1}}))
    }

    /// The plan of the video of `streams` in `format`.
    fn video_planned(format: &str, brand: Option<&str>, streams: Vec<Value>) -> VideoPlan {
        match converted(file(format, brand, streams), b"") {
            Some(Conversion::Video(plan)) => plan,
            other => panic!("{other:?}"),
        }
    }

    fn sound_planned(format: &str, brand: Option<&str>, streams: Vec<Value>) -> SoundPlan {
        match converted(file(format, brand, streams), b"") {
            Some(Conversion::Sound(plan)) => plan,
            other => panic!("{other:?}"),
        }
    }

    const NO_COLOUR: [Option<String>; 4] = [None, None, None, None];

    #[test]
    fn a_videos_picture_stream_in_the_set_is_copied_and_its_sound_of_the_set_too() {
        let plan = video_planned(
            MP4,
            Some("qt"),
            vec![video("h264", "High", "yuv420p"), sound("aac")],
        );
        assert_eq!(
            plan,
            VideoPlan {
                picture: 0,
                encode: None,
                hevc: false,
                sounds: vec![(1, Sound::Copy)],
                subtitles: vec![],
            }
        );
    }

    #[test]
    fn a_picture_stream_outside_the_set_becomes_av1_of_8_bits_or_10_by_its_source() {
        for (codec, profile, pix_fmt, ten_bit) in [
            ("mpeg4", "Simple Profile", "yuv420p", false),
            ("h264", "High 10", "yuv420p10le", true),
            ("h264", "High 4:2:2", "yuv422p", false),
            ("prores", "HQ", "yuv422p10le", true),
            // MP4 holds no VP8.
            ("vp8", "", "yuv420p", false),
        ] {
            let plan = video_planned("avi", None, vec![video(codec, profile, pix_fmt)]);
            assert_eq!(
                plan.encode,
                Some(Av1 {
                    ten_bit,
                    deinterlace: false,
                    small: false,
                    from_zero: false,
                    colour: NO_COLOUR,
                }),
                "{codec} {pix_fmt}"
            );
        }
    }

    #[test]
    fn an_interlaced_picture_stream_is_deinterlaced_and_encoded() {
        let mut stream = video("h264", "High", "yuv420p");
        stream["field_order"] = json!("tt");
        let plan = video_planned(MP4, None, vec![stream]);
        assert_eq!(
            plan.encode,
            Some(Av1 {
                ten_bit: false,
                deinterlace: true,
                small: false,
                from_zero: false,
                colour: NO_COLOUR,
            })
        );
    }

    #[test]
    fn an_encoded_picture_keeps_its_colour_tags_and_unknown_ones_are_left_out() {
        let mut hdr = video("hevc", "Main 10", "yuv420p10le");
        for (key, value) in [
            ("color_primaries", "bt2020"),
            ("color_transfer", "smpte2084"),
            ("color_space", "bt2020nc"),
            ("color_range", "tv"),
        ] {
            hdr[key] = json!(value);
        }
        let plan = video_planned(MKV, None, vec![hdr]);
        let tags = ["bt2020", "smpte2084", "bt2020nc", "tv"].map(|tag| Some(tag.to_owned()));
        assert_eq!(plan.encode.unwrap().colour, tags);
        let mut unknown = video("mpeg4", "Simple Profile", "yuv420p");
        unknown["color_primaries"] = json!("unknown");
        unknown["color_range"] = json!("tv");
        let plan = video_planned("avi", None, vec![unknown]);
        assert_eq!(
            plan.encode.unwrap().colour,
            [None, None, None, Some("tv".to_owned())]
        );
    }

    #[test]
    fn a_video_keeps_its_first_picture_stream_and_every_sound_stream() {
        let plan = video_planned(
            MKV,
            None,
            vec![
                cover("mjpeg"),
                video("h264", "High", "yuv420p"),
                sound("aac"),
                channels("ac3", 6),
                video("h264", "High", "yuv420p"),
                channels("vorbis", 2),
                channels("dts", 8),
                sound("mp3"),
                sound("opus"),
                sound("flac"),
                channels("pcm_s16le", 1),
            ],
        );
        assert_eq!(plan.picture, 1);
        assert_eq!(plan.encode, None);
        assert_eq!(
            plan.sounds,
            vec![
                (2, Sound::Copy),
                (
                    3,
                    Sound::Opus {
                        kbits: 480,
                        channels: 6
                    }
                ),
                // MP4 holds no Vorbis.
                (
                    5,
                    Sound::Opus {
                        kbits: 160,
                        channels: 2
                    }
                ),
                (
                    6,
                    Sound::Opus {
                        kbits: 512,
                        channels: 8
                    }
                ),
                (7, Sound::Copy),
                (8, Sound::Copy),
                (9, Sound::Copy),
                (
                    10,
                    Sound::Opus {
                        kbits: 80,
                        channels: 1
                    }
                ),
            ]
        );
    }

    #[test]
    fn a_videos_text_subtitles_are_kept_and_others_and_data_dropped() {
        let plan = video_planned(
            MKV,
            None,
            vec![
                video("h264", "High", "yuv420p"),
                subtitle("subrip"),
                subtitle("hdmv_pgs_subtitle"),
                subtitle("ass"),
                subtitle("dvd_subtitle"),
                subtitle("webvtt"),
                json!({"codec_type": "data", "codec_name": "bin_data"}),
                json!({"codec_type": "attachment", "codec_name": "ttf"}),
                subtitle("mov_text"),
            ],
        );
        assert_eq!(plan.subtitles, vec![1, 3, 5, 8]);
        assert!(plan.sounds.is_empty());
    }

    #[test]
    fn a_sound_in_the_wrong_container_is_repackaged() {
        for (format, brand, codec, into) in [
            ("aac", None, "aac", SoundContainer::M4a),
            (MP4, Some("qt"), "aac", SoundContainer::M4a),
            (MKV, None, "opus", SoundContainer::OggOpus),
            (MKV, None, "vorbis", SoundContainer::OggVorbis),
            (MKV, None, "mp3", SoundContainer::Mp3),
        ] {
            let plan = sound_planned(format, brand, vec![sound(codec)]);
            assert_eq!(
                plan,
                SoundPlan {
                    stream: 0,
                    sound: Sound::Copy,
                    into,
                    covers: vec![],
                },
                "{format} {codec}"
            );
        }
    }

    #[test]
    fn a_lossless_sound_becomes_flac() {
        for (format, codec) in [
            ("ogg", "flac"),
            (MKV, "flac"),
            (MP4, "alac"),
            ("wv", "wavpack"),
            ("ape", "ape"),
            ("tak", "tak"),
            ("tta", "tta"),
            ("shn", "shorten"),
            ("truehd", "truehd"),
            ("aiff", "pcm_s16be"),
            ("aiff", "pcm_s24be"),
            ("asf", "wmalossless"),
            (MP4, "mp4als"),
        ] {
            let plan = sound_planned(format, None, vec![sound(codec)]);
            assert_eq!(
                (plan.sound, plan.into),
                (Sound::Flac { dsd: false }, SoundContainer::Flac),
                "{codec}"
            );
        }
        for codec in [
            "dst",
            "dsd_lsbf",
            "dsd_msbf",
            "dsd_lsbf_planar",
            "dsd_msbf_planar",
        ] {
            let plan = sound_planned("dsf", None, vec![sound(codec)]);
            assert_eq!(
                (plan.sound, plan.into),
                (Sound::Flac { dsd: true }, SoundContainer::Flac),
                "{codec}"
            );
        }
        for (profile, flac) in [
            ("DTS-HD MA", true),
            ("DTS-HD MA + DTS:X", true),
            ("DTS-HD HRA", false),
            ("DTS", false),
        ] {
            let mut dts = sound("dts");
            dts["profile"] = json!(profile);
            let plan = sound_planned("dts", None, vec![dts]);
            assert_eq!(plan.sound == Sound::Flac { dsd: false }, flac, "{profile}");
        }
    }

    #[test]
    fn any_other_sound_becomes_opus_in_ogg_at_80_kbits_a_channel_up_to_512() {
        for (codec, count, kbits, kept) in [
            ("wmav2", Some(2), 160, 2),
            ("ac3", Some(6), 480, 6),
            ("dts", Some(8), 512, 8),
            ("mp2", Some(1), 80, 1),
            ("adpcm_ms", None, 160, 2),
            // Past eight, mixed down to eight.
            ("eac3", Some(12), 512, 8),
        ] {
            let stream = match count {
                Some(count) => channels(codec, count),
                None => sound(codec),
            };
            let plan = sound_planned("asf", None, vec![stream]);
            assert_eq!(
                (plan.sound, plan.into),
                (
                    Sound::Opus {
                        kbits,
                        channels: kept
                    },
                    SoundContainer::OggOpus
                ),
                "{codec}"
            );
        }
    }

    #[test]
    fn opus_takes_one_layout_for_each_channel_count() {
        let layouts: Vec<_> = (1..=9).map(opus_layout).collect();
        assert_eq!(
            layouts,
            [
                "mono", "stereo", "3.0", "quad", "5.0", "5.1", "6.1", "7.1", "7.1"
            ]
        );
    }

    #[test]
    fn an_rgb_sources_matrix_and_range_and_tags_ffmpeg_does_not_name_are_left_out() {
        let tagged = |tags: [&str; 4]| {
            let mut stream = video("h264", "High 4:4:4 Predictive", "gbrp");
            for (key, value) in [
                "color_primaries",
                "color_transfer",
                "color_space",
                "color_range",
            ]
            .iter()
            .zip(tags)
            {
                stream[key] = json!(value);
            }
            video_planned(MKV, None, vec![stream])
                .encode
                .unwrap()
                .colour
        };
        let owned = |tags: [Option<&str>; 4]| tags.map(|tag| tag.map(str::to_owned));
        assert_eq!(
            tagged(["bt709", "bt709", "gbr", "pc"]),
            owned([Some("bt709"), Some("bt709"), None, None])
        );
        assert_eq!(
            tagged(["reserved", "reserved", "reserved", "tv"]),
            owned([None, None, None, Some("tv")])
        );
        assert_eq!(
            tagged(["bt2020", "arib-std-b67", "bt2020nc", "unspecified"]),
            owned([Some("bt2020"), Some("arib-std-b67"), Some("bt2020nc"), None])
        );
    }

    #[test]
    fn a_sounds_first_stream_alone_is_kept() {
        let plan = sound_planned("asf", None, vec![sound("wmav2"), sound("aac")]);
        assert_eq!(plan.stream, 0);
        let plan = sound_planned(MP4, Some("M4A"), vec![cover("png"), sound("alac")]);
        assert_eq!(plan.stream, 1);
    }

    #[test]
    fn cover_art_goes_into_flac_m4a_and_mp3_png_and_jpeg_copied_and_not_into_ogg() {
        let plan = sound_planned(
            MP4,
            Some("M4A"),
            vec![sound("alac"), cover("png"), cover("mjpeg"), cover("bmp")],
        );
        assert_eq!(plan.covers, vec![(1, false), (2, false), (3, true)]);
        let plan = sound_planned("aac", None, vec![sound("aac"), cover("mjpeg")]);
        assert_eq!(plan.covers, vec![(1, false)]);
        let plan = sound_planned(MKV, None, vec![sound("mp3"), cover("webp")]);
        assert_eq!(plan.covers, vec![(1, true)]);
        let plan = sound_planned(MP4, None, vec![sound("ac3"), cover("png")]);
        assert_eq!(plan.into, SoundContainer::OggOpus);
        assert!(plan.covers.is_empty());
        let plan = sound_planned(MKV, None, vec![sound("vorbis"), cover("png")]);
        assert!(plan.covers.is_empty());
    }

    #[test]
    fn each_sound_container_names_its_muxer_media_type_and_extension() {
        for (into, muxer, media_type, extension) in [
            (SoundContainer::M4a, "ipod", "audio/mp4", "m4a"),
            (SoundContainer::OggOpus, "ogg", "audio/ogg", "opus"),
            (SoundContainer::OggVorbis, "ogg", "audio/ogg", "ogg"),
            (SoundContainer::Flac, "flac", "audio/flac", "flac"),
            (SoundContainer::Mp3, "mp3", "audio/mpeg", "mp3"),
        ] {
            assert_eq!(
                (into.muxer(), into.media_type(), into.extension()),
                (muxer, media_type, extension)
            );
        }
    }

    #[test]
    fn an_svg_is_neither() {
        let svg = file("svg_pipe", None, vec![picture("svg", json!({}))]);
        assert_eq!(judged(svg), Neither);
    }

    #[test]
    fn a_report_with_no_stream_that_counts_is_neither() {
        assert_eq!(judged(json!({})), Neither);
        let subtitles = file(
            "srt",
            None,
            vec![json!({"codec_type": "subtitle", "codec_name": "subrip"})],
        );
        assert_eq!(judged(subtitles), Neither);
        let cover = picture("mjpeg", json!({"disposition": {"attached_pic": 1}}));
        assert_eq!(judged(file(MP4, None, vec![cover])), Neither);
    }
}
