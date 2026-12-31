//! Per-caller request rate and requests in flight. Connections are bounded by the listener that drives the face,
//! queued tasks by the task store.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

/// Each limit is at least 1.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub in_flight: u32,
    pub rate_per_sec: u32,
    pub rate_burst: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            in_flight: 4,
            rate_per_sec: 10,
            rate_burst: 20,
        }
    }
}

struct State {
    milli_tokens: u64,
    /// Milliseconds since the gate was made. Whole milliseconds, so requests closer than one lose no refill.
    at_ms: u64,
    in_flight: u32,
}

/// Keyed by caller name, which only an authenticated request carries: the map is bounded by the operator's table.
pub(crate) struct Gate {
    limits: Limits,
    started: Instant,
    callers: Mutex<HashMap<String, State>>,
}

pub(crate) struct Held<'a> {
    gate: &'a Gate,
    caller: String,
}

impl Gate {
    pub(crate) fn new(limits: Limits) -> Self {
        Self {
            limits,
            started: Instant::now(),
            callers: Mutex::new(HashMap::new()),
        }
    }

    /// A slot for one request of `caller`, or `None` over its rate or its requests in flight.
    pub(crate) fn enter(&self, caller: &str) -> Option<Held<'_>> {
        let burst = u64::from(self.limits.rate_burst.max(1)) * 1000;
        let mut callers = self.callers.lock().unwrap_or_else(|e| e.into_inner());
        let now_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let state = callers.entry(caller.to_owned()).or_insert(State {
            milli_tokens: burst,
            at_ms: now_ms,
            in_flight: 0,
        });
        // `rate` tokens a second is `rate` milli-tokens a millisecond.
        let elapsed = now_ms.saturating_sub(state.at_ms);
        state.milli_tokens = elapsed
            .saturating_mul(u64::from(self.limits.rate_per_sec))
            .saturating_add(state.milli_tokens)
            .min(burst);
        state.at_ms = now_ms;
        if state.milli_tokens < 1000 || state.in_flight >= self.limits.in_flight.max(1) {
            return None;
        }
        state.milli_tokens -= 1000;
        state.in_flight += 1;
        Some(Held {
            gate: self,
            caller: caller.to_owned(),
        })
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut callers = self.gate.callers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(state) = callers.get_mut(&self.caller) {
            state.in_flight = state.in_flight.saturating_sub(1);
        }
    }
}
