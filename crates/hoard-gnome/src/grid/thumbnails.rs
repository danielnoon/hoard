//! The grid's thumbnails: fetched with the app's own HTTP client over the library's
//! socket on a core runtime of the loader's own, and decoded off the main thread with
//! `gdk::Texture::from_bytes` (docs/design/gnome.md, Grid).
//!
//! The queue, the cache and the failures' rules are plain data, with no GTK: the queue
//! serves the requests of tiles in the grid's shown range first, each newest first, at
//! most [`IN_FLIGHT`] at a time, and forgets a request whose tile was unbound before it
//! ran; the cache keeps decoded textures up to a bound in bytes, evicting the least
//! recently used; a failure is remembered until the loader's next generation, and a
//! 404 for good: every item a grid shows has its thumbnails made or has none
//! (decision 0057).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::hash::Hash;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use hoard_core::api::REQUEST_TIMEOUT;
use hoard_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse, ReqwestHttpClient};
use hoard_core::runtime::{Core, TaskFailed};

use crate::viewer::source::Source;

/// The most requests fetched or decoded at once.
pub const IN_FLIGHT: usize = 6;

/// The most decoded pixels the cache keeps, in bytes (width × height × 4): about 770
/// textures of 256 px, or 190 of 512 px.
pub const CACHE_BYTES: usize = 192 * 1024 * 1024;

/// A bound tile's claim on a request; the tile's for as long as it is bound.
pub type Token = u64;

/// A request waiting to run.
struct Waiting<K, R> {
    key: K,
    request: R,
    /// The asking tile's position in the grid.
    position: u64,
    /// When it was asked for: the newest runs first.
    asked: u64,
}

/// The order requests run in: those of tiles in the shown range first, then the rest,
/// each newest first; at most `limit` at a time. Two tiles that want the same key share
/// one request.
pub struct Queue<K, R> {
    waiting: HashMap<Token, Waiting<K, R>>,
    /// The requests running, with the tokens waiting for each.
    running: HashMap<K, Vec<Token>>,
    /// The tiles on screen, `(first, count)`.
    shown: Option<(u64, u64)>,
    clock: u64,
    limit: usize,
}

impl<K: Clone + Eq + Hash, R> Queue<K, R> {
    pub fn new(limit: usize) -> Self {
        Queue {
            waiting: HashMap::new(),
            running: HashMap::new(),
            shown: None,
            clock: 0,
            limit,
        }
    }

    /// `token` wants `key`, fetched with `request`, for the tile at `position`.
    /// Replaces what the token wanted before.
    pub fn want(&mut self, key: K, request: R, token: Token, position: u64) {
        self.cancel(token);
        if let Some(tokens) = self.running.get_mut(&key) {
            tokens.push(token);
            return;
        }
        self.clock += 1;
        self.waiting.insert(
            token,
            Waiting {
                key,
                request,
                position,
                asked: self.clock,
            },
        );
    }

    /// The tiles on screen are `count` from `first`. GTK binds rows around them that
    /// are not seen, and maps them all, so the grid's own range decides what is seen.
    pub fn show(&mut self, shown: Option<(u64, u64)>) {
        self.shown = shown;
    }

    fn on_screen(&self, position: u64) -> bool {
        self.shown
            .is_some_and(|(first, count)| position >= first && position - first < count)
    }

    /// The tile of `token` was unbound: its request, if it has not run, is dropped.
    pub fn cancel(&mut self, token: Token) {
        if self.waiting.remove(&token).is_none() {
            for tokens in self.running.values_mut() {
                tokens.retain(|t| *t != token);
            }
        }
    }

    /// The next request to run, if fewer than the limit are running: the newest of the
    /// tiles on screen, else the newest of all.
    pub fn next(&mut self) -> Option<(K, R)> {
        if self.running.len() >= self.limit {
            return None;
        }
        let token = self
            .waiting
            .iter()
            .max_by_key(|(_, waiting)| (self.on_screen(waiting.position), waiting.asked))
            .map(|(token, _)| *token)?;
        let first = self.waiting.remove(&token).expect("the token is waiting");
        let mut tokens = vec![token];
        self.waiting.retain(|other, waiting| {
            let same = waiting.key == first.key;
            if same {
                tokens.push(*other);
            }
            !same
        });
        self.running.insert(first.key.clone(), tokens);
        Some((first.key, first.request))
    }

