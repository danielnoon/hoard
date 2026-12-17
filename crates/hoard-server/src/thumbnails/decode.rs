//! The source of a thumbnail: a picture file `image` decodes, else the first frame
//! ffmpeg finds (a video's poster frame, an audio file's cover art, a picture `image`
//! cannot read such as AVIF) (docs/design/server.md#derivatives).

use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::jobs::Failure;

/// The program that decodes what `image` cannot, found on the `PATH`.
pub const FFMPEG: &str = "ffmpeg";

/// How long one `ffmpeg` may run before it is killed and tried again later.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The most of a frame's PNG that is read.
const MAX_FRAME_BYTES: u64 = 64 * 1024 * 1024;

/// The longest edge `ffmpeg` hands over: bounds the memory of what follows.
const MAX_EDGE: u32 = 1024;

/// ffmpeg's filter: square the pixels (an anamorphic video's stored shape is not its
/// shown one), cut to 2:1 from the middle when longer, then scale down to at most
/// [`MAX_EDGE`]. Cutting before scaling keeps the thumbnail's detail.
fn video_filter() -> String {
    format!(
        "scale=iw*sar:ih,setsar=1,crop='min(iw,2*ih)':'min(ih,2*iw)',\
         scale='min({MAX_EDGE},iw)':'min({MAX_EDGE},ih)':force_original_aspect_ratio=decrease"
    )
}

/// Whether the file is an AVIF whose picture has its alpha plane as a second video
/// stream. Any failure to find out is no alpha: the picture then has none.
async fn has_alpha_stream(path: &Path) -> bool {
    use tokio::io::AsyncReadExt as _;
    let mut head = Vec::new();
    let Ok(file) = tokio::fs::File::open(path).await else {
        return false;
    };
    if file.take(512).read_to_end(&mut head).await.is_err() || !is_avif(&head) {
        return false;
    }
    let Ok(Some(report)) = crate::probe::ffprobe(path).await else {
        return false;
    };
    report.has_alpha_stream()
}

/// Whether `head`, a file's first bytes, is an ISO BMFF `ftyp` box with `avif` or `avis`
/// as its major or one of its compatible brands.
fn is_avif(head: &[u8]) -> bool {
    if head.len() < 16 || &head[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
    // Size 1: a 64-bit size follows the type. Size 0: the box runs to the end of the file.
    let (brands_at, end) = match size {
        0 => (8, head.len()),
        1 => match head.get(8..16) {
            Some(large) => {
                let large = u64::from_be_bytes(large.try_into().expect("8 bytes"));
                (16, usize::try_from(large).unwrap_or(usize::MAX))
            }
            None => return false,
        },
        size => (8, size as usize),
    };
    let end = end.min(head.len());
    // The major brand, then the 4 bytes of the minor version, then the compatible ones.
    let Some(boxed) = head.get(brands_at..end) else {
        return false;
    };
    let brand = |brand: &[u8]| brand == b"avif" || brand == b"avis";
    boxed.len() >= 8
        && (brand(&boxed[..4])
            || boxed[8..]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|chunk| brand(chunk)))
}

/// The graph that puts an AVIF's alpha plane (its second video stream) back on its picture,
/// before [`video_filter`].
const ALPHA_GRAPH: &str = "[0:v:0][0:v:1]alphamerge";

/// The picture of the file at `path`, oriented; `None` when it has none. `ffmpeg` is the
/// program to run when `image` cannot read the file.
pub async fn decode(path: &Path, ffmpeg: &str) -> Result<Option<DynamicImage>, Failure> {
    decode_with(path, ffmpeg, ALPHA_GRAPH).await
}

