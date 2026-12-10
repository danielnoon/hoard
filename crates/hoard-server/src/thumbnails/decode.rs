//! The source of a thumbnail: a picture file `image` decodes, else the first frame
//! ffmpeg finds (a video's poster frame, an audio file's cover art, a picture `image`
//! cannot read such as AVIF) (docs/design/server.md#derivatives).

use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use image::{DynamicImage, ImageDecoder, ImageReader};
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

/// The picture of the file at `path`, oriented; `None` when it has none. `ffmpeg` is the
/// program to run when `image` cannot read the file.
pub async fn decode(path: &Path, ffmpeg: &str) -> Result<Option<DynamicImage>, Failure> {
    let owned = path.to_owned();
    let read = tokio::task::spawn_blocking(move || read_picture(&owned))
        .await
        .expect("decoding a picture does not panic");
    if let Some(picture) = read {
        return Ok(Some(picture));
    }
    // At 1 s, which skips a title card; a shorter video has no frame there, and a cover
    // art has none after any seek at all: the second try is the first frame, with no seek.
    for at in [Some("1"), None] {
        let Some(png) = frame(ffmpeg, path, at).await? else {
            continue;
        };
        let decoded = tokio::task::spawn_blocking(move || {
            image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()
        })
        .await
        .expect("decoding a picture does not panic");
        return Ok(decoded);
    }
    Ok(None)
}

/// Decodes with `image`, its orientation applied; `None` when it cannot.
fn read_picture(path: &Path) -> Option<DynamicImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    Some(picture)
}

/// The PNG of the first video frame at or after `at` seconds, or the first frame without
/// a seek; `None` when `ffmpeg` found none.
async fn frame(ffmpeg: &str, path: &Path, at: Option<&str>) -> Result<Option<Vec<u8>>, Failure> {
    let scale = format!(
        "scale='min({MAX_EDGE},iw)':'min({MAX_EDGE},ih)':force_original_aspect_ratio=decrease"
    );
    let mut child = match Command::new(ffmpeg)
        .args(["-v", "error"])
        .args(at.map(|at| ["-ss", at]).into_iter().flatten())
        .arg("-i")
        .arg(path)
        .args(["-map", "0:v:0", "-frames:v", "1", "-vf", &scale])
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