    /// The request for `key` has finished: the tokens still waiting for it.
    pub fn finish(&mut self, key: &K) -> Vec<Token> {
        self.running.remove(key).unwrap_or_default()
    }

    #[cfg(test)]
    pub fn running(&self) -> usize {
        self.running.len()
    }
}

/// Values kept up to a bound on their summed cost, the least recently used evicted
/// first.
pub struct Cache<K, V> {
    entries: HashMap<K, (V, usize, u64)>,
    /// The entries by when they were last used.
    order: BTreeMap<u64, K>,
    cost: usize,
    limit: usize,
    clock: u64,
}

impl<K: Clone + Eq + Hash, V> Cache<K, V> {
    pub fn new(limit: usize) -> Self {
        Cache {
            entries: HashMap::new(),
            order: BTreeMap::new(),
            cost: 0,
            limit,
            clock: 0,
        }
    }

    /// The value of `key`, now the most recently used.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        self.clock += 1;
        let (_, _, used) = self.entries.get_mut(key)?;
        self.order.remove(used);
        *used = self.clock;
        self.order.insert(self.clock, key.clone());
        self.entries.get(key).map(|(value, _, _)| value)
    }

    /// Keeps `value` at `cost`, then evicts the least recently used until the sum is
    /// within the limit. A value costing more than the limit is not kept.
    pub fn insert(&mut self, key: K, value: V, cost: usize) {
        self.remove(&key);
        if cost > self.limit {
            return;
        }
        self.clock += 1;
        self.order.insert(self.clock, key.clone());
        self.entries.insert(key, (value, cost, self.clock));
        self.cost += cost;
        while self.cost > self.limit {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some((_, cost, _)) = self.entries.remove(&oldest) {
                self.cost -= cost;
            }
        }
    }

    fn remove(&mut self, key: &K) {
        if let Some((_, cost, used)) = self.entries.remove(key) {
            self.order.remove(&used);
            self.cost -= cost;
        }
    }

    /// The summed cost of what is kept.
    #[cfg(test)]
    pub fn cost(&self) -> usize {
        self.cost
    }
}

/// What failed, by URL. A generation starts when the grid is reloaded and when the
/// library is back: what failed is asked for again then, and not before, however often
/// the tiles are read again. A 404 is final and kept through every generation.
pub struct Failures<K> {
    generation: u64,
    missing: HashMap<K, Missing>,
}

impl<K: Eq + Hash> Default for Failures<K> {
    fn default() -> Self {
        Failures {
            generation: 0,
            missing: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash> Failures<K> {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Forgets what failed, keeping the 404s.
    pub fn new_generation(&mut self) {
        self.generation += 1;
        self.missing.retain(|_, missing| *missing == Missing::None);
    }

    /// Remembers that `key`, asked for in `generation`, failed; a failure answering a
    /// request of an earlier generation is not kept, a 404 is.
    pub fn record(&mut self, key: K, generation: u64, missing: Missing) {
        if generation == self.generation || missing == Missing::None {
            self.missing.insert(key, missing);
        }
    }

    pub fn get(&self, key: &K) -> Option<Missing> {
        self.missing.get(key).copied()
    }
}

/// What a tile holds of its thumbnail.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Held {
    #[default]
    Nothing,
    /// Asked for and not answered.
    Asked(String),
    Texture(String),
    /// Shown as missing, in a generation, and why.
    Missing(String, u64, Missing),
}

/// Whether a tile holding `held` asks for `url` again, in `generation`: not while it
/// waits for it or shows it, nor while it shows it failed in this generation, nor ever
/// once the library answered it has none.
pub fn needs_asking(held: &Held, url: &str, generation: u64) -> bool {
    match held {
        Held::Asked(held) | Held::Texture(held) => held != url,
        Held::Missing(held, _, Missing::None) => held != url,
        Held::Missing(held, of, Missing::Failed) => held != url || *of != generation,
        Held::Nothing => true,
    }
}

/// Why a tile has no thumbnail to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The library has none (a 404), and never will: the kind's icon.
    None,
    /// It could not be fetched or decoded: `image-missing`.
    Failed,
}

/// What a tile is given for its thumbnail.
#[derive(Clone, Debug)]
pub enum Shown {
    Texture(gdk::Texture),
    Missing(Missing),
}

/// Given the answer and the generation it was asked in.
type Deliver = Box<dyn Fn(Shown, u64)>;

struct State {
    queue: Queue<String, HttpRequest>,
    cache: Cache<String, gdk::Texture>,
    failures: Failures<String>,
    /// Where each bound token's answer goes.
    sinks: HashMap<Token, Deliver>,
}

/// The loader the window owns, shared by its grids.
pub struct Thumbnails {
    /// Shared with the player's source element, which reads files on it.
    core: Arc<Core>,
    http: Arc<dyn HttpClient>,
    state: RefCell<State>,
    next_token: Cell<Token>,
}

impl Thumbnails {
    /// A loader fetching over the library's `socket`.
    pub fn new(socket: &Path) -> std::io::Result<Rc<Thumbnails>> {
        Thumbnails::over(Arc::new(ReqwestHttpClient::unix_socket(socket)))
    }

