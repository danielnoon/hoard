//! The set of formats Hoard shows, and the judgement of a file against it
//! (docs/design/server.md, "The set"; decision 0071).
//!
//! [`judge`] reads what `ffprobe` reported of a file, with the probe's facts, and answers
//! whether the file is in the set, convertible into it, or neither; [`conversion`], what
//! a convertible picture or animation becomes (docs/design/server.md, "Converting").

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
        Kind::Animation => matches!(container, Container::Named("gif" | "webp_pipe" | "webp")),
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

/// What a convertible picture or animation becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// A still picture stored without loss, or one the server cannot tell.
    Png,
    /// Any other still picture.
    Avif,
    /// An animation, lossless when the source is.
    AnimatedWebp { lossless: bool },
}

/// What the convertible file of `report` and `facts`, whose first bytes are `head`,
/// becomes; `None` for a video or a sound, which this does not convert.
pub fn conversion(report: &Report, facts: &Facts, head: &[u8]) -> Option<Conversion> {
    let codec = report
        .streams()
        .iter()
        .find(|stream| stream.is_picture())
        .and_then(Stream::codec_name)
        .unwrap_or_default();
    let jxl_lossless = || jxl::lossless(head) != Some(false);
    match facts.kind? {
        Kind::Image => Some(match codec {
            "hevc" | "av1" | "jpeg2000" => Conversion::Avif,
            "jpegxl" if !jxl_lossless() => Conversion::Avif,
            _ => Conversion::Png,
        }),
        Kind::Animation => Some(Conversion::AnimatedWebp {
            lossless: match codec {
                "jpegxl" | "jpegxl_anim" => jxl_lossless(),
                "av1" | "hevc" => false,
                _ => true,
            },
        }),
        Kind::Video | Kind::Audio | Kind::Unknown => None,
    }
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
    let progressive = matches!(stream.field_order(), None | Some("progressive" | "unknown"));
    codec_in_set && pixels_in_set && progressive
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
        conversion(&report, &probe::facts(&report), head)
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
    fn a_video_and_a_sound_are_not_converted_here() {
        let mov = file(MP4, Some("qt"), vec![video("h264", "High", "yuv420p")]);
        assert_eq!(converted(mov, b""), None);
        assert_eq!(
            converted(file("asf", None, vec![sound("wmav2")]), b""),
            None
        );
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
