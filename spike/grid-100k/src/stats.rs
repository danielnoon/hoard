//! Frame measurements and the log file.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

/// Per-frame main-thread cost (flush-events to after-paint) and the interval between
/// consecutive frames, collected while a recording runs.
#[derive(Default)]
pub struct Recorder {
    pub label: Option<String>,
    started: Option<Instant>,
    costs_us: Vec<u64>,
    intervals_us: Vec<u64>,
    pub peak_live_tiles: usize,
    pub peak_items_alive: usize,
    pub peak_bound: usize,
    pub peak_rss_kb: u64,
    pub max_queue: usize,
}

/// Rolling numbers for the on-screen overlay, reset every second.
#[derive(Default)]
pub struct Rolling {
    pub frames: u32,
    pub worst_cost_us: u64,
}

pub struct Frames {
    frame_start: Option<(i64, Instant)>,
    last_end: Option<Instant>,
    pub rec: Recorder,
    pub rolling: Rolling,
}

impl Frames {
    pub fn new() -> Self {
        Frames {
            frame_start: None,
            last_end: None,
            rec: Recorder::default(),
            rolling: Rolling::default(),
        }
    }

    /// Called from flush-events (which runs only when input is pending, sometimes in a
    /// frame that never paints) with `flush` true, and from before-paint. The frame
    /// starts at the earliest of those in the same frame (by frame counter); a start
    /// left over from an earlier frame is discarded.
    pub fn frame_begin(&mut self, counter: i64, flush: bool) {
        match self.frame_start {
            Some((c, _)) if c == counter && !flush => {}
            _ => self.frame_start = Some((counter, Instant::now())),
        }
    }

    pub fn frame_end(&mut self, counter: i64) {
        let now = Instant::now();
        let cost = self
            .frame_start
            .take()
            .filter(|(c, _)| *c == counter)
            .map(|(_, s)| now.duration_since(s).as_micros() as u64);
        let interval = self
            .last_end
            .map(|l| now.duration_since(l).as_micros() as u64);
        self.last_end = Some(now);
        if let Some(c) = cost {
            self.rolling.frames += 1;
            self.rolling.worst_cost_us = self.rolling.worst_cost_us.max(c);
            if self.rec.label.is_some() {
                self.rec.costs_us.push(c);
            }
        }
        if let Some(i) = interval
            && self.rec.label.is_some()
            && i < 250_000
        {
            // Longer gaps are idle time between inputs, not slow frames.
            self.rec.intervals_us.push(i);
        }
    }

    pub fn start(&mut self, label: &str) {
        self.rec = Recorder {
            label: Some(label.to_owned()),
            started: Some(Instant::now()),
            ..Default::default()
        };
    }

    /// Ends the recording and returns its summary line, or None if none was running.
    pub fn stop(&mut self, refresh_hz: f64) -> Option<String> {
        let label = self.rec.label.take()?;
        let secs = self
            .rec
            .started
            .map(|s| s.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        let budget_us = (1_000_000.0 / refresh_hz) as u64;
        let mut costs = std::mem::take(&mut self.rec.costs_us);
        let mut ints = std::mem::take(&mut self.rec.intervals_us);
        costs.sort_unstable();
        ints.sort_unstable();
        let over_budget = costs.iter().filter(|&&c| c > budget_us).count();
        let missed = ints.iter().filter(|&&i| i > budget_us * 3 / 2).count();
        Some(format!(
            "summary test={label} secs={secs:.1} frames={} refresh_hz={refresh_hz:.1} \
             cost_ms[p50={} p95={} p99={} max={}] over_budget={over_budget} \
             interval_ms[p50={} p95={} p99={} max={}] intervals_over_1.5x={missed} \
             peak_live_tiles={} peak_bound={} peak_items_alive={} peak_rss_mb={:.0} max_queue={}",
            costs.len(),
            ms(pct(&costs, 50.0)),
            ms(pct(&costs, 95.0)),
            ms(pct(&costs, 99.0)),
            ms(costs.last().copied().unwrap_or(0)),
            ms(pct(&ints, 50.0)),
            ms(pct(&ints, 95.0)),
            ms(pct(&ints, 99.0)),
            ms(ints.last().copied().unwrap_or(0)),
            self.rec.peak_live_tiles,
            self.rec.peak_bound,
            self.rec.peak_items_alive,
            self.rec.peak_rss_kb as f64 / 1024.0,
            self.rec.max_queue,
        ))
    }
}

fn pct(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((p / 100.0) * (sorted.len() - 1) as f64).round() as usize;
    sorted[idx]
}

fn ms(us: u64) -> String {
    format!("{:.2}", us as f64 / 1000.0)
}

pub fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

pub struct Log {
    path: PathBuf,
}

impl Log {
    pub fn new(path: PathBuf) -> Self {
        Log { path }
    }

    pub fn line(&self, text: &str) {
        let stamp = gtk::glib::DateTime::now_local()
            .ok()
            .and_then(|d| d.format("%Y-%m-%dT%H:%M:%S").ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let line = format!("{stamp} {text}");
        println!("{line}");
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(f, "{line}");
        }
    }
}