    /// A loader fetching with `http`; the tests give it the in-memory client.
    pub fn over(http: Arc<dyn HttpClient>) -> std::io::Result<Rc<Thumbnails>> {
        Ok(Rc::new(Thumbnails {
            core: Arc::new(Core::new()?),
            http,
            state: RefCell::new(State {
                queue: Queue::new(IN_FLIGHT),
                cache: Cache::new(CACHE_BYTES),
                failures: Failures::default(),
                sinks: HashMap::new(),
            }),
            next_token: Cell::new(1),
        }))
    }

    /// What is known of `request` at once: a cached texture, a 404, or a failure of
    /// this generation.
    pub fn known(&self, request: &HttpRequest) -> Option<Shown> {
        let mut state = self.state.borrow_mut();
        if let Some(texture) = state.cache.get(&request.url) {
            return Some(Shown::Texture(texture.clone()));
        }
        state.failures.get(&request.url).map(Shown::Missing)
    }

    /// What the player's source element needs to read `request`'s file of `size`
    /// bytes: this loader's client and runtime.
    pub fn source(&self, request: HttpRequest, size: u64) -> Source {
        Source {
            request,
            size,
            http: self.http.clone(),
            core: self.core.clone(),
        }
    }

    /// Sends `request` on the loader's runtime, over the library's socket, with the
    /// core's timeout, at once; dropping the future cancels it. The viewer fetches its
    /// file this way (`viewer/file.rs`).
    pub fn fetch(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<Result<HttpResponse, HttpError>, TaskFailed>> + Send + 'static
    {
        let http = self.http.clone();
        self.core
            .run(async move { http.send(request, REQUEST_TIMEOUT).await })
    }

    /// Streams `request`'s file to `dest` on the loader's runtime, over the library's
    /// socket (`originals.rs`); dropping the future cancels it and removes the partial
    /// file.
    pub fn download(
        &self,
        request: HttpRequest,
        dest: std::path::PathBuf,
        expected: Option<u64>,
    ) -> impl Future<Output = Result<Result<(), crate::originals::FetchError>, TaskFailed>>
    + Send
    + 'static {
        let http = self.http.clone();
        self.core
            .run(crate::originals::download(http, request, dest, expected))
    }

    /// The present generation of failures.
    pub fn generation(&self) -> u64 {
        self.state.borrow().failures.generation()
    }

    /// Asks for `request`'s thumbnail for the tile at `position`; `deliver` is given it
    /// unless the token is cancelled first.
    pub fn want(
        self: &Rc<Self>,
        request: HttpRequest,
        position: u64,
        deliver: impl Fn(Shown, u64) + 'static,
    ) -> Token {
        let token = self.next_token.get();
        self.next_token.set(token + 1);
        {
            let mut state = self.state.borrow_mut();
            state.sinks.insert(token, Box::new(deliver));
            state
                .queue
                .want(request.url.clone(), request, token, position);
        }
        self.pump();
        token
    }

    /// The tiles on screen, which are fetched first.
    pub fn show(&self, shown: Option<(u64, u64)>) {
        self.state.borrow_mut().queue.show(shown);
    }

    /// The tile of `token` was unbound, or wants something else.
    pub fn cancel(&self, token: Token) {
        let mut state = self.state.borrow_mut();
        state.queue.cancel(token);
        state.sinks.remove(&token);
    }

    /// The grid was reloaded or the library is back: what failed is asked for again,
    /// not a 404.
    pub fn new_generation(&self) {
        self.state.borrow_mut().failures.new_generation();
    }

