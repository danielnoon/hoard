//! The grid's thumbnails: fetched with the app's own HTTP client over the library's
//! socket on a core runtime of the loader's own, and decoded off the main thread with
//! `gdk::Texture::from_bytes` (docs/design/gnome.md, Grid).
//!
//! The queue and the cache are plain data, with no GTK: the queue serves the newest
//! request first, those of tiles on screen before the rest, at most [`IN_FLIGHT`] at a
//! time, and forgets a request whose tile was unbound before it ran; the cache keeps
//! decoded textures up to a bound in bytes, evicting the least recently used.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use hoard_core::api::REQUEST_TIMEOUT;
use hoard_core::http::{HttpClient, HttpRequest, ReqwestHttpClient};
use hoard_core::runtime::Core;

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
    mapped: bool,
    /// When it was asked for, or raised: the newest runs first.
    asked: u64,
}

/// The order requests run in: newest first, mapped tiles before bound ones, at most
/// `limit` at a time. Two tiles that want the same key share one request.
pub struct Queue<K, R> {
    waiting: HashMap<Token, Waiting<K, R>>,
    /// The requests running, with the tokens waiting for each.
    running: HashMap<K, Vec<Token>>,
    clock: u64,
    limit: usize,
}

impl<K: Clone + Eq + Hash, R> Queue<K, R> {
    pub fn new(limit: usize) -> Self {
        Queue {
            waiting: HashMap::new(),
            running: HashMap::new(),
            clock: 0,
            limit,
        }
    }

    /// `token` wants `key`, fetched with `request`; `mapped` when its tile is on screen.
    /// Replaces what the token wanted before.
    pub fn want(&mut self, key: K, request: R, token: Token, mapped: bool) {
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
                mapped,
                asked: self.clock,
            },
        );
    }

    /// The tile of `token` was mapped or unmapped: a mapped one is raised to the newest.
    pub fn mapped(&mut self, token: Token, mapped: bool) {
        if let Some(waiting) = self.waiting.get_mut(&token) {
            waiting.mapped = mapped;
            if mapped {
                self.clock += 1;
                waiting.asked = self.clock;
            }
        }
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
    /// mapped tiles', else the newest of all.
    pub fn next(&mut self) -> Option<(K, R)> {
        if self.running.len() >= self.limit {
            return None;
        }
        let token = self
            .waiting
            .iter()
            .max_by_key(|(_, waiting)| (waiting.mapped, waiting.asked))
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
    pub fn cost(&self) -> usize {
        self.cost
    }
}

/// Why a tile has no thumbnail to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The library has none, or not yet (a 404): the kind's icon.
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

type Deliver = Box<dyn Fn(Shown)>;

struct State {
    queue: Queue<String, HttpRequest>,
    cache: Cache<String, gdk::Texture>,
    /// What failed in this generation, by URL.
    missing: HashMap<String, Missing>,
    /// Where each bound token's answer goes.
    sinks: HashMap<Token, Deliver>,
}

/// The loader the window owns, shared by its grids.
pub struct Thumbnails {
    core: Core,
    http: Arc<ReqwestHttpClient>,
    state: RefCell<State>,
    next_token: Cell<Token>,
    /// Rises when the tiles may have changed: failures of an earlier one are forgotten.
    generation: Cell<u64>,
}

impl Thumbnails {
    /// A loader fetching over the library's `socket`.
    pub fn new(socket: &Path) -> std::io::Result<Rc<Thumbnails>> {
        Ok(Rc::new(Thumbnails {
            core: Core::new()?,
            http: Arc::new(ReqwestHttpClient::unix_socket(socket)),
            state: RefCell::new(State {
                queue: Queue::new(IN_FLIGHT),
                cache: Cache::new(CACHE_BYTES),
                missing: HashMap::new(),
                sinks: HashMap::new(),
            }),
            next_token: Cell::new(1),
            generation: Cell::new(0),
        }))
    }

    /// What is known of `request` at once: a cached texture or a failure of this
    /// generation.
    pub fn known(&self, request: &HttpRequest) -> Option<Shown> {
        let mut state = self.state.borrow_mut();
        if let Some(texture) = state.cache.get(&request.url) {
            return Some(Shown::Texture(texture.clone()));
        }
        state.missing.get(&request.url).copied().map(Shown::Missing)
    }

    /// Asks for `request`'s thumbnail for a tile, `mapped` when it is on screen;
    /// `deliver` is given it unless the token is cancelled first.
    pub fn want(
        self: &Rc<Self>,
        request: HttpRequest,
        mapped: bool,
        deliver: impl Fn(Shown) + 'static,
    ) -> Token {
        let token = self.next_token.get();
        self.next_token.set(token + 1);
        {
            let mut state = self.state.borrow_mut();
            state.sinks.insert(token, Box::new(deliver));
            state
                .queue
                .want(request.url.clone(), request, token, mapped);
        }
        self.pump();
        token
    }

    /// The tile of `token` was mapped or unmapped.
    pub fn mapped(self: &Rc<Self>, token: Token, mapped: bool) {
        self.state.borrow_mut().queue.mapped(token, mapped);
    }

    /// The tile of `token` was unbound, or wants something else.
    pub fn cancel(&self, token: Token) {
        let mut state = self.state.borrow_mut();
        state.queue.cancel(token);
        state.sinks.remove(&token);
    }

    /// The tiles may have changed: what failed is asked for again.
    pub fn new_generation(&self) {
        self.generation.set(self.generation.get() + 1);
        self.state.borrow_mut().missing.clear();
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
            let generation = self.generation.get();
            let loader = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                let shown = match fetched.await {
                    Ok(Ok(response)) if response.head.status == 200 => {
                        decode(response.body).await
                    }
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
                    let cost = texture.width().max(0) as usize * texture.height().max(0) as usize * 4;
                    state.cache.insert(url.clone(), texture.clone(), cost);
                }
                Shown::Missing(missing) => {
                    if generation == self.generation.get() {
                        state.missing.insert(url.clone(), *missing);
                    }
                }
            }
            let tokens = state.queue.finish(url);
            tokens
                .into_iter()
                .filter_map(|token| state.sinks.remove(&token))
                .collect()
        };
        for deliver in delivered {
            deliver(shown.clone());
        }
        self.pump();
    }
}

