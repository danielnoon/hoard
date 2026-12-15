//! One event stream per library and device, shared by the grids that watch it
//! (docs/design/core.md, "Listeners").

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use super::{EventSettings, EventStream, Subscription};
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
    /// A subscription to the live stream for `key`, or to a new one made with `client`
    /// and the default backoff. The caller keeps the `Arc` for as long as it subscribes.
    pub(crate) fn subscribe(
        &self,
        core: &Core,
        key: Key,
        client: ApiClient,
    ) -> (Arc<EventStream>, Subscription) {
        self.subscribe_with(core, key, client, EventSettings::default())
    }

    /// As [`Streams::subscribe`], with `settings` the backoff of a stream it starts. A
    /// live stream keeps the backoff it was started with.
    pub(crate) fn subscribe_with(
        &self,
        core: &Core,
        key: Key,
        client: ApiClient,
        settings: EventSettings,
    ) -> (Arc<EventStream>, Subscription) {
        let mut live = self.live.lock().expect("streams lock");
        live.retain(|_, stream| stream.strong_count() > 0);
        let stream = match live.get(&key).and_then(Weak::upgrade) {
            Some(stream) => stream,
            None => {
                let stream = Arc::new(EventStream::start_with(core, client, settings));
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
    use crate::events::{Connection, Update};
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

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            std::future::pending().await
        }
    }

    /// A platform whose connections are refused.
    struct Refusing;

    #[async_trait::async_trait]
    impl HttpClient for Refusing {
        async fn send(&self, _: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Connect {
                detail: "refused".into(),
            })
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            Err(HttpError::Connect {
                detail: "refused".into(),
            })
        }
    }

    #[tokio::test]
    async fn a_second_subscribers_settings_do_not_restart_the_stream() {
        let core = Core::new().unwrap();
        let streams = Streams::default();
        let client = ApiClient::anonymous(Arc::new(Refusing), "http://x".to_owned());
        let key = ("lib".to_owned(), 1);
        let hour = Duration::from_secs(3600);
        let long = EventSettings {
            first_wait: hour,
            longest_wait: hour,
        };
        let (first, mut updates) = streams.subscribe_with(&core, key.clone(), client.clone(), long);
        // The first attempt fails, and the stream waits its first wait.
        let waits = |update: Option<Update>| match update {
            Some(Update::Connection(Connection::Retrying {
                next_attempt_in, ..
            })) => Some(next_attempt_in),
            _ => None,
        };
        let waited = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(wait) = waits(updates.next().await) {
                    return wait;
                }
            }
        })
        .await
        .expect("the stream retried");
        assert!(waited >= hour * 4 / 5, "{waited:?}");

        let short = EventSettings {
            first_wait: Duration::from_millis(1),
            longest_wait: Duration::from_millis(1),
        };
        let (second, mut late) = streams.subscribe_with(&core, key, client, short);
        assert!(Arc::ptr_eq(&first, &second));
        // The second subscriber sees the stream as it is: waiting the first's hour.
        assert_eq!(waits(late.next().await), Some(waited));
        assert_eq!(streams.count(), 1);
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
