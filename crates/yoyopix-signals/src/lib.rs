use std::sync::atomic::{AtomicU64, Ordering};

/// A simple signal system for event-driven communication.
/// Signals track a generation counter that increments on each emit.
/// Observers check if their last-seen generation is stale.
pub struct Signal {
    generation: AtomicU64,
}

impl Signal {
    pub fn new() -> Self {
        Self {
            generation: AtomicU64::new(0),
        }
    }

    pub fn emit(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
}

impl Default for Signal {
    fn default() -> Self {
        Self::new()
    }
}

/// An observer that tracks whether a signal has been emitted since last check.
pub struct SignalObserver {
    last_seen: u64,
}

impl SignalObserver {
    pub fn new() -> Self {
        Self { last_seen: 0 }
    }

    /// Returns true if the signal was emitted since the last check.
    pub fn check(&mut self, signal: &Signal) -> bool {
        let current = signal.generation();
        if current != self.last_seen {
            self.last_seen = current;
            true
        } else {
            false
        }
    }
}

impl Default for SignalObserver {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_observer() {
        let sig = Signal::new();
        let mut obs = SignalObserver::new();

        assert!(!obs.check(&sig));

        sig.emit();
        assert!(obs.check(&sig));
        assert!(!obs.check(&sig));
    }
}
