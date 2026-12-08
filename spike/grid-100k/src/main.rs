//! spike-grid-100k: does a GtkGridView over a sparse list model hold up at 100k and 1M
//! items? Throwaway code; the finding goes into docs/design/gnome.md.

mod loader;
mod model;
mod selection;
mod stats;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use loader::{Delays, Done, Job, Loader, PAGE_SIZE};
use model::{GET_ITEM_CALLS, ITEMS_ALIVE, SparseModel, TileItem};
use selection::BitsetSelection;
use stats::{Frames, Log, rss_kb};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const CSS: &str = "
.tile-ph { background-color: alpha(currentColor, 0.08); border-radius: 6px; }
.tile-label { font-size: 9pt; color: white; background-color: rgba(0,0,0,0.55);
  padding: 1px 4px; border-radius: 4px; margin: 4px; }
.hud { font-family: monospace; font-size: 9pt; padding: 4px 8px; }
";

const ITEM_CHOICES: [u32; 3] = [10_000, 100_000, 1_000_000];
const TILE_CHOICES: [u32; 4] = [128, 256, 384, 512];
const MANUAL_TESTS: [&str; 7] = [
    "wheel",
    "scrollbar-drag",
    "keyboard",
    "shift-click-select",
    "rubberband-select",
    "tooltips-wheel",
    "free",
];

struct Args {
    items: u32,
    tile: u32,
    tooltips: bool,
    page_ms: u64,
    thumb_ms: u64,
    connections: usize,
    tex_cache: usize,
    log: std::path::PathBuf,
    bench: bool,
    quit_after_bench: bool,
    /// 0 = fit to the width; otherwise a fixed max-columns.
    columns: u32,
    /// true: GtkMultiSelection; false: the spike's own bitset selection.
    gtk_selection: bool,
    select_bench: bool,
    maximize: bool,
}

