//! The frame meter, on with `HOARD_FRAME_STATS` set (issue #18; docs/design/gnome.md,
//! Grid): each frame of the window is timed on the main thread from its `before-paint`
//! to its `after-paint`, and at the end of each second in which frames were drawn a line
//! goes to standard error with the frame count, the cost at the median and p95, the frames over
//! budget, the longest interval between frames and the tile widgets alive.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use super::tile;

/// A frame's budget at 60 Hz.
pub const BUDGET: Duration = Duration::from_micros(16_700);

/// How often a line is printed while frames are drawn; frames further apart than this
/// start a new period, so that idle time is not counted as an interval.
const PERIOD: Duration = Duration::from_secs(1);

/// Whether the meter is asked for.
pub fn wanted() -> bool {
    std::env::var_os("HOARD_FRAME_STATS").is_some()
}

/// A period's frames, measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub frames: usize,
    pub median: Duration,
    pub p95: Duration,
    pub over_budget: usize,
    pub longest_interval: Duration,
}

impl Stats {
    /// The line printed, with the tile widgets alive.
    pub fn line(&self, tiles: usize) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        format!(
            "hoard-gnome: frames {}, cost median {:.1} ms, p95 {:.1} ms, {} over {:.1} ms, \
             longest interval {:.1} ms, {} tile widgets",
            self.frames,
            ms(self.median),
            ms(self.p95),
            self.over_budget,
            ms(BUDGET),
            ms(self.longest_interval),
            tiles
        )
    }
}

/// The statistics of frames that cost `costs`, `intervals` apart.
pub fn stats(costs: &[Duration], intervals: &[Duration]) -> Stats {
    let mut sorted = costs.to_vec();
    sorted.sort_unstable();
    // The nearest rank.
    let rank = |p: f64| {
        let index = (p * sorted.len() as f64).ceil() as usize;
        sorted
            .get(index.saturating_sub(1))
            .copied()
            .unwrap_or_default()
    };
    Stats {
        frames: costs.len(),
        median: rank(0.5),
        p95: rank(0.95),
        over_budget: costs.iter().filter(|cost| **cost > BUDGET).count(),
        longest_interval: intervals.iter().max().copied().unwrap_or_default(),
    }
}

/// The frames of the period under way, fed the times frames begin and end.
#[derive(Default)]
pub struct Meter {
    period_start: Option<Instant>,
    last_begin: Option<Instant>,
    frame_begin: Option<Instant>,
    costs: Vec<Duration>,
    intervals: Vec<Duration>,
}

impl Meter {
    /// A frame begins at `now`: the last period's statistics once it has lasted a
    /// period.
    pub fn begin(&mut self, now: Instant) -> Option<Stats> {
        let mut ended = None;
        let idle = self
            .last_begin
            .is_none_or(|last| now.duration_since(last) > PERIOD);
        let full = self
            .period_start
            .is_none_or(|start| now.duration_since(start) >= PERIOD);
        if idle || full {
            if !self.costs.is_empty() {
                ended = Some(stats(&self.costs, &self.intervals));
            }
            self.costs.clear();
            self.intervals.clear();
            self.period_start = Some(now);
        } else if let Some(last) = self.last_begin {
            self.intervals.push(now.duration_since(last));
        }
        self.last_begin = Some(now);
        self.frame_begin = Some(now);
        ended
    }

    /// When the period under way started: a period's end is checked a period after.
    pub fn started(&self) -> Option<Instant> {
        self.period_start
    }

    /// The time is `now`, with no frame begun: the period's statistics, if it has
    /// lasted a period, so that the last one of a scroll is told when its second ends.
    pub fn tick(&mut self, now: Instant) -> Option<Stats> {
        let start = self.period_start?;
        if now.duration_since(start) < PERIOD {
            return None;
        }
        self.period_start = None;
        let ended = (!self.costs.is_empty()).then(|| stats(&self.costs, &self.intervals));
        self.costs.clear();
        self.intervals.clear();
        ended
    }

    /// The frame begun last has been painted at `now`.
    pub fn end(&mut self, now: Instant) {
        if let Some(begin) = self.frame_begin.take() {
            self.costs.push(now.duration_since(begin));
        }
    }
}