/// [`decode`], with `alpha_graph` as the filter graph that merges an AVIF's alpha plane.
async fn decode_with(
    path: &Path,
    ffmpeg: &str,
    alpha_graph: &str,
) -> Result<Option<DynamicImage>, Failure> {
    let owned = path.to_owned();
    let read = tokio::task::spawn_blocking(move || read_picture(&owned))
        .await
        .expect("decoding a picture does not panic");
    if let Some(picture) = read {
        return Ok(Some(picture));
    }
    // At 1 s, which skips a title card; a shorter video has no frame there, and a cover
    // art has none after any seek at all: the second try is the first frame, with no seek.
    // With the alpha plane first; when that gives no frame, the picture alone.
    let alpha = has_alpha_stream(path).await.then_some(alpha_graph);
    for graph in alpha.into_iter().map(Some).chain([None]) {
        for at in [Some("1"), None] {
            let Some(png) = frame(ffmpeg, path, at, graph).await? else {
                continue;
            };
            let decoded = tokio::task::spawn_blocking(move || {
                image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()
            })
            .await
            .expect("decoding a picture does not panic");
            return Ok(decoded);
        }
    }
    Ok(None)
}

/// Decodes with `image`, its orientation applied; `None` when it cannot: a format it does
/// not read, a file it fails on (a panic inside a decoder included), a picture too big for
/// `image`'s default allocation limit, or one with no pixels.
fn read_picture(path: &Path) -> Option<DynamicImage> {
    std::panic::catch_unwind(|| read_picture_unguarded(path))
        .ok()
        .flatten()
}

fn read_picture_unguarded(path: &Path) -> Option<DynamicImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    // `image` does not reserve the output's bytes against its limit when asked to decode
    // this way, so a header that claims 65535 by 65535 pixels would allocate gigabytes.
    Limits::default().reserve(decoder.total_bytes()).ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if picture.width() == 0 || picture.height() == 0 {
        return None;
    }
    picture.apply_orientation(orientation);
    Some(picture)
}