fn parse_args() -> Args {
    let mut a = Args {
        items: 100_000,
        tile: 256,
        tooltips: false,
        page_ms: 60,
        thumb_ms: 25,
        connections: 6,
        tex_cache: 600,
        log: std::env::var_os("GRID_SPIKE_LOG")
            .map(Into::into)
            .unwrap_or_else(|| "grid-spike.log".into()),
        bench: false,
        quit_after_bench: false,
        columns: 0,
        gtk_selection: false,
        select_bench: false,
        maximize: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().expect("missing value");
        match k.as_str() {
            "--items" => a.items = v().parse().unwrap(),
            "--tile" => a.tile = v().parse().unwrap(),
            "--tooltips" => a.tooltips = true,
            "--page-ms" => a.page_ms = v().parse().unwrap(),
            "--thumb-ms" => a.thumb_ms = v().parse().unwrap(),
            "--connections" => a.connections = v().parse().unwrap(),
            "--tex-cache" => a.tex_cache = v().parse().unwrap(),
            "--log" => a.log = v().into(),
            "--select-bench" => a.select_bench = true,
            "--maximize" => a.maximize = true,
            "--selection" => a.gtk_selection = v() == "gtk",
            "--columns" => {
                let x = v();
                a.columns = if x == "fit" { 0 } else { x.parse().unwrap() }
            }
            "--bench" => a.bench = true,
            "--quit-after-bench" => {
                a.bench = true;
                a.quit_after_bench = true
            }
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

/// Textures by (position, size), least recently used dropped first.
struct TexCache {
    map: HashMap<u64, (gdk::Texture, u64)>,
    tick: u64,
    cap: usize,
}

impl TexCache {
    fn get(&mut self, k: u64) -> Option<gdk::Texture> {
        self.tick += 1;
        let t = self.tick;
        self.map.get_mut(&k).map(|e| {
            e.1 = t;
            e.0.clone()
        })
    }

    fn insert(&mut self, k: u64, tex: gdk::Texture) {
        self.tick += 1;
        self.map.insert(k, (tex, self.tick));
        if self.map.len() > self.cap {
            let mut stamps: Vec<u64> = self.map.values().map(|e| e.1).collect();
            stamps.sort_unstable();
            let cut = stamps[self.map.len() - self.cap * 9 / 10];
            self.map.retain(|_, e| e.1 >= cut);
        }
    }
}

fn key(pos: u32, size: u32) -> u64 {
    ((size as u64) << 32) | pos as u64
}

struct Spike {
    window: adw::ApplicationWindow,
    scrolled: gtk::ScrolledWindow,
    grid: gtk::GridView,
    selection: RefCell<gtk::SelectionModel>,
    gtk_selection: Cell<bool>,
    model: RefCell<SparseModel>,
    loader: Loader,
    log: Log,
    frames: RefCell<Frames>,
    hud: gtk::Label,
    spin: gtk::SpinButton,
    test_choice: gtk::DropDown,
    record: gtk::ToggleButton,
    tile_px: Cell<u32>,
    tooltips: Cell<bool>,
    live_tiles: Cell<usize>,
    bound: RefCell<HashMap<u32, glib::WeakRef<gtk::Picture>>>,
    pages_loaded: RefCell<HashSet<u32>>,
    pages_pending: RefCell<HashSet<u32>>,
    thumbs_pending: RefCell<HashSet<u64>>,
    textures: RefCell<TexCache>,
    refresh_hz: Cell<f64>,
    renderer: RefCell<String>,
    rng: Cell<u64>,
    busy: Cell<bool>,
    columns: Cell<u32>,
}

impl Spike {
    fn n(&self) -> u32 {
        self.model.borrow().n_items()
    }

    fn tex_size(&self) -> u32 {
        if self.tile_px.get() <= 256 { 256 } else { 512 }
    }

    fn config(&self) -> String {
        format!(
            "n={} selection={} tile={} tex={} tooltips={} max_columns={}{} win={}x{} renderer={}",
            self.n(),
            if self.gtk_selection.get() { "gtk-multi" } else { "bitset" },
            self.tile_px.get(),
            self.tex_size(),
            self.tooltips.get(),
            self.grid.max_columns(),
            if self.columns.get() == 0 { "(fit)" } else { "" },
            self.window.width(),
            self.window.height(),
            self.renderer.borrow(),
        )
    }

    fn random(&self, below: u32) -> u32 {
        let mut x = self.rng.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng.set(x);
        (x % below as u64) as u32
    }

    // --- tiles -------------------------------------------------------------------

    fn make_factory(self: &Rc<Self>) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let w = Rc::downgrade(self);
        f.connect_setup(move |_, obj| {
            let Some(s) = w.upgrade() else { return };
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let px = s.tile_px.get() as i32;
            let pic = gtk::Picture::new();
            pic.set_content_fit(gtk::ContentFit::Cover);
            pic.set_can_shrink(true);
            pic.set_size_request(px, px);
            pic.add_css_class("tile-ph");
            let label = gtk::Label::new(None);
            label.add_css_class("tile-label");
            label.set_halign(gtk::Align::Start);
            label.set_valign(gtk::Align::End);
            let root = gtk::Overlay::new();
            root.set_child(Some(&pic));
            root.add_overlay(&label);
            li.set_child(Some(&root));
            s.live_tiles.set(s.live_tiles.get() + 1);
        });
        let w = Rc::downgrade(self);
        f.connect_teardown(move |_, _| {
            if let Some(s) = w.upgrade() {
                s.live_tiles.set(s.live_tiles.get() - 1);
            }
        });
        let w = Rc::downgrade(self);
        f.connect_bind(move |_, obj| {
            let Some(s) = w.upgrade() else { return };
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let (pos, root, pic, label) = parts(li);
            label.set_text(&pos.to_string());
            if s.tooltips.get() {
                root.set_tooltip_text(Some(&format!("Item {pos}\nA tooltip like the real tile's")));
            }
            s.bind(pos, &pic);
        });
        let w = Rc::downgrade(self);
        f.connect_unbind(move |_, obj| {
            let Some(s) = w.upgrade() else { return };
            let li = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let (pos, _, pic, _) = parts(li);
            s.unbind(pos, &pic);
        });
        f
    }

    fn bind(&self, pos: u32, pic: &gtk::Picture) {
        self.bound.borrow_mut().insert(pos, pic.downgrade());
        self.loader.want(pos);
        let page = pos / PAGE_SIZE;
        if self.pages_loaded.borrow().contains(&page) {
            self.show_or_request(pos, pic);
        } else {
            pic.set_paintable(None::<&gdk::Paintable>);
            if self.pages_pending.borrow_mut().insert(page) {
                self.loader.push(Job::Page(page));
            }
        }
    }

    fn unbind(&self, pos: u32, pic: &gtk::Picture) {
        self.bound.borrow_mut().remove(&pos);
        self.loader.unwant(pos);
        pic.set_paintable(None::<&gdk::Paintable>);
    }

    fn show_or_request(&self, pos: u32, pic: &gtk::Picture) {
        let size = self.tex_size();
        let k = key(pos, size);
        let cached = self.textures.borrow_mut().get(k);
        match cached {
            Some(t) => pic.set_paintable(Some(&t)),
            None => {
                pic.set_paintable(None::<&gdk::Paintable>);
                if self.thumbs_pending.borrow_mut().insert(k) {
                    self.loader.push(Job::Thumb { pos, size });
                }
            }
        }
    }

    fn bound_pic(&self, pos: u32) -> Option<gtk::Picture> {
        self.bound.borrow().get(&pos).and_then(|w| w.upgrade())
    }

    fn on_done(&self, d: Done) {
        match d {
            Done::Page(page) => {
                self.pages_pending.borrow_mut().remove(&page);
                self.pages_loaded.borrow_mut().insert(page);
                for pos in page * PAGE_SIZE..(page + 1) * PAGE_SIZE {
                    if let Some(pic) = self.bound_pic(pos) {
                        self.show_or_request(pos, &pic);
                    }
                }
            }
            Done::PageSkipped(page) => {
                self.pages_pending.borrow_mut().remove(&page);
                let still = (page * PAGE_SIZE..(page + 1) * PAGE_SIZE)
                    .any(|p| self.bound.borrow().contains_key(&p));
                if still {
                    self.pages_pending.borrow_mut().insert(page);
                    self.loader.push(Job::Page(page));
                }
            }
            Done::Thumb { pos, size, texture } => {
                self.thumbs_pending.borrow_mut().remove(&key(pos, size));
                self.textures.borrow_mut().insert(key(pos, size), texture.clone());
                if size == self.tex_size()
                    && let Some(pic) = self.bound_pic(pos)
                {
                    pic.set_paintable(Some(&texture));
                }
            }
            Done::ThumbSkipped { pos, size } => {
                self.thumbs_pending.borrow_mut().remove(&key(pos, size));
                if size == self.tex_size() && self.bound.borrow().contains_key(&pos) {
                    self.thumbs_pending.borrow_mut().insert(key(pos, size));
                    self.loader.push(Job::Thumb { pos, size });
                }
            }
        }
    }

    /// Bound tiles still showing a placeholder.
    fn waiting(&self) -> usize {
        self.bound
            .borrow()
            .values()
            .filter(|w| w.upgrade().is_some_and(|p| p.paintable().is_none()))
            .count()
    }

    /// (visible bound tiles, of those still showing a placeholder)
    fn visible_waiting(&self) -> (usize, usize) {
        let mut vis = 0;
        let mut waiting = 0;
        for p in self.bound.borrow().values().filter_map(|w| w.upgrade()) {
            // GTK hides off-screen tiles (child-visible false) without moving them,
            // so position says nothing; mapped means GTK is showing it.
            if p.is_mapped() {
                vis += 1;
                if p.paintable().is_none() {
                    waiting += 1;
                }
            }
        }
        (vis, waiting)
    }

    /// Keeps max-columns at what fits the width (mode 0) or at the fixed value. GTK keeps
    /// max-columns × 32 tile widgets alive, so an oversized max-columns costs widgets.
    fn apply_columns(&self) {
        let want = match self.columns.get() {
            0 => {
                let w = self.grid.width().max(1) as u32;
                (w / self.tile_px.get()).max(1)
            }
            n => n,
        };
        if self.grid.max_columns() != want {
            self.grid.set_max_columns(want);
        }
    }

    fn rebuild_tiles(self: &Rc<Self>) {
        let f = self.make_factory();
        self.grid.set_factory(Some(&f));
    }

    fn sel(&self) -> gtk::SelectionModel {
        self.selection.borrow().clone()
    }

    /// A fresh model of `n` items under a fresh selection of the chosen kind.
    fn set_items(self: &Rc<Self>, n: u32) {
        let m = SparseModel::new(n);
        let sel = make_selection(&m, self.gtk_selection.get());
        self.watch_selection(&sel);
        self.grid.set_model(Some(&sel));
        *self.selection.borrow_mut() = sel;
        *self.model.borrow_mut() = m;
        self.spin.set_range(0.0, (n - 1) as f64);
        self.log.line(&format!("items-set {}", self.config()));
    }

    fn watch_selection(self: &Rc<Self>, sel: &gtk::SelectionModel) {
        let w = Rc::downgrade(self);
        sel.connect_selection_changed(move |sel, pos, n| {
            if let Some(s) = w.upgrade() {
                s.log.line(&format!(
                    "selection-changed pos={pos} n={n} selected={} items_alive={}",
                    sel.selection().size(),
                    ITEMS_ALIVE.load(Ordering::Relaxed)
                ));
            }
        });
    }

    // --- measuring -------------------------------------------------------------

    fn start_rec(&self, label: &str) {
        self.frames.borrow_mut().start(label);
    }

    fn stop_rec(&self) {
        let line = self.frames.borrow_mut().stop(self.refresh_hz.get());
        if let Some(line) = line {
            self.log.line(&format!("{line} {}", self.config()));
        }
    }

    fn sample_peaks(&self) {
        let mut f = self.frames.borrow_mut();
        if f.rec.label.is_none() {
            return;
        }
        let r = &mut f.rec;
        r.peak_live_tiles = r.peak_live_tiles.max(self.live_tiles.get());
        r.peak_bound = r.peak_bound.max(self.bound.borrow().len());
        r.peak_items_alive = r.peak_items_alive.max(ITEMS_ALIVE.load(Ordering::Relaxed));
        r.max_queue = r.max_queue.max(self.loader.queued());
    }

    fn update_hud(&self) {
        let rss = rss_kb();
        let (fps, worst) = {
            let mut f = self.frames.borrow_mut();
            let r = std::mem::take(&mut f.rolling);
            if f.rec.label.is_some() {
                f.rec.peak_rss_kb = f.rec.peak_rss_kb.max(rss);
            }
            (r.frames * 2, r.worst_cost_us)
        };
        let rec = self.frames.borrow().rec.label.clone();
        self.hud.set_text(&format!(
            "items {}  tile {}px  live tiles {}  bound {}  waiting {}  item objects {}  \
             item() calls {}  textures {}  queue {}  RSS {:.0} MB  fps {}  worst frame {:.1} ms  \
             selected {}  {}{}",
            self.n(),
            self.tile_px.get(),
            self.live_tiles.get(),
            self.bound.borrow().len(),
            self.waiting(),
            ITEMS_ALIVE.load(Ordering::Relaxed),
            GET_ITEM_CALLS.load(Ordering::Relaxed),
            self.textures.borrow().map.len(),
            self.loader.queued(),
            rss as f64 / 1024.0,
            fps,
            worst as f64 / 1000.0,
            self.sel().selection().size(),
            self.renderer.borrow(),
            rec.map(|r| format!("  ● REC {r}")).unwrap_or_default(),
        ));
    }

    fn snapshot(&self, what: &str) {
        self.log.line(&format!(
            "snapshot {what} live_tiles={} bound={} waiting={} items_alive={} item_calls={} \
             textures={} rss_mb={:.0} selected={} {}",
            self.live_tiles.get(),
            self.bound.borrow().len(),
            self.waiting(),
            ITEMS_ALIVE.load(Ordering::Relaxed),
            GET_ITEM_CALLS.load(Ordering::Relaxed),
            self.textures.borrow().map.len(),
            rss_kb() as f64 / 1024.0,
            self.sel().selection().size(),
            self.config(),
        ));
    }

    // --- scripted scrolling ----------------------------------------------------

    /// A decelerating scroll driven by the frame clock: the stand-in for touchpad
    /// kinetic scrolling (friction > 0), or a constant-speed scroll like a steady
    /// scrollbar drag (friction = 0, ends after `secs`). Counts frames where the
    /// adjustment's value was not what was set on the previous frame, i.e. the view
    /// moved it (a jump).
    async fn drive(self: &Rc<Self>, kind: &'static str, v0: f64, friction: f64, secs: f64) {
        struct M {
            v: f64,
            first_t: Option<i64>,
            last_t: Option<i64>,
            expect: Option<f64>,
            jumps: u32,
            max_jump: f64,
            ticks: u32,
            #[allow(dead_code)]
            wall: Instant,
        }
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let tx = Rc::new(RefCell::new(Some(tx)));
        let tx2 = tx.clone();
        let done = Rc::new(Cell::new(false));
        let done2 = done.clone();
        let m = RefCell::new(M {
            v: v0,
            first_t: None,
            last_t: None,
            expect: None,
            jumps: 0,
            max_jump: 0.0,
            ticks: 0,
            wall: Instant::now(),
        });
        let adj = self.scrolled.vadjustment();
        let start_value = adj.value();
        let w = Rc::downgrade(self);
        self.grid.add_tick_callback(move |_, clock| {
            if tx.borrow().is_none() {
                return glib::ControlFlow::Break;
            }
            let mut m = m.borrow_mut();
            m.ticks += 1;
            let t = clock.frame_time();
            let t0 = *m.first_t.get_or_insert(t);
            let cur = adj.value();
            if let Some(e) = m.expect {
                let d = (cur - e).abs();
                if d > 2.0 {
                    m.jumps += 1;
                    m.max_jump = m.max_jump.max(d);
                }
            }
            let dt = m.last_t.map(|l| (t - l) as f64 / 1e6).unwrap_or(0.0);
            m.last_t = Some(t);
            m.v *= (-friction * dt).exp();
            let max = adj.upper() - adj.page_size();
            let target = (cur + m.v * dt).clamp(adj.lower(), max);
            adj.set_value(target);
            m.expect = Some(adj.value());
            let el = (t - t0) as f64 / 1e6;
            let ended = (friction > 0.0 && m.v.abs() < 30.0)
                || (friction == 0.0 && el >= secs)
                || (m.v < 0.0 && target <= adj.lower())
                || (m.v > 0.0 && target >= max);
            if !ended {
                return glib::ControlFlow::Continue;
            }
            if let Some(s) = w.upgrade() {
                s.log.line(&format!(
                    "{kind} v0={v0:.0} friction={friction} secs={el:.2} ticks={} distance_px={:.0} \
                     jumps={} max_jump_px={:.0} {}",
                    m.ticks,
                    adj.value() - start_value,
                    m.jumps,
                    m.max_jump,
                    s.config()
                ));
            }
            done2.set(true);
            if let Some(tx) = tx.borrow_mut().take() {
                let _ = tx.send(());
            }
            glib::ControlFlow::Break
        });
        // Without frames (window hidden, screen blanked) the tick never runs; give up.
        let w = Rc::downgrade(self);
        let watchdog = glib::timeout_add_local_once(Duration::from_secs(30), move || {
            if let Some(s) = w.upgrade() {
                s.log.line(&format!(
                    "{kind} STALLED: no frames for 30 s (window hidden or screen blanked?)"
                ));
            }
            if let Some(tx) = tx2.borrow_mut().take() {
                let _ = tx.send(());
            }
        });
        let _ = rx.await;
        if done.get() {
            watchdog.remove();
        }
    }

    async fn fling(self: &Rc<Self>, v0: f64, friction: f64) {
        self.drive("fling", v0, friction, 0.0).await
    }

    async fn sweep(self: &Rc<Self>, speed: f64, secs: f64) {
        self.drive("sweep", speed, 0.0, secs).await
    }

    /// Waits until no bound tile shows a placeholder; returns how long that took.
    async fn wait_filled(&self, limit: Duration) -> Option<Duration> {
        let t0 = Instant::now();
        loop {
            glib::timeout_future(Duration::from_millis(8)).await;
            if self.waiting() == 0 && !self.bound.borrow().is_empty() {
                return Some(t0.elapsed());
            }
            if t0.elapsed() > limit {
                return None;
            }
        }
    }

    /// Jumps, then reports when the visible tiles and when all bound tiles had textures.
    async fn jump(&self, pos: u32) {
        let t0 = Instant::now();
        self.grid
            .scroll_to(pos, gtk::ListScrollFlags::NONE, None::<gtk::ScrollInfo>);
        let mut visible_ms = None;
        let mut all_ms = None;
        let mut vis_n = 0;
        while t0.elapsed() < Duration::from_secs(10) {
            glib::timeout_future(Duration::from_millis(8)).await;
            let (vis, vw) = self.visible_waiting();
            if visible_ms.is_none() && vis > 0 && vw == 0 {
                visible_ms = Some(t0.elapsed().as_millis());
                vis_n = vis;
            }
            if self.waiting() == 0 && !self.bound.borrow().is_empty() {
                all_ms = Some(t0.elapsed().as_millis());
                break;
            }
        }
        let f = |x: Option<u128>| x.map_or_else(|| "timeout".into(), |v| v.to_string());
        self.log.line(&format!(
            "jump to={pos} visible_filled_ms={} visible_tiles={vis_n} all_bound_filled_ms={} bound={} {}",
            f(visible_ms),
            f(all_ms),
            self.bound.borrow().len(),
            self.config()
        ));
    }

    /// Select all, select half, clear, for both selection kinds at 100k and 1M.
    async fn select_bench(self: Rc<Self>) {
        for gtk_multi in [false, true] {
            for n in [100_000, 1_000_000] {
                self.gtk_selection.set(gtk_multi);
                self.set_items(n);
                glib::timeout_future(Duration::from_millis(400)).await;
                let sel = self.sel();
                let (rss0, a0) = (rss_kb(), ITEMS_ALIVE.load(Ordering::Relaxed));
                let t0 = Instant::now();
                sel.select_all();
                let ms_all = t0.elapsed().as_secs_f64() * 1000.0;
                let (rss1, a1) = (rss_kb(), ITEMS_ALIVE.load(Ordering::Relaxed));
                glib::timeout_future(Duration::from_millis(200)).await;
                let t0 = Instant::now();
                sel.select_range(n / 4, n / 2, true);
                let ms_range = t0.elapsed().as_secs_f64() * 1000.0;
                let t0 = Instant::now();
                sel.unselect_all();
                let ms_none = t0.elapsed().as_secs_f64() * 1000.0;
                glib::timeout_future(Duration::from_millis(200)).await;
                self.log.line(&format!(
                    "select-bench select_all_ms={ms_all:.1} items_alive_before={a0} after={a1} \
                     rss_delta_mb={:.0} select_half_ms={ms_range:.1} unselect_all_ms={ms_none:.1} \
                     items_alive_end={} rss_end_mb={:.0} {}",
                    (rss1 as f64 - rss0 as f64) / 1024.0,
                    ITEMS_ALIVE.load(Ordering::Relaxed),
                    rss_kb() as f64 / 1024.0,
                    self.config()
                ));
            }
        }
    }

    async fn benchmark(self: Rc<Self>) {
        if self.busy.replace(true) {
            return;
        }
        self.log.line(&format!("bench-begin {}", self.config()));
        self.jump(0).await;
        self.snapshot("at-rest-top");

        for (name, v0, fr) in [
            ("bench-fling-down", 6000.0, 2.0),
            ("bench-fling-up", -6000.0, 2.0),
            ("bench-fling-fast-down", 40000.0, 1.0),
        ] {
            self.start_rec(name);
            self.fling(v0, fr).await;
            glib::timeout_future(Duration::from_millis(300)).await;
            self.stop_rec();
        }
        self.wait_filled(Duration::from_secs(5)).await;
        self.snapshot("after-flings");

        self.start_rec("bench-sweep");
        self.sweep(60000.0, 4.0).await;
        self.stop_rec();
        self.wait_filled(Duration::from_secs(5)).await;
        self.snapshot("after-sweep");

        self.start_rec("bench-jumps");
        for _ in 0..10 {
            let pos = self.random(self.n());
            self.jump(pos).await;
            glib::timeout_future(Duration::from_millis(200)).await;
        }
        self.stop_rec();
        self.snapshot("after-jumps");

        let rss0 = rss_kb();
        let t0 = Instant::now();
        self.sel().select_all();
        let sel_ms = t0.elapsed().as_secs_f64() * 1000.0;
        glib::timeout_future(Duration::from_millis(300)).await;
        self.log.line(&format!(
            "select-all call_ms={sel_ms:.2} selected={} items_alive={} rss_delta_mb={:.1} {}",
            self.sel().selection().size(),
            ITEMS_ALIVE.load(Ordering::Relaxed),
            (rss_kb() as f64 - rss0 as f64) / 1024.0,
            self.config()
        ));
        self.start_rec("bench-sweep-all-selected");
        self.sweep(60000.0, 3.0).await;
        self.stop_rec();
        let t0 = Instant::now();
        let a = self.random(self.n() / 2);
        self.sel().select_range(a, self.n() / 2, true);
        self.log.line(&format!(
            "select-range from={a} count={} call_ms={:.2} selected={}",
            self.n() / 2,
            t0.elapsed().as_secs_f64() * 1000.0,
            self.sel().selection().size()
        ));
        let t0 = Instant::now();
        self.sel().unselect_all();
        self.log.line(&format!(
            "unselect-all call_ms={:.2}",
            t0.elapsed().as_secs_f64() * 1000.0
        ));
        self.snapshot("bench-end");
        self.log.line("bench-end");
        self.busy.set(false);
    }
}

fn make_selection(m: &SparseModel, gtk_multi: bool) -> gtk::SelectionModel {
    if gtk_multi {
        gtk::MultiSelection::new(Some(m.clone())).upcast()
    } else {
        BitsetSelection::new(m).upcast()
    }
}

fn parts(li: &gtk::ListItem) -> (u32, gtk::Overlay, gtk::Picture, gtk::Label) {
    let item = li.item().and_downcast::<TileItem>().expect("item");
    let root = li.child().and_downcast::<gtk::Overlay>().expect("root");
    let pic = root.child().and_downcast::<gtk::Picture>().expect("picture");
    let label = root.last_child().and_downcast::<gtk::Label>().expect("label");
    (item.position(), root, pic, label)
}

fn build(app: &adw::Application, args: &Args) -> Rc<Spike> {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().unwrap(),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let model = SparseModel::new(args.items);
    let selection = make_selection(&model, args.gtk_selection);
    let grid = gtk::GridView::new(Some(selection.clone()), None::<gtk::ListItemFactory>);
    grid.set_max_columns(if args.columns == 0 { 7 } else { args.columns });
    grid.set_min_columns(1);
    grid.set_enable_rubberband(true);
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&grid)
        .vexpand(true)
        .build();

    // Controls.
    let items_dd = gtk::DropDown::from_strings(&["10k items", "100k items", "1M items"]);
    items_dd.set_selected(ITEM_CHOICES.iter().position(|&n| n == args.items).unwrap_or(1) as u32);
    let tile_dd = gtk::DropDown::from_strings(&["128 px", "256 px", "384 px", "512 px"]);
    tile_dd.set_selected(TILE_CHOICES.iter().position(|&n| n == args.tile).unwrap_or(1) as u32);
    let cols_dd = gtk::DropDown::from_strings(&["columns: fit", "columns: 7 (GTK default)", "columns: 64"]);
    cols_dd.set_selected(match args.columns { 0 => 0, 7 => 1, _ => 2 });
    let sel_dd = gtk::DropDown::from_strings(&["selection: own bitset", "selection: GtkMultiSelection"]);
    sel_dd.set_selected(args.gtk_selection as u32);
    let tips = gtk::Switch::new();
    tips.set_active(args.tooltips);
    tips.set_valign(gtk::Align::Center);
    let spin = gtk::SpinButton::with_range(0.0, (args.items - 1) as f64, 1.0);
    spin.set_width_chars(8);
    let go = gtk::Button::with_label("Jump");
    let rand = gtk::Button::with_label("Random jump");
    let fling_down = gtk::Button::with_label("Fling ↓");
    let fling_up = gtk::Button::with_label("Fling ↑");
    let sel_all = gtk::Button::with_label("Select all");
    let sel_none = gtk::Button::with_label("Clear selection");
    let test_choice = gtk::DropDown::from_strings(&MANUAL_TESTS);
    let record = gtk::ToggleButton::with_label("Record");
    let snap = gtk::Button::with_label("Snapshot");
    let bench = gtk::Button::with_label("Run benchmark");
    bench.add_css_class("suggested-action");

    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bar.set_margin_start(6);
    bar.set_margin_end(6);
    bar.set_margin_top(4);
    bar.set_margin_bottom(4);
    for w in [
        items_dd.upcast_ref::<gtk::Widget>(),
        tile_dd.upcast_ref(),
        cols_dd.upcast_ref(),
        sel_dd.upcast_ref(),
        gtk::Label::new(Some("Tooltips")).upcast_ref(),
        tips.upcast_ref(),
        gtk::Separator::new(gtk::Orientation::Vertical).upcast_ref(),
        spin.upcast_ref(),
        go.upcast_ref(),
        rand.upcast_ref(),
        fling_down.upcast_ref(),
        fling_up.upcast_ref(),
        gtk::Separator::new(gtk::Orientation::Vertical).upcast_ref(),
        sel_all.upcast_ref(),
        sel_none.upcast_ref(),
        gtk::Separator::new(gtk::Orientation::Vertical).upcast_ref(),
        test_choice.upcast_ref(),
        record.upcast_ref(),
        snap.upcast_ref(),
        bench.upcast_ref(),
    ] {
        bar.append(w);
    }

    let hud = gtk::Label::new(None);
    hud.add_css_class("hud");
    hud.set_xalign(0.0);
    hud.set_selectable(true);
    hud.set_wrap(true);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.add_top_bar(&bar);
    toolbar.set_content(Some(&scrolled));
    toolbar.add_bottom_bar(&hud);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Grid spike")
        .default_width(1600)
        .default_height(1000)
        .content(&toolbar)
        .build();

    let (loader, mut rx) = Loader::start(
        args.connections,
        Delays {
            page: Duration::from_millis(args.page_ms),
            thumb: Duration::from_millis(args.thumb_ms),
        },
    );

    let s = Rc::new(Spike {
        window: window.clone(),
        scrolled,
        grid: grid.clone(),
        selection: RefCell::new(selection.clone()),
        gtk_selection: Cell::new(args.gtk_selection),
        model: RefCell::new(model),
        loader,
        log: Log::new(args.log.clone()),
        frames: RefCell::new(Frames::new()),
        hud,
        spin: spin.clone(),
        test_choice: test_choice.clone(),
        record: record.clone(),
        tile_px: Cell::new(args.tile),
        tooltips: Cell::new(args.tooltips),
        live_tiles: Cell::new(0),
        bound: RefCell::default(),
        pages_loaded: RefCell::default(),
        pages_pending: RefCell::default(),
        thumbs_pending: RefCell::default(),
        textures: RefCell::new(TexCache {
            map: HashMap::new(),
            tick: 0,
            cap: args.tex_cache,
        }),
        refresh_hz: Cell::new(60.0),
        renderer: RefCell::new(String::from("?")),
        rng: Cell::new(0x9E37_79B9_7F4A_7C15),
        busy: Cell::new(false),
        columns: Cell::new(args.columns),
    });
    s.rebuild_tiles();

    // Results from the loader cross to the main loop here.
    let w = Rc::downgrade(&s);
    glib::spawn_future_local(async move {
        while let Some(d) = rx.recv().await {
            let Some(s) = w.upgrade() else { return };
            s.on_done(d);
            while let Ok(d) = rx.try_recv() {
                s.on_done(d);
            }
        }
    });

    // Controls.
    let w = Rc::downgrade(&s);
    items_dd.connect_selected_notify(move |dd| {
        if let Some(s) = w.upgrade() {
            s.set_items(ITEM_CHOICES[dd.selected() as usize]);
        }
    });
    let w = Rc::downgrade(&s);
    tile_dd.connect_selected_notify(move |dd| {
        if let Some(s) = w.upgrade() {
            s.tile_px.set(TILE_CHOICES[dd.selected() as usize]);
            s.apply_columns();
            s.rebuild_tiles();
            s.log.line(&format!("tile-set {}", s.config()));
        }
    });
    let w = Rc::downgrade(&s);
    sel_dd.connect_selected_notify(move |dd| {
        if let Some(s) = w.upgrade() {
            s.gtk_selection.set(dd.selected() == 1);
            s.set_items(s.n());
        }
    });
    let w = Rc::downgrade(&s);
    cols_dd.connect_selected_notify(move |dd| {
        if let Some(s) = w.upgrade() {
            s.columns.set([0, 7, 64][dd.selected() as usize]);
            s.apply_columns();
            s.log.line(&format!("columns-set {}", s.config()));
        }
    });
    let w = Rc::downgrade(&s);
    tips.connect_active_notify(move |sw| {
        if let Some(s) = w.upgrade() {
            s.tooltips.set(sw.is_active());
            s.rebuild_tiles();
            s.log.line(&format!("tooltips-set {}", s.config()));
        }
    });
    let w = Rc::downgrade(&s);
    go.connect_clicked(move |_| {
        if let Some(s) = w.upgrade() {
            let pos = s.spin.value_as_int().max(0) as u32;
            glib::spawn_future_local(async move { s.jump(pos).await });
        }
    });
    let w = Rc::downgrade(&s);
    rand.connect_clicked(move |_| {
        if let Some(s) = w.upgrade() {
            let pos = s.random(s.n());
            s.spin.set_value(pos as f64);
            glib::spawn_future_local(async move { s.jump(pos).await });
        }
    });
    for (b, v0) in [(&fling_down, 6000.0), (&fling_up, -6000.0)] {
        let w = Rc::downgrade(&s);
        b.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                glib::spawn_future_local(async move { s.fling(v0, 2.0).await });
            }
        });
    }
    let w = Rc::downgrade(&s);
    sel_all.connect_clicked(move |_| {
        if let Some(s) = w.upgrade() {
            let rss0 = rss_kb();
            let t0 = Instant::now();
            s.sel().select_all();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            s.log.line(&format!(
                "select-all call_ms={ms:.2} selected={} items_alive={} rss_delta_mb_now={:.1} {}",
                s.sel().selection().size(),
                ITEMS_ALIVE.load(Ordering::Relaxed),
                (rss_kb() as f64 - rss0 as f64) / 1024.0,
                s.config()
            ));
        }
    });
    let w = Rc::downgrade(&s);
    sel_none.connect_clicked(move |_| {
        if let Some(s) = w.upgrade() {
            let t0 = Instant::now();
            s.sel().unselect_all();
            s.log.line(&format!(
                "unselect-all call_ms={:.2}",
                t0.elapsed().as_secs_f64() * 1000.0
            ));
        }
    });
    s.watch_selection(&selection);
    let w = Rc::downgrade(&s);
    record.connect_toggled(move |b| {
        if let Some(s) = w.upgrade() {
            if b.is_active() {
                let name = MANUAL_TESTS[s.test_choice.selected() as usize];
                s.snapshot(&format!("before-{name}"));
                s.start_rec(name);
                b.set_label("Stop");
            } else {
                s.stop_rec();
                s.snapshot("after-recording");
                b.set_label("Record");
            }
        }
    });
    let w = Rc::downgrade(&s);
    snap.connect_clicked(move |_| {
        if let Some(s) = w.upgrade() {
            s.snapshot("manual");
        }
    });
    let w = Rc::downgrade(&s);
    bench.connect_clicked(move |_| {
        if let Some(s) = w.upgrade() {
            glib::spawn_future_local(s.benchmark());
        }
    });

    // Frame measurement and environment, once the window has a surface.
    let w = Rc::downgrade(&s);
    window.connect_realize(move |win| {
        let Some(s) = w.upgrade() else { return };
        let clock = win.frame_clock().expect("frame clock");
        let w2 = Rc::downgrade(&s);
        clock.connect_flush_events(move |c| {
            if let Some(s) = w2.upgrade() {
                s.frames.borrow_mut().frame_begin(c.frame_counter(), true);
            }
        });
        let w2 = Rc::downgrade(&s);
        clock.connect_before_paint(move |c| {
            if let Some(s) = w2.upgrade() {
                s.frames.borrow_mut().frame_begin(c.frame_counter(), false);
            }
        });
        let w2 = Rc::downgrade(&s);
        clock.connect_after_paint(move |c| {
            if let Some(s) = w2.upgrade() {
                s.frames.borrow_mut().frame_end(c.frame_counter());
                s.sample_peaks();
            }
        });
    });
    let w: Weak<Spike> = Rc::downgrade(&s);
    let bench_at_start = args.bench;
    let quit_after = args.quit_after_bench;
    let select_bench = args.select_bench;
    window.connect_map(move |win| {
        let Some(s) = w.upgrade() else { return };
        if let Some(r) = win.renderer() {
            *s.renderer.borrow_mut() = r.type_().name().to_string();
        }
        if let Some(surface) = win.surface()
            && let Some(mon) = WidgetExt::display(win).monitor_at_surface(&surface)
        {
            let hz = mon.refresh_rate() as f64 / 1000.0;
            if hz > 1.0 {
                s.refresh_hz.set(hz);
            }
            let g = mon.geometry();
            s.log.line(&format!(
                "start monitor={}x{} scale={} refresh_hz={hz:.2} gtk={}.{}.{} adw={}.{}.{} {}",
                g.width(),
                g.height(),
                mon.scale(),
                gtk::major_version(),
                gtk::minor_version(),
                gtk::micro_version(),
                adw::major_version(),
                adw::minor_version(),
                adw::micro_version(),
                s.config()
            ));
        }
        if select_bench {
            let s2 = s.clone();
            let app = win.application();
            glib::spawn_future_local(async move {
                glib::timeout_future(Duration::from_millis(1000)).await;
                s2.select_bench().await;
                if let Some(app) = app {
                    app.quit();
                }
            });
        }
        if bench_at_start {
            let s2 = s.clone();
            let app = win.application();
            glib::spawn_future_local(async move {
                glib::timeout_future(Duration::from_millis(1500)).await;
                s2.clone().benchmark().await;
                if quit_after && let Some(app) = app {
                    app.quit();
                }
            });
        }
    });

    let w = Rc::downgrade(&s);
    glib::timeout_add_local(Duration::from_millis(500), move || match w.upgrade() {
        Some(s) => {
            s.apply_columns();
            s.update_hud();
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });

    let _ = &s.record;
    if args.maximize {
        window.maximize();
    }
    window.present();
    s
}

fn main() -> glib::ExitCode {
    let args = parse_args();
    let app = adw::Application::builder()
        .application_id("dev.beaw.Hoard.GridSpike")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let keep: Rc<RefCell<Option<Rc<Spike>>>> = Rc::default();
    let k = keep.clone();
    app.connect_activate(move |app| {
        *k.borrow_mut() = Some(build(app, &args));
    });
    app.run_with_args(&["grid-spike"])
}