    /// Starts the requests the queue lets run.
    fn pump(self: &Rc<Self>) {
        loop {
            let Some((url, request)) = self.state.borrow_mut().queue.next() else {
                return;
            };
            let http = self.http.clone();
            let fetched = self
                .core
                .run(async move { http.send(request, REQUEST_TIMEOUT).await });
            let generation = self.generation();
            let loader = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                let shown = match fetched.await {
                    Ok(Ok(response)) if response.head.status == 200 => decode(response.body).await,
                    Ok(Ok(response)) if response.head.status == 404 => {
                        Shown::Missing(Missing::None)
                    }
                    _ => Shown::Missing(Missing::Failed),
                };
                if let Some(loader) = loader.upgrade() {
                    loader.finish(&url, generation, shown);
                }
            });
        }
    }

    /// Keeps what `url` gave and hands it to the tiles still waiting for it.
    fn finish(self: &Rc<Self>, url: &String, generation: u64, shown: Shown) {
        let delivered: Vec<Deliver> = {
            let mut state = self.state.borrow_mut();
            match &shown {
                Shown::Texture(texture) => {
                    let cost =
                        texture.width().max(0) as usize * texture.height().max(0) as usize * 4;
                    state.cache.insert(url.clone(), texture.clone(), cost);
                }
                Shown::Missing(missing) => {
                    state.failures.record(url.clone(), generation, *missing);
                }
            }
            let tokens = state.queue.finish(url);
            tokens
                .into_iter()
                .filter_map(|token| state.sinks.remove(&token))
                .collect()
        };
        for deliver in delivered {
            deliver(shown.clone(), generation);
        }
        self.pump();
    }
}

