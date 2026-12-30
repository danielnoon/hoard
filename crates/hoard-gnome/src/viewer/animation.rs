//! Playing an animated picture: its frames in order, each for its own time, until it is
//! paused or left (docs/design/gnome.md, Images).
//!
//! [`play`] and the rules are free of GTK and glycin; [`Glycin`] is where the frames
//! come from.

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use gtk::{gdk, glib};

/// How long a frame of `delay_us` microseconds is shown. One of 10 ms or less is shown
/// for 100 ms, as browsers do.
pub fn shown_for(delay_us: i64) -> Duration {
    match u64::try_from(delay_us) {
        Ok(delay) if delay > 10_000 => Duration::from_micros(delay),
        _ => Duration::from_millis(100),
    }
}

/// Whether `key` pauses or resumes; `plain` is whether no modifier is held.
pub fn key_pauses(animating: bool, key: gdk::Key, plain: bool) -> bool {
    animating && plain && matches!(key, gdk::Key::space | gdk::Key::KP_Space)
}

/// Whether the release of a press on the picture pauses or resumes. A press that began
/// before an animation was showing, or that became a drag or a pinch, does not; the second
/// of a double-click does whatever the pointer did, so that the two leave the animation as
/// it was.
pub fn click_pauses(
    began_animating: bool,
    animating: bool,
    presses: i32,
    dragged: bool,
    pinched: bool,
) -> bool {
    began_animating && animating && !pinched && (presses > 1 || !dragged)
}

/// A frame and how long it is shown.
#[derive(Clone, Debug)]
pub struct Frame<P> {
    pub picture: P,
    pub shown_for: Duration,
}

/// Where an animation's frames come from, one after another, the first again after the
/// last.
pub trait Frames {
    type Picture;

    /// The next frame, or none when it cannot be had, after which there are no more.
    async fn next(&mut self) -> Option<Frame<Self::Picture>>;
}

/// The time the frames are shown by.
pub trait Clock {
    /// The time since some fixed moment.
    fn now(&self) -> Duration;

    fn sleep(&self, time: Duration) -> impl Future<Output = ()>;
}

/// The clock of the running app.
pub struct MainLoop(Instant);

impl Default for MainLoop {
    fn default() -> Self {
        MainLoop(Instant::now())
    }
}

impl Clock for MainLoop {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn sleep(&self, time: Duration) -> impl Future<Output = ()> {
        glib::timeout_future(time)
    }
}

