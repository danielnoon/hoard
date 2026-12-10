//! One event stream per library and device, shared by the grids that watch it
//! (docs/design/core.md, "Listeners").

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use super::{EventStream, Subscription};
use crate::api::ApiClient;
use crate::runtime::Core;

/// A library and the device it is used as.
pub(crate) type Key = (String, i64);

/// The live streams, by library and device. A stream is held weakly: it closes when the
/// last of its subscribers drops the `Arc` it was given.
#[derive(Default)]
pub(crate) struct Streams {
    live: Mutex<HashMap<Key, Weak<EventStream>>>,
}

impl Streams {
    /// A subscription to the live stream for `key`, or to a new one made with `client`.
    /// The caller keeps the `Arc` for as long as it subscribes.
    pub(crate) fn subscribe(
        &self,
        core: &Core,
        key: Key,
        client: ApiClient,
    ) -> (Arc<EventStream>, Subscription) {
        let mut live = self.live.lock().expect("streams lock");
        live.retain(|_, stream| stream.strong_count() > 0);
        let stream = match live.get(&key).and_then(Weak::upgrade) {
            Some(stream) => stream,
            None => {
                let stream = Arc::new(EventStream::start(core, client));
                live.insert(key, Arc::downgrade(&stream));
                stream
            }
        };
        let subscription = stream.subscribe();
        (stream, subscription)
    }

    /// How many streams are live.
    #[cfg(test)]
    fn count(&self) -> usize {
        self.live
            .lock()
            .expect("streams lock")
            .values()
            .filter(|stream| stream.strong_count() > 0)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::http::{
        HttpClient, HttpError, HttpRequest, HttpResponse, OpenResponse, StreamTimeouts,
    };

    /// A platform whose connections never open.
    struct Silent;

    #[async_trait::async_trait]
    impl HttpClient for Silent {
        async fn send(&self, _: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            std::future::pending().await
        }

        async fn open(
            &self,
            _: HttpRequest,
            _: StreamTimeouts,
        ) -> Result<OpenResponse, HttpError> {
            std::future::pending().await
        }
    }

    #[test]
    fn a_key_has_one_stream_while_anyone_holds_it() {
        let core = Core::new().unwrap();
        let streams = Streams::default();
        let client = ApiClient::anonymous(Arc::new(Silent), "http://x".to_owned());
        let key = ("lib".to_owned(), 1);
        let (first, _) = streams.subscribe(&core, key.clone(), client.clone());
        let (second, _) = streams.subscribe(&core, key.clone(), client.clone());
        assert!(Arc::ptr_eq(&first, &second));
        let (other, _) = streams.subscribe(&core, ("lib".to_owned(), 2), client.clone());
        assert!(!Arc::ptr_eq(&first, &other));
        assert_eq!(streams.count(), 2);
        drop((first, second));
        assert_eq!(streams.count(), 1);
        // A new stream is made once the last holder let go.
        let (again, _) = streams.subscribe(&core, key, client);
        assert_eq!(streams.count(), 2);
        drop((again, other));
        assert_eq!(streams.count(), 0);
    }
}