/// A thumbnail's bytes as a texture, decoded on a worker thread: GNOME 51's
/// gdk-pixbuf hands AVIF to glycin's sandboxed loader.
async fn decode(body: Vec<u8>) -> Shown {
    let decoded =
        gio::spawn_blocking(move || gdk::Texture::from_bytes(&glib::Bytes::from_owned(body)))
            .await;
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
        queue.want("a", (), 1, false);
        queue.want("b", (), 2, false);
        queue.want("c", (), 3, false);
        assert_eq!(drain(&mut queue), ["c", "b", "a"]);
    }

    #[test]
    fn mapped_tiles_run_before_bound_ones() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("on screen", (), 1, true);
        queue.want("bound", (), 2, false);
        queue.want("on screen too", (), 3, true);
        queue.want("bound too", (), 4, false);
        assert_eq!(
            drain(&mut queue),
            ["on screen too", "on screen", "bound too", "bound"]
        );
    }

    #[test]
    fn a_tile_mapped_later_is_raised() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("a", (), 1, false);
        queue.want("b", (), 2, true);
        queue.want("c", (), 3, false);
        queue.mapped(1, true);
        queue.mapped(2, false);
        assert_eq!(drain(&mut queue), ["a", "c", "b"]);
    }

    #[test]
    fn an_unbound_tiles_request_is_dropped() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("a", (), 1, true);
        queue.want("b", (), 2, true);
        queue.cancel(2);
        assert_eq!(drain(&mut queue), ["a"]);
        // One that runs already finishes, for no one.
        queue.want("c", (), 3, true);
        assert_eq!(drain(&mut queue), ["c"]);
        queue.cancel(3);
        assert!(queue.finish(&"c").is_empty());
    }

    #[test]
    fn a_token_wants_one_thing_at_a_time() {
        let mut queue = Queue::new(IN_FLIGHT);
        queue.want("small", (), 1, true);
        queue.want("large", (), 1, true);
        assert_eq!(drain(&mut queue), ["large"]);
    }

    #[test]
    fn at_most_six_run_at_once() {
        let mut queue = Queue::new(IN_FLIGHT);
        let keys = ["0", "1", "2", "3", "4", "5", "6", "7"];
        for (token, key) in keys.iter().enumerate() {
            queue.want(*key, (), token as Token, true);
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
        queue.want("a", (), 1, true);
        queue.want("a", (), 2, false);
        assert_eq!(drain(&mut queue), ["a"]);
        // Asked for while it runs: told when it finishes.
        queue.want("a", (), 3, true);
        assert!(queue.next().is_none());
        let mut tokens = queue.finish(&"a");
        tokens.sort_unstable();
        assert_eq!(tokens, [1, 2, 3]);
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