/// Whether an animation is paused, and what wakes its task when that ends.
#[derive(Default)]
pub struct Pause {
    paused: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Pause {
    pub fn toggle(&self) {
        self.paused.set(!self.paused.get());
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }

    /// Waits while paused.
    async fn lifted(&self) {
        poll_fn(|context| {
            if self.paused.get() {
                *self.waker.borrow_mut() = Some(context.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
    }
}

/// Shows each frame of `source` when the one before it has had its time, the one on
/// screen having `first` of it. The next frame is asked for while one is showing, and a
/// frame's time counts from when it was shown: a late one shows at once, and those after
/// it keep their own times. Ends when the source does.
pub async fn play<F: Frames>(
    clock: impl Clock,
    mut source: F,
    first: Duration,
    pause: Rc<Pause>,
    mut show: impl FnMut(F::Picture),
) {
    let mut due = clock.now() + first;
    while let Some(frame) = source.next().await {
        clock.sleep(due.saturating_sub(clock.now())).await;
        pause.lifted().await;
        show(frame.picture);
        due = clock.now() + frame.shown_for;
    }
}

/// The frames of a file, decoded one at a time by glycin in its sandboxed process, which
/// ends when this is dropped.
#[derive(Clone, Debug)]
pub struct Glycin(gly::Image);

impl Glycin {
    /// The first frame of `bytes` and the source of the rest, or none when glycin cannot
    /// give them.
    pub async fn open(bytes: &glib::Bytes) -> Option<(Frame<gdk::Texture>, Glycin)> {
        let image = gly::Loader::for_bytes(bytes).load_future().await;
        let mut frames = match image {
            Ok(image) => Glycin(image),
            Err(error) => {
                eprintln!("hoard-gnome: an animation could not be opened: {error}");
                return None;
            }
        };
        let first = frames.next().await?;
        Some((first, frames))
    }
}

impl Frames for Glycin {
    type Picture = gdk::Texture;

    async fn next(&mut self) -> Option<Frame<gdk::Texture>> {
        match self.0.next_frame_future().await {
            Ok(frame) => Some(Frame {
                shown_for: shown_for(frame.delay()),
                picture: gly_gtk::frame_get_texture(&frame),
            }),
            Err(error) => {
                eprintln!("hoard-gnome: a frame could not be decoded: {error}");
                None
            }
        }
    }
}

/// An animation that is playing: dropping it stops the frames and drops their source.
pub struct Playing {
    task: glib::JoinHandle<()>,
    pause: Rc<Pause>,
}

impl Playing {
    /// Starts [`play`] on the thread's main loop.
    pub fn start<F: Frames + 'static>(
        clock: impl Clock + 'static,
        source: F,
        first: Duration,
        paused: bool,
        show: impl FnMut(F::Picture) + 'static,
    ) -> Playing {
        let pause = Rc::new(Pause::default());
        pause.paused.set(paused);
        let task = glib::spawn_future_local(play(clock, source, first, pause.clone(), show));
        Playing { task, pause }
    }

    pub fn toggle_pause(&self) {
        self.pause.toggle();
    }

    pub fn paused(&self) -> bool {
        self.pause.paused.get()
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// A clock that moves only when slept on, or when the source takes time.
    #[derive(Clone, Default)]
    struct Fake(Rc<Cell<Duration>>);

    impl Fake {
        fn pass(&self, time: Duration) {
            self.0.set(self.0.get() + time);
        }
    }

    impl Clock for Fake {
        fn now(&self) -> Duration {
            self.0.get()
        }

        async fn sleep(&self, time: Duration) {
            self.pass(time);
        }
    }

    /// Frames as given: how long each takes to come, its number and its time.
    struct Script {
        clock: Fake,
        frames: VecDeque<(Duration, u32, Duration)>,
        asked: Rc<Cell<usize>>,
    }

    impl Script {
        fn new(clock: &Fake, frames: &[(u64, u32, u64)]) -> Script {
            Script {
                clock: clock.clone(),
                frames: frames
                    .iter()
                    .map(|&(comes, n, shown)| {
                        (
                            Duration::from_millis(comes),
                            n,
                            Duration::from_millis(shown),
                        )
                    })
                    .collect(),
                asked: Rc::default(),
            }
        }
    }

    impl Frames for Script {
        type Picture = u32;

        async fn next(&mut self) -> Option<Frame<u32>> {
            self.asked.set(self.asked.get() + 1);
            let (comes, picture, shown_for) = self.frames.pop_front()?;
            self.clock.pass(comes);
            Some(Frame { picture, shown_for })
        }
    }

    /// Plays to the script's end: each frame shown, and when, in milliseconds.
    fn shown(frames: &[(u64, u32, u64)], first: u64) -> Vec<(u32, u128)> {
        let clock = Fake::default();
        let script = Script::new(&clock, frames);
        let mut shown = Vec::new();
        let at = clock.clone();
        glib::MainContext::new().block_on(play(
            clock,
            script,
            MS * first as u32,
            Rc::default(),
            |frame| shown.push((frame, at.now().as_millis())),
        ));
        shown
    }

    #[test]
    fn frames_show_in_order_each_for_its_own_time() {
        // The source starts again after the last frame by itself.
        assert_eq!(
            shown(&[(0, 2, 50), (0, 3, 200), (0, 1, 30), (0, 2, 50)], 30),
            [(2, 30), (3, 80), (1, 280), (2, 310)]
        );
    }

    #[test]
    fn the_time_a_frame_takes_to_come_is_part_of_the_one_before() {
        assert_eq!(
            shown(&[(40, 2, 100), (60, 3, 100)], 100),
            [(2, 100), (3, 200)]
        );
    }

    #[test]
    fn a_late_frame_shows_at_once_and_those_after_keep_their_times() {
        assert_eq!(
            shown(&[(250, 2, 100), (0, 3, 100), (0, 4, 100)], 100),
            [(2, 250), (3, 350), (4, 450)]
        );
    }

    #[test]
    fn a_frame_of_10_ms_or_less_is_shown_for_100() {
        assert_eq!(shown_for(0), MS * 100);
        assert_eq!(shown_for(-5), MS * 100);
        assert_eq!(shown_for(10_000), MS * 100);
        assert_eq!(shown_for(10_001), Duration::from_micros(10_001));
        assert_eq!(shown_for(20_000), MS * 20);
    }

    #[test]
    fn a_frame_that_cannot_be_had_leaves_the_last_one_standing() {
        let clock = Fake::default();
        let script = Script::new(&clock, &[(0, 2, 10)]);
        let asked = script.asked.clone();
        let mut shown = Vec::new();
        glib::MainContext::new().block_on(play(clock, script, MS, Rc::default(), |frame| {
            shown.push(frame)
        }));
        assert_eq!((shown, asked.get()), (vec![2], 2));
    }

    #[test]
    fn a_paused_animation_shows_no_frame_until_it_is_resumed() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let clock = Fake::default();
                let script = Script::new(&clock, &[(0, 2, 10), (0, 3, 10)]);
                let shown = Rc::new(RefCell::new(Vec::new()));
                let playing = Playing::start(clock.clone(), script, MS * 10, false, {
                    let shown = shown.clone();
                    move |frame| shown.borrow_mut().push(frame)
                });
                playing.toggle_pause();
                while context.iteration(false) {}
                assert!(shown.borrow().is_empty());
                // The task got to the pause, its frame's time being over.
                assert_eq!(clock.now(), MS * 10);
                playing.toggle_pause();
                while context.iteration(false) {}
                assert_eq!(*shown.borrow(), [2, 3]);
            })
            .unwrap();
    }

    #[test]
    fn an_animation_started_paused_shows_no_frame_until_it_is_toggled() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let script = Script::new(&Fake::default(), &[(0, 2, 10), (0, 3, 10)]);
                let shown = Rc::new(RefCell::new(Vec::new()));
                let playing = Playing::start(Fake::default(), script, MS, true, {
                    let shown = shown.clone();
                    move |frame| shown.borrow_mut().push(frame)
                });
                assert!(playing.paused());
                while context.iteration(false) {}
                assert!(shown.borrow().is_empty());
                playing.toggle_pause();
                assert!(!playing.paused());
                while context.iteration(false) {}
                assert_eq!(*shown.borrow(), [2, 3]);
            })
            .unwrap();
    }

    /// A clock whose sleeps never end.
    struct Stopped;

    impl Clock for Stopped {
        fn now(&self) -> Duration {
            Duration::ZERO
        }

        fn sleep(&self, _: Duration) -> impl Future<Output = ()> {
            std::future::pending()
        }
    }

    #[test]
    fn dropping_it_drops_the_source_and_asks_for_no_frame() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let script = Script::new(&Fake::default(), &[(0, 2, 10), (0, 3, 10)]);
                let asked = script.asked.clone();
                let playing = Playing::start(Stopped, script, MS, false, |_| panic!("shown"));
                while context.iteration(false) {}
                assert_eq!((asked.get(), Rc::strong_count(&asked)), (1, 2));
                drop(playing);
                while context.iteration(false) {}
                assert_eq!((asked.get(), Rc::strong_count(&asked)), (1, 1));
            })
            .unwrap();
    }

    #[test]
    fn space_pauses_an_animation_and_nothing_else() {
        assert!(key_pauses(true, gdk::Key::space, true));
        assert!(key_pauses(true, gdk::Key::KP_Space, true));
        assert!(!key_pauses(true, gdk::Key::space, false));
        assert!(!key_pauses(true, gdk::Key::Right, true));
        assert!(!key_pauses(false, gdk::Key::space, true));
    }

    #[test]
    fn a_click_pauses_and_a_drag_or_a_pinch_does_not() {
        assert!(click_pauses(true, true, 1, false, false));
        assert!(!click_pauses(true, true, 1, true, false));
        assert!(!click_pauses(true, true, 1, false, true));
        assert!(!click_pauses(true, false, 1, false, false));
        // Pressed on the thumbnail and released after the first frame came.
        assert!(!click_pauses(false, true, 1, false, false));
        // The second release of a double-click, which the window's move to fullscreen
        // may have put far from its press.
        assert!(click_pauses(true, true, 2, true, false));
    }
}
