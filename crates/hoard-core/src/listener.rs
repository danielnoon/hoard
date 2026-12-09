//! Listeners: how a view-model's state reaches a platform (docs/design/core.md,
//! "Listeners").
//!
//! A listener method that Kotlin implements returns `Result<(), ListenerError>`: an
//! exception Kotlin throws arrives as an `Err`, where a method returning `()` would
//! make the core panic. [`Listeners`] drops any listener that returns an `Err` and goes
//! on with the others.

use std::fmt;
use std::sync::{Arc, Mutex};

/// Why a listener could not take an update.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum ListenerError {
    /// The listener failed, a Kotlin exception included.
    Failed { detail: String },
}

impl fmt::Display for ListenerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ListenerError::Failed { detail } => write!(f, "listener failed: {detail}"),
        }
    }
}

impl std::error::Error for ListenerError {}

impl From<uniffi::UnexpectedUniFFICallbackError> for ListenerError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        ListenerError::Failed {
            detail: error.reason,
        }
    }
}

struct Held<L: ?Sized> {
    next_id: u64,
    /// Each with the version of the state it was last told.
    listeners: Vec<(u64, u64, Arc<L>)>,
}

/// The listeners of one view-model.
pub struct Listeners<L: ?Sized> {
    held: Mutex<Held<L>>,
}

impl<L: ?Sized> Default for Listeners<L> {
    fn default() -> Self {
        Listeners {
            held: Mutex::new(Held {
                next_id: 1,
                listeners: Vec::new(),
            }),
        }
    }
}

impl<L: ?Sized> Listeners<L> {
    /// Adds a listener; the id removes it.
    pub fn add(&self, listener: Arc<L>) -> u64 {
        let mut held = self.held.lock().expect("listeners lock");
        let id = held.next_id;
        held.next_id += 1;
        held.listeners.push((id, 0, listener));
        id
    }

    /// How many listeners there are.
    pub fn len(&self) -> usize {
        self.held.lock().expect("listeners lock").listeners.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Calls `call` on every listener, whatever it was told before, and removes any that
    /// returned an error. For what is told once, such as an event, not a state.
    pub fn notify_all(&self, call: impl Fn(&L) -> Result<(), ListenerError>) {
        let all: Vec<(u64, Arc<L>)> = self
            .held
            .lock()
            .expect("listeners lock")
            .listeners
            .iter()
            .map(|(id, _, listener)| (*id, listener.clone()))
            .collect();
        let failed: Vec<u64> = all
            .iter()
            .filter(|(_, listener)| call(listener).is_err())
            .map(|(id, _)| *id)
            .collect();
        if !failed.is_empty() {
            self.held
                .lock()
                .expect("listeners lock")
                .listeners
                .retain(|(id, _, _)| !failed.contains(id));
        }
    }

    pub fn remove(&self, id: u64) {
        self.held
            .lock()
            .expect("listeners lock")
            .listeners
            .retain(|(held, _, _)| *held != id);
    }

    /// Calls `call` on each listener not yet told `version` (versions start at 1, and a
    /// new listener has been told none), and removes any that returned an error. The
    /// listeners are called with no lock held, so one may add or remove listeners.
    pub fn notify(&self, version: u64, call: impl Fn(&L) -> Result<(), ListenerError>) {
        let due: Vec<(u64, Arc<L>)> = self
            .held
            .lock()
            .expect("listeners lock")
            .listeners
            .iter()
            .filter(|(_, told, _)| *told < version)
            .map(|(id, _, listener)| (*id, listener.clone()))
            .collect();
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for (id, listener) in &due {
            match call(listener) {
                Ok(()) => done.push(*id),
                Err(_) => failed.push(*id),
            }
        }
        let mut held = self.held.lock().expect("listeners lock");
        held.listeners.retain(|(id, _, _)| !failed.contains(id));
        for (id, told, _) in &mut held.listeners {
            if done.contains(id) {
                *told = version;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    trait Count: Send + Sync {
        fn tick(&self) -> Result<(), ListenerError>;
    }

    struct Counter(AtomicUsize, bool);

    impl Count for Counter {
        fn tick(&self) -> Result<(), ListenerError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            if self.1 {
                Err(ListenerError::Failed {
                    detail: "no".into(),
                })
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn a_failing_listener_is_dropped_and_the_others_go_on() {
        let listeners: Listeners<dyn Count> = Listeners::default();
        let bad = Arc::new(Counter(AtomicUsize::new(0), true));
        let good = Arc::new(Counter(AtomicUsize::new(0), false));
        listeners.add(bad.clone());
        let good_id = listeners.add(good.clone());
        for version in [1, 2, 3, 3] {
            listeners.notify(version, |l| l.tick());
        }
        // The bad one was dropped after its first call; the good one was told each
        // version once.
        assert_eq!(bad.0.load(Ordering::SeqCst), 1);
        assert_eq!(good.0.load(Ordering::SeqCst), 3);
        listeners.remove(good_id);
        listeners.notify(4, |l| l.tick());
        assert_eq!(good.0.load(Ordering::SeqCst), 3);
    }
}
