//! The picture's file: fetched with the app's HTTP client over the library's socket and
//! decoded off the main thread (docs/design/gnome.md, Images).

use std::future::Future;

use gtk::{gdk, gio, glib};
use hoard_core::http::{HttpError, HttpResponse};
use hoard_core::runtime::TaskFailed;

use super::animation::{Frame, Glycin};
use super::shown::FileFailure;

/// What came of fetching and decoding a file.
#[derive(Clone, Debug)]
pub enum Answer {
    Decoded(gdk::Texture),
    /// An animation's first frame, and where the others come from.
    Animated {
        first: Frame<gdk::Texture>,
        frames: Glycin,
    },
    /// The bytes came and would not decode.
    CouldNotDecode,
    /// The file did not come: no answer, an error status or a timeout.
    CouldNotFetch(FileFailure),
}

/// Waits for `fetched`, then decodes the body. `animate` opens it as an animation: where
/// it gives nothing, and for what is no animation, the body is decoded as a still picture.
/// The caller drops the answer of an item no longer shown, and dropping this future
/// cancels the fetch.
pub async fn load(
    fetched: impl Future<Output = Result<Result<HttpResponse, HttpError>, TaskFailed>>,
    animate: impl AsyncFnOnce(&glib::Bytes) -> Option<(Frame<gdk::Texture>, Glycin)>,
) -> Answer {
    match fetched.await {
        Ok(Ok(response)) if response.head.status == 200 => {
            let bytes = glib::Bytes::from_owned(response.body);
            match animate(&bytes).await {
                Some((first, frames)) => Answer::Animated { first, frames },
                None => decode(bytes).await,
            }
        }
        Ok(Ok(response)) => {
            Answer::CouldNotFetch(FileFailure::of_status(response.head.status))
        }
        Ok(Err(error)) => Answer::CouldNotFetch(FileFailure::of_error(&error)),
        Err(_) => Answer::CouldNotFetch(FileFailure::Other),
    }
}

/// `bytes` as a texture, decoded on a worker thread: GNOME 51's gdk-pixbuf hands AVIF
/// and the like to glycin's sandboxed loaders. An animation gives its first frame.
async fn decode(bytes: glib::Bytes) -> Answer {
    match gio::spawn_blocking(move || gdk::Texture::from_bytes(&bytes)).await {
        Ok(Ok(texture)) => Answer::Decoded(texture),
        Ok(Err(error)) => {
            eprintln!("hoard-gnome: a picture could not be decoded: {error}");
            Answer::CouldNotDecode
        }
        Err(_) => Answer::CouldNotDecode,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::prelude::*;
    use hoard_core::http::{HttpHeader, HttpResponseHead};

    /// A 1 × 1 PNG.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn response(status: u16, body: &[u8]) -> Result<Result<HttpResponse, HttpError>, TaskFailed> {
        Ok(Ok(HttpResponse {
            head: HttpResponseHead {
                status,
                headers: Vec::<HttpHeader>::new(),
            },
            body: body.to_vec(),
        }))
    }

    fn run(answer: Result<Result<HttpResponse, HttpError>, TaskFailed>) -> Answer {
        glib::MainContext::new().block_on(load(async { answer }, async |_| None))
    }

    #[test]
    fn a_picture_decodes_to_a_texture() {
        match run(response(200, PNG)) {
            Answer::Decoded(texture) => assert_eq!((texture.width(), texture.height()), (1, 1)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn bytes_that_are_no_picture_could_not_decode() {
        assert!(matches!(
            run(response(200, b"not a picture")),
            Answer::CouldNotDecode
        ));
    }

    /// An animation whose frames cannot be had.
    #[test]
    fn without_frames_it_is_decoded_as_a_still_picture() {
        let run = |body: &[u8]| {
            let mut asked = false;
            let answer = glib::MainContext::new().block_on(load(
                async { response(200, body) },
                async |_| {
                    asked = true;
                    None
                },
            ));
            assert!(asked);
            answer
        };
        assert!(matches!(run(PNG), Answer::Decoded(_)));
        assert!(matches!(run(b"not a picture"), Answer::CouldNotDecode));
    }

    #[test]
    fn an_error_status_or_a_failure_could_not_be_fetched() {
        for (status, failure) in [
            (401, FileFailure::DeviceRevoked),
            (403, FileFailure::NotAllowed),
            (404, FileFailure::Other),
            (500, FileFailure::Other),
        ] {
            match run(response(status, PNG)) {
                Answer::CouldNotFetch(why) => assert_eq!(why, failure, "{status}"),
                other => panic!("{other:?}"),
            }
        }
        assert!(matches!(
            run(Ok(Err(HttpError::Connect {
                detail: String::new()
            }))),
            Answer::CouldNotFetch(FileFailure::NoAnswer)
        ));
    }
}