/// Times the frames of `window` once it is realized, and prints each period's line.
pub fn install(window: &impl IsA<gtk::Widget>) {
    let meter = Rc::new(RefCell::new(Meter::default()));
    let connect = move |widget: &gtk::Widget| {
        let Some(clock) = widget.frame_clock() else {
            return;
        };
        clock.connect_before_paint({
            let meter = meter.clone();
            move |_| {
                let (stats, started) = {
                    let mut meter = meter.borrow_mut();
                    let before = meter.started();
                    let stats = meter.begin(Instant::now());
                    (stats, meter.started().filter(|now| Some(*now) != before))
                };
                if let Some(stats) = stats {
                    eprintln!("{}", stats.line(tile::widgets()));
                }
                // A period began: its line is printed when its second ends, though no
                // frame comes after it.
                if started.is_some() {
                    let meter = Rc::downgrade(&meter);
                    glib::timeout_add_local_once(PERIOD, move || {
                        let Some(meter) = meter.upgrade() else { return };
                        let stats = meter.borrow_mut().tick(Instant::now());
                        if let Some(stats) = stats {
                            eprintln!("{}", stats.line(tile::widgets()));
                        }
                    });
                }
            }
        });
        let meter = meter.clone();
        clock.connect_after_paint(move |_| meter.borrow_mut().end(Instant::now()));
    };
    let widget = window.as_ref();
    if widget.is_realized() {
        connect(widget);
    } else {
        widget.connect_realize(move |widget| connect(widget));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_statistics_of_a_period() {
        let costs: Vec<_> = (1..=20).map(ms).collect();
        let stats = stats(&costs, &[ms(16), ms(40), ms(17)]);
        assert_eq!(
            stats,
            Stats {
                frames: 20,
                median: ms(10),
                p95: ms(19),
                over_budget: 4,
                longest_interval: ms(40),
            }
        );
        assert_eq!(
            stats.line(418),
            "hoard-gnome: frames 20, cost median 10.0 ms, p95 19.0 ms, 4 over 16.7 ms, \
             longest interval 40.0 ms, 418 tile widgets"
        );
    }

    #[test]
    fn a_line_comes_once_a_period_while_frames_are_drawn() {
        let start = Instant::now();
        let at = |n: u64| start + ms(n);
        let mut meter = Meter::default();
        let mut lines = Vec::new();
        // Sixty frames 17 ms apart, each costing 2 ms.
        for frame in 0..=60u64 {
            if let Some(stats) = meter.begin(at(frame * 17)) {
                lines.push(stats);
            }
            meter.end(at(frame * 17 + 2));
        }
        assert_eq!(lines.len(), 1);
        let first = &lines[0];
        assert_eq!(first.frames, 59);
        assert_eq!(first.median, ms(2));
        assert_eq!(first.longest_interval, ms(17));
        // Idle for a while: the gap is not an interval, and the frames before it are
        // told when drawing starts again.
        assert_eq!(meter.begin(at(5_000)).map(|s| s.frames), Some(2));
        meter.end(at(5_003));
        assert_eq!(
            meter.begin(at(10_000)).map(|s| s.longest_interval),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn the_last_period_is_told_when_its_second_ends() {
        let start = Instant::now();
        let at = |n: u64| start + ms(n);
        let mut meter = Meter::default();
        // A short scroll: ten frames, then none.
        for frame in 0..10u64 {
            meter.begin(at(frame * 17));
            meter.end(at(frame * 17 + 3));
        }
        assert_eq!(meter.started(), Some(at(0)));
        assert_eq!(meter.tick(at(999)), None);
        let told = meter.tick(at(1_000)).expect("the period has ended");
        assert_eq!(told.frames, 10);
        assert_eq!(told.median, ms(3));
        assert_eq!(meter.started(), None);
        // Told once.
        assert_eq!(meter.tick(at(2_000)), None);
        // Drawing again starts a period, and tells nothing of the one told.
        assert_eq!(meter.begin(at(2_100)), None);
        assert_eq!(meter.started(), Some(at(2_100)));
    }

    #[test]
    fn a_tick_during_a_period_does_not_end_it() {
        let start = Instant::now();
        let at = |n: u64| start + ms(n);
        let mut meter = Meter::default();
        meter.begin(at(0));
        meter.end(at(2));
        // The tick of a period ended by a frame finds the new one under way.
        meter.begin(at(1_005));
        meter.end(at(1_007));
        assert_eq!(meter.tick(at(1_010)), None);
        assert_eq!(meter.started(), Some(at(1_005)));
    }

    #[test]
    fn nothing_is_told_of_a_period_without_frames() {
        let mut meter = Meter::default();
        assert_eq!(meter.begin(Instant::now()), None);
    }
}
