//! Simulated server: metadata pages and thumbnails, produced on a tokio runtime off the
//! main thread. Jobs are taken newest first and skipped if nothing on screen still wants
//! them, which is what keeps a fast scroll from queueing work for tiles long gone.

use gtk::gdk;
use gtk::glib;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

pub const PAGE_SIZE: u32 = 200;

#[derive(Clone, Copy, Debug)]
pub enum Job {
    Page(u32),
    Thumb { pos: u32, size: u32 },
}

pub enum Done {
    Page(u32),
    PageSkipped(u32),
    Thumb { pos: u32, size: u32, texture: gdk::Texture },
    ThumbSkipped { pos: u32, size: u32 },
}

#[derive(Clone, Copy)]
pub struct Delays {
    pub page: Duration,
    pub thumb: Duration,
}

struct Shared {
    queue: Mutex<Vec<Job>>,
    notify: Notify,
    wanted: Mutex<HashSet<u32>>,
}

pub struct Loader {
    shared: Arc<Shared>,
    _runtime: tokio::runtime::Runtime,
}

impl Loader {
    pub fn start(connections: usize, delays: Delays) -> (Self, mpsc::UnboundedReceiver<Done>) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("spike-loader")
            .enable_time()
            .build()
            .expect("tokio runtime");
        let shared = Arc::new(Shared {
            queue: Mutex::new(Vec::new()),
            notify: Notify::new(),
            wanted: Mutex::new(HashSet::new()),
        });
        let (tx, rx) = mpsc::unbounded_channel();
        for _ in 0..connections {
            let shared = shared.clone();
            let tx = tx.clone();
            runtime.spawn(async move { worker(shared, tx, delays).await });
        }
        (
            Loader {
                shared,
                _runtime: runtime,
            },
            rx,
        )
    }

    pub fn push(&self, job: Job) {
        self.shared.queue.lock().unwrap().push(job);
        self.shared.notify.notify_one();
    }

    pub fn want(&self, pos: u32) {
        self.shared.wanted.lock().unwrap().insert(pos);
    }

    pub fn unwant(&self, pos: u32) {
        self.shared.wanted.lock().unwrap().remove(&pos);
    }

    pub fn queued(&self) -> usize {
        self.shared.queue.lock().unwrap().len()
    }
}

async fn worker(shared: Arc<Shared>, tx: mpsc::UnboundedSender<Done>, delays: Delays) {
    loop {
        let job = shared.queue.lock().unwrap().pop();
        let Some(job) = job else {
            shared.notify.notified().await;
            continue;
        };
        let done = match job {
            Job::Page(page) => {
                let start = page * PAGE_SIZE;
                let wanted = {
                    let w = shared.wanted.lock().unwrap();
                    (start..start + PAGE_SIZE).any(|p| w.contains(&p))
                };
                if wanted {
                    tokio::time::sleep(delays.page).await;
                    Done::Page(page)
                } else {
                    Done::PageSkipped(page)
                }
            }
            Job::Thumb { pos, size } => {
                if shared.wanted.lock().unwrap().contains(&pos) {
                    tokio::time::sleep(delays.thumb).await;
                    Done::Thumb {
                        pos,
                        size,
                        texture: make_texture(pos, size),
                    }
                } else {
                    Done::ThumbSkipped { pos, size }
                }
            }
        };
        if tx.send(done).is_err() {
            return;
        }
        // Let other connections run between jobs.
        tokio::task::yield_now().await;
    }
}

/// A distinct `size`×`size` RGBA image for each position: a hue from the position, a
/// gradient and a stripe pattern, so no two tiles share pixels.
fn make_texture(pos: u32, size: u32) -> gdk::Texture {
    let s = size as usize;
    let mut px = vec![0u8; s * s * 4];
    let hue = (pos as f32 * 0.618_034).fract();
    let (r0, g0, b0) = hsv(hue, 0.55, 0.85);
    let stripe = 8 + (pos % 24) as usize;
    for y in 0..s {
        for x in 0..s {
            let shade = 0.6 + 0.4 * (x + y) as f32 / (2 * s) as f32;
            let band = if ((x + 2 * y) / stripe) % 2 == 0 { 1.0 } else { 0.82 };
            let k = shade * band;
            let i = (y * s + x) * 4;
            px[i] = (r0 * k * 255.0) as u8;
            px[i + 1] = (g0 * k * 255.0) as u8;
            px[i + 2] = (b0 * k * 255.0) as u8;
            px[i + 3] = 255;
        }
    }
    let bytes = glib::Bytes::from_owned(px);
    gdk::MemoryTexture::new(
        size as i32,
        size as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &bytes,
        s * 4,
    )
    .into()
}

fn hsv(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}