/// A thumbnail's bytes as a texture, decoded on a worker thread: GNOME 51's
/// gdk-pixbuf hands AVIF to glycin's sandboxed loader.
async fn decode(body: Vec<u8>) -> Shown {
    let decoded =
        gio::spawn_blocking(move || gdk::Texture::from_bytes(&glib::Bytes::from_owned(body))).await;
    match decoded {
        Ok(Ok(texture)) => Shown::Texture(texture),
        Ok(Err(error)) => {
            eprintln!("hoard-gnome: a thumbnail could not be decoded: {error}");
            Shown::Missing(Missing::Failed)
        }
        Err(_) => Shown::Missing(Missing::Failed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(queue: &mut Queue<&'static str, ()>) -> Vec<&'static str> {
        std::iter::from_fn(|| queue.next().map(|(key, ())| key)).collect()
    }

    #[test]
    fn the_newest_request_runs_first() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("a", (), 1, 0);
        queue.want("b", (), 2, 1);
        queue.want("c", (), 3, 2);
        assert_eq!(drain(&mut queue), ["c", "b", "a"]);
    }

    #[test]
    fn tiles_on_screen_run_before_those_bound_around_them() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.show(Some((100, 20)));
        // After a jump GTK binds the rows below the screen last.
        queue.want("on screen", (), 1, 100);
        queue.want("above", (), 2, 99);
        queue.want("on screen too", (), 3, 119);
        queue.want("below", (), 4, 120);
        assert_eq!(
            drain(&mut queue),
            ["on screen too", "on screen", "below", "above"]
        );
    }

    #[test]
    fn the_shown_range_is_read_when_the_next_request_is_chosen() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("a", (), 1, 0);
        queue.want("b", (), 2, 50);
        queue.want("c", (), 3, 51);
        queue.show(Some((0, 10)));
        assert_eq!(drain(&mut queue), ["a", "c", "b"]);
    }

    #[test]
    fn an_unbound_tiles_request_is_dropped() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("a", (), 1, 0);
        queue.want("b", (), 2, 1);
        queue.cancel(2);
        assert_eq!(drain(&mut queue), ["a"]);
        // One that runs already finishes, for no one.
        queue.want("c", (), 3, 2);
        assert_eq!(drain(&mut queue), ["c"]);
        queue.cancel(3);
        assert!(queue.finish(&"c").is_empty());
    }

    #[test]
    fn a_token_wants_one_thing_at_a_time() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("small", (), 1, 0);
        queue.want("large", (), 1, 0);
        assert_eq!(drain(&mut queue), ["large"]);
    }

    #[test]
    fn at_most_six_run_at_once() {
        let mut queue = Queue::new(IN_FLIGHT);
        let keys = ["0", "1", "2", "3", "4", "5", "6", "7"];
        for (token, key) in keys.iter().enumerate() {
            queue.want(*key, (), token as Token, token as u64);
        }
        assert_eq!(drain(&mut queue).len(), 6);
        assert_eq!(queue.running(), 6);
        queue.finish(&"7");
        assert_eq!(drain(&mut queue), ["1"]);
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn tiles_wanting_the_same_key_share_its_request() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("a", (), 1, 0);
        queue.want("a", (), 2, 1);
        assert_eq!(drain(&mut queue), ["a"]);
        // Asked for while it runs: told when it finishes.
        queue.want("a", (), 3, 2);
        assert!(queue.next().is_none());
        let mut tokens = queue.finish(&"a");
        tokens.sort_unstable();
        assert_eq!(tokens, [1, 2, 3]);
    }

    #[test]
    fn failures_are_kept_until_a_new_generation_and_a_404_for_good() {
        let mut failures = Failures::default();
        let asked = failures.generation();
        failures.record("a", asked, Missing::Failed);
        failures.record("b", asked, Missing::None);
        assert_eq!(failures.get(&"a"), Some(Missing::Failed));
        assert_eq!(failures.get(&"b"), Some(Missing::None));
        failures.new_generation();
        assert_eq!(failures.get(&"a"), None);
        // A 404 is final: kept through the new generation.
        assert_eq!(failures.get(&"b"), Some(Missing::None));
        // An answer to a request of the generation before is not kept, unless a 404.
        failures.record("a", asked, Missing::Failed);
        assert_eq!(failures.get(&"a"), None);
        failures.record("c", asked, Missing::None);
        assert_eq!(failures.get(&"c"), Some(Missing::None));
        failures.record("a", failures.generation(), Missing::Failed);
        assert_eq!(failures.get(&"a"), Some(Missing::Failed));
    }

    #[test]
    fn a_tile_asks_again_only_for_another_url_or_a_failure_of_an_earlier_generation() {
        let url = "http://localhost/t/256";
        let failed = |generation| Held::Missing(url.into(), generation, Missing::Failed);
        let none = |generation| Held::Missing(url.into(), generation, Missing::None);
        assert!(needs_asking(&Held::Nothing, url, 0));
        assert!(!needs_asking(&Held::Asked(url.into()), url, 3));
        assert!(!needs_asking(&Held::Texture(url.into()), url, 3));
        assert!(!needs_asking(&failed(3), url, 3));
        assert!(needs_asking(&failed(2), url, 3));
        // A 404 is never asked for again, whatever its generation.
        assert!(!needs_asking(&none(3), url, 3));
        assert!(!needs_asking(&none(2), url, 3));
        // The other size, after a resize or a change of scale.
        let large = "http://localhost/t/512";
        assert!(needs_asking(&Held::Texture(url.into()), large, 3));
        assert!(needs_asking(&failed(3), large, 3));
        assert!(needs_asking(&none(3), large, 3));
    }

    #[test]
    fn the_cache_evicts_the_least_recently_used_past_its_bound() {
        let mut cache = Cache::new(100);
        cache.insert("a", 'a', 40);
        cache.insert("b", 'b', 40);
        assert_eq!(cache.get(&"a"), Some(&'a'));
        cache.insert("c", 'c', 40);
        // "b" was used least recently.
        assert_eq!(cache.get(&"b"), None);
        assert_eq!(cache.get(&"a"), Some(&'a'));
        assert_eq!(cache.get(&"c"), Some(&'c'));
        assert_eq!(cache.cost(), 80);
        cache.insert("d", 'd', 100);
        assert_eq!(cache.cost(), 100);
        assert_eq!(cache.get(&"a"), None);
        assert_eq!(cache.get(&"d"), Some(&'d'));
    }

    #[test]
    fn the_cache_keeps_nothing_dearer_than_its_bound() {
        let mut cache = Cache::new(100);
        cache.insert("a", 'a', 50);
        cache.insert("huge", 'h', 101);
        assert_eq!(cache.get(&"huge"), None);
        assert_eq!(cache.get(&"a"), Some(&'a'));
        // Kept again under the same key, the old cost goes.
        cache.insert("a", 'A', 60);
        assert_eq!(cache.cost(), 60);
        assert_eq!(cache.get(&"a"), Some(&'A'));
    }
}