/// The PNG of the first video frame at or after `at` seconds, or the first frame without
/// a seek; `None` when `ffmpeg` found none.
async fn frame(
    ffmpeg: &str,
    path: &Path,
    at: Option<&str>,
    alpha_graph: Option<&str>,
) -> Result<Option<Vec<u8>>, Failure> {
    let filter = video_filter();
    let mut command = Command::new(ffmpeg);
    command
        .args(["-v", "error"])
        .args(at.map(|at| ["-ss", at]).into_iter().flatten())
        .arg("-i")
        .arg(path);
    if let Some(graph) = alpha_graph {
        // The alpha plane is the file's second video stream: put it back on the picture.
        command.args(["-filter_complex", &format!("{graph},{filter},format=rgba")]);
    } else {
        command.args(["-map", "0:v:0", "-vf", &filter]);
    }
    let mut child = match command
        .args(["-frames:v", "1"])
        .args(["-f", "image2pipe", "-c:v", "png", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(Failure::permanent("ffmpeg is not installed"));
        }
        Err(error) => return Err(Failure::retry(format!("could not run ffmpeg: {error}"))),
    };
    let mut stdout = child
        .stdout
        .take()
        .expect("stdout was piped")
        .take(MAX_FRAME_BYTES);
    let mut png = Vec::new();
    let run = async {
        stdout.read_to_end(&mut png).await?;
        child.wait().await
    };
    match tokio::time::timeout(TIMEOUT, run).await {
        Err(_) => Err(Failure::retry("ffmpeg took too long")),
        Ok(Err(error)) => Err(Failure::retry(format!("could not run ffmpeg: {error}"))),
        Ok(Ok(status)) if status.success() && !png.is_empty() => Ok(Some(png)),
        Ok(Ok(_)) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[tokio::test]
    async fn a_missing_ffmpeg_fails_the_job_for_good_when_the_file_needs_it() {
        let scratch = Scratch::new();
        let path = scratch.path().join("noise");
        std::fs::write(&path, [7u8; 100]).unwrap();
        let failure = decode(&path, "hoard-no-such-program").await.unwrap_err();
        assert!(failure.is_permanent());
        assert!(failure.to_string().contains("ffmpeg is not installed"));
    }

    /// Runs `ffmpeg` to make a file in `dir`.
    fn make(dir: &Scratch, name: &str, args: &[&str]) -> std::path::PathBuf {
        let path = dir.path().join(name);
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y"])
            .args(args)
            .arg(&path)
            .status()
            .expect("ffmpeg is installed: these tests need it");
        assert!(status.success());
        path
    }

    /// A BMP whose header claims `width` by `height` pixels and holds none.
    fn bmp_claiming(width: u32, height: u32) -> Vec<u8> {
        let mut bmp = b"BM".to_vec();
        bmp.extend(54u32.to_le_bytes());
        bmp.extend([0; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(width.to_le_bytes());
        bmp.extend(height.to_le_bytes());
        bmp.extend(1u16.to_le_bytes());
        bmp.extend(24u16.to_le_bytes());
        bmp.extend([0; 24]);
        bmp
    }

    #[tokio::test]
    async fn a_picture_too_big_for_the_limit_goes_to_ffmpeg_without_being_allocated() {
        let scratch = Scratch::new();
        let path = scratch.path().join("huge.bmp");
        // 30000 by 30000 by 3 bytes is 2.7 GB.
        std::fs::write(&path, bmp_claiming(30000, 30000)).unwrap();
        assert!(read_picture(&path).is_none());
        let failure = decode(&path, "hoard-no-such-program").await.unwrap_err();
        assert!(failure.to_string().contains("ffmpeg is not installed"));
    }

    #[tokio::test]
    async fn a_picture_with_no_pixels_is_not_a_picture_for_image() {
        let scratch = Scratch::new();
        // A GIF whose logical screen is 0 by 0, and a BMP of 0 by 0.
        let mut gif = b"GIF89a".to_vec();
        gif.extend([0, 0, 0, 0, 0, 0, 0, 0x3B]);
        for (name, bytes) in [("zero.gif", gif), ("zero.bmp", bmp_claiming(0, 0))] {
            let path = scratch.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(read_picture(&path).is_none(), "{name}");
        }
    }

    #[tokio::test]
    async fn a_long_picture_is_cut_to_two_to_one_before_it_is_scaled_down() {
        let scratch = Scratch::new();
        let path = make(
            &scratch,
            "long.avif",
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=4000x500:rate=1:duration=1",
                "-frames:v",
                "1",
            ],
        );
        let picture = decode(&path, FFMPEG).await.unwrap().unwrap();
        // Cut to 1000 by 500 first; scaled first it would be 1024 by 128.
        assert_eq!((picture.width(), picture.height()), (1000, 500));
    }

    #[tokio::test]
    async fn a_video_with_non_square_pixels_is_shown_in_its_shape() {
        let scratch = Scratch::new();
        let path = make(
            &scratch,
            "wide.mp4",
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=720x480:rate=5:duration=2",
                "-vf",
                "setsar=32/27",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ],
        );
        let picture = decode(&path, FFMPEG).await.unwrap().unwrap();
        // 16:9, not the stored 3:2.
        let ratio = f64::from(picture.width()) / f64::from(picture.height());
        assert!((ratio - 16.0 / 9.0).abs() < 0.02, "{ratio}");
    }

    /// An AVIF that ffmpeg makes from an RGBA PNG whose left half is opaque and whose
    /// right half is half transparent, with an alpha stream or without one.
    fn avif(scratch: &Scratch, with_alpha: bool) -> std::path::PathBuf {
        let png = scratch.path().join("rgba.png");
        let mut rgba = image::RgbaImage::from_pixel(64, 32, image::Rgba([200, 40, 40, 255]));
        for (x, _, pixel) in rgba.enumerate_pixels_mut() {
            if x >= 32 {
                pixel.0[3] = 128;
            }
        }
        rgba.save(&png).unwrap();
        let png = png.to_str().unwrap();
        let graph = if with_alpha {
            "[0:v]format=rgba,split[c][a];[c]format=yuv420p[cy];\
             [a]alphaextract,format=gray,setparams=colorspace=bt709[al]"
        } else {
            "[0:v]format=yuv420p[cy]"
        };
        let mut args = vec!["-i", png, "-filter_complex", graph, "-map", "[cy]"];
        if with_alpha {
            args.extend(["-map", "[al]"]);
        }
        args.extend(["-c:v", "libaom-av1", "-still-picture", "1"]);
        make(scratch, "out.avif", &args)
    }

    #[tokio::test]
    async fn an_avif_with_an_alpha_plane_keeps_its_transparency() {
        let scratch = Scratch::new();
        let path = avif(&scratch, true);
        let picture = decode(&path, FFMPEG).await.unwrap().unwrap();
        assert!(picture.color().has_alpha());
        let rgba = picture.to_rgba8();
        let opaque = rgba.get_pixel(8, 16).0[3];
        let half = rgba.get_pixel(56, 16).0[3];
        assert!(opaque >= 250, "{opaque}");
        assert!((112..=144).contains(&half), "{half}");
    }

    #[tokio::test]
    async fn an_avif_without_an_alpha_plane_still_makes_its_picture() {
        let scratch = Scratch::new();
        let path = avif(&scratch, false);
        let picture = decode(&path, FFMPEG).await.unwrap().unwrap();
        assert_eq!((picture.width(), picture.height()), (64, 32));
        assert!(!picture.color().has_alpha());
    }

    #[tokio::test]
    async fn an_alpha_graph_that_fails_falls_back_to_the_picture_alone() {
        let scratch = Scratch::new();
        let path = avif(&scratch, true);
        // There is no sixth stream to merge.
        let picture = decode_with(&path, FFMPEG, "[0:v:0][0:v:5]alphamerge")
            .await
            .unwrap()
            .unwrap();
        assert_eq!((picture.width(), picture.height()), (64, 32));
    }

    #[test]
    fn an_avif_is_known_by_the_brands_of_its_ftyp_box() {
        let ftyp = |major: &[u8; 4], compatible: &[&[u8; 4]]| {
            let mut bytes = u32::try_from(16 + 4 * compatible.len())
                .unwrap()
                .to_be_bytes()
                .to_vec();
            bytes.extend(b"ftyp");
            bytes.extend(major);
            bytes.extend([0; 4]);
            compatible.iter().for_each(|brand| bytes.extend(*brand));
            bytes
        };
        assert!(is_avif(&ftyp(b"avif", &[])));
        assert!(is_avif(&ftyp(b"avis", &[b"mif1"])));
        assert!(is_avif(&ftyp(b"mif1", &[b"miaf", b"avif"])));
        assert!(!is_avif(&ftyp(b"isom", &[b"mp41"])));
        assert!(!is_avif(b"\x89PNG\r\n\x1a\n and then some more"));
        assert!(!is_avif(&[]));
        // Size 1: a 64-bit size, then the brands.
        let large = |major: &[u8; 4], compatible: &[u8; 4]| {
            let mut bytes = 1u32.to_be_bytes().to_vec();
            bytes.extend(b"ftyp");
            bytes.extend(32u64.to_be_bytes());
            bytes.extend(major);
            bytes.extend([0; 4]);
            bytes.extend(compatible);
            bytes.extend(b"junk");
            bytes
        };
        assert!(is_avif(&large(b"avif", b"mif1")));
        assert!(is_avif(&large(b"mif1", b"avis")));
        assert!(!is_avif(&large(b"mif1", b"isom")));
        // Size 0: to the end of the file.
        let mut open = 0u32.to_be_bytes().to_vec();
        open.extend(b"ftypmif1\0\0\0\0miafavif");
        assert!(is_avif(&open));
        open.truncate(16);
        assert!(!is_avif(&open));
    }

    #[tokio::test]
    async fn a_picture_image_decodes_needs_no_ffmpeg() {
        let scratch = Scratch::new();
        let path = scratch.path().join("a.png");
        image::RgbImage::new(4, 3).save(&path).unwrap();
        let picture = decode(&path, "hoard-no-such-program")
            .await
            .unwrap()
            .unwrap();
        assert_eq!((picture.width(), picture.height()), (4, 3));
    }
}
