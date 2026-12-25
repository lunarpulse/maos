//! The pace rule of the cycle (`tree_store.cycle.window_gap`, OD-15 A) and the injected clock.
//!
//! Both gaps are constants of the cycle code, not Host keys: no other value was measured. The
//! gap does not shrink when the Host is idle.

use std::time::{Duration, Instant};

/// Rows a window reads and leafs.
pub const WINDOW_ROWS: usize = 1024;
/// Attempts a window gets in one tick before the cycle gives up until the next tick.
pub const ATTEMPTS_PER_TICK: u32 = 3;
/// During a backfill a window starts at least this long after the previous window ENDED (its
/// transaction returned, or the attempt was discarded).
pub const BACKFILL_WINDOW_GAP: Duration = Duration::from_millis(200);
/// In a steady cycle a window starts at least this long after the previous window STARTED.
pub const STEADY_WINDOW_GAP: Duration = Duration::from_millis(20);
/// A backfill signs an intermediate head after this many installed windows.
pub const BACKFILL_HEAD_EVERY_WINDOWS: u32 = 100;

/// Time, injected so the pace is proved without sleeping.
pub trait Clock {
    /// A monotonic reading.
    fn now(&self) -> Duration;
    fn sleep(&self, duration: Duration);
    /// Unix time in nanoseconds, for `tlog_checkpoint.signed_at_ns`.
    fn unix_nanos(&self) -> i64;
}

/// The wall clock and the monotonic clock of the operating system.
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn unix_nanos(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_nanos()).ok())
            .unwrap_or(0)
    }
}

/// Which gap a cycle uses. Fixed when the cycle starts: a cycle that began before
/// `backfill_done` keeps the backfill gap to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Backfill,
    Steady,
}

/// Remembers when the last window started and ended and waits out the gap before the next.
#[derive(Debug, Default)]
pub(crate) struct Pacer {
    last_start: Option<Duration>,
    last_end: Option<Duration>,
}

impl Pacer {
    pub(crate) fn wait(&self, clock: &dyn Clock, mode: Mode) {
        let due = match mode {
            Mode::Backfill => self.last_end.map(|end| end + BACKFILL_WINDOW_GAP),
            Mode::Steady => self.last_start.map(|start| start + STEADY_WINDOW_GAP),
        };
        if let Some(due) = due {
            let now = clock.now();
            if due > now {
                clock.sleep(due - now);
            }
        }
    }

    pub(crate) fn started(&mut self, at: Duration) {
        self.last_start = Some(at);
    }

    pub(crate) fn ended(&mut self, at: Duration) {
        self.last_end = Some(at);
    }
}
