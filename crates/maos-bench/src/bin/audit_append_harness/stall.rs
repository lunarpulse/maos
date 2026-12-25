//! Stall watch: what the next paired run needs to decide where a multi-minute append stall comes
//! from. Instrumentation only: it reads `/proc` and times calls the producers already make; it
//! changes no pace, window or cycle behaviour.
//!
//! * Every append that takes `STALL_NS` or more is logged with the time it began and its length.
//! * A watchdog thread looks at the producers' in-flight appends twice a second. While the oldest
//!   one is older than `STALL_NS` it records, once a second (at most `MAX_SAMPLES`): the age, the
//!   machine's load and pressure files, the state of every thread of this process (counted, and
//!   named for the threads that matter: the cycle thread, the tokio workers), the kernel wait
//!   channel and system call of those threads, and the state of the second-writer process.
//!
//! A thread in `D` state with a wait channel in the file system or in memory reclaim means the
//! machine stalled the process; a thread in `S` on a futex while the cycle thread sits in `S` too
//! means a lock held by nobody who is running (a bug of ours).

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// An append this long is logged (1 s).
pub const STALL_NS: u64 = 1_000_000_000;
const MAX_EVENTS: usize = 1000;
const MAX_SAMPLES: usize = 600;

/// The name of the cycle thread, so the watchdog can find it.
pub const CYCLE_THREAD: &str = "e36-cycle";

pub struct StallWatch {
    epoch: Instant,
    /// One slot per producer: nanoseconds since the epoch at which its append began, plus one;
    /// zero when none is in flight.
    inflight: Vec<AtomicU64>,
    events: Mutex<Vec<Value>>,
    samples: Mutex<Vec<Value>>,
    stop: AtomicBool,
    second_pid: AtomicU64,
}

fn wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl StallWatch {
    pub fn new(producers: usize, epoch: Instant) -> Arc<Self> {
        Arc::new(Self {
            epoch,
            inflight: (0..producers).map(|_| AtomicU64::new(0)).collect(),
            events: Mutex::new(Vec::new()),
            samples: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            second_pid: AtomicU64::new(0),
        })
    }

    pub fn second_writer_pid(&self, pid: u32) {
        self.second_pid.store(u64::from(pid), Ordering::Relaxed);
    }

    /// A producer is about to append.
    pub fn begin(&self, worker: usize) {
        if let Some(slot) = self.inflight.get(worker) {
            slot.store(
                self.epoch.elapsed().as_nanos() as u64 + 1,
                Ordering::Release,
            );
        }
    }

    /// The append returned after `took`. `measured` says whether it counts in the results.
    pub fn end(&self, worker: usize, took: Duration, measured: bool) {
        if let Some(slot) = self.inflight.get(worker) {
            slot.store(0, Ordering::Release);
        }
        let took_ns = took.as_nanos() as u64;
        if took_ns < STALL_NS {
            return;
        }
        let ended_ms = self.epoch.elapsed().as_millis() as u64;
        let mut events = self.events.lock().unwrap_or_else(|e| e.into_inner());
        if events.len() < MAX_EVENTS {
            events.push(json!({
                "worker": worker,
                "measured": measured,
                "began_ms_into_run": ended_ms.saturating_sub(took.as_millis() as u64),
                "took_ms": took.as_millis() as u64,
                "ended_unix_ms": wall_ms(),
            }));
        }
    }

    /// Start the watchdog thread; it ends when [`Self::finish`] is called.
    pub fn watch(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let this = Arc::clone(self);
        std::thread::Builder::new()
            .name("e36-stall-watch".into())
            .spawn(move || this.run())
            .unwrap_or_else(|_| std::thread::spawn(|| {}))
    }

    fn oldest_age_ns(&self) -> u64 {
        let now = self.epoch.elapsed().as_nanos() as u64;
        self.inflight
            .iter()
            .map(|slot| slot.load(Ordering::Acquire))
            .filter(|began| *began != 0)
            .map(|began| now.saturating_sub(began - 1))
            .max()
            .unwrap_or(0)
    }

    fn run(&self) {
        let mut last_sample = Instant::now() - Duration::from_secs(10);
        while !self.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(250));
            let age = self.oldest_age_ns();
            if age < STALL_NS || last_sample.elapsed() < Duration::from_secs(1) {
                continue;
            }
            last_sample = Instant::now();
            let mut samples = self.samples.lock().unwrap_or_else(|e| e.into_inner());
            if samples.len() < MAX_SAMPLES {
                samples.push(self.sample(age));
            }
        }
    }

    fn sample(&self, age_ns: u64) -> Value {
        let (summary, named) = threads();
        json!({
            "unix_ms": wall_ms(),
            "ms_into_run": self.epoch.elapsed().as_millis() as u64,
            "oldest_append_age_ms": age_ns / 1_000_000,
            "loadavg": read("/proc/loadavg"),
            "pressure": {
                "cpu": read("/proc/pressure/cpu"),
                "io": read("/proc/pressure/io"),
                "memory": read("/proc/pressure/memory"),
            },
            "process_threads": summary,
            "named_threads": named,
            "second_writer": second_writer(self.second_pid.load(Ordering::Relaxed)),
        })
    }

    /// Stop the watchdog and return `{ threshold_ms, events, samples }`.
    pub fn finish(&self, watchdog: std::thread::JoinHandle<()>) -> Value {
        self.stop.store(true, Ordering::Relaxed);
        let _ = watchdog.join();
        let events = self
            .events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let samples = self
            .samples
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        json!({
            "threshold_ms": STALL_NS / 1_000_000,
            "events": events,
            "samples": samples,
        })
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path)
        .map(|s| s.trim().replace('\n', " | "))
        .unwrap_or_default()
}

/// `(state letter -> count, named threads)` for this process.
fn threads() -> (Value, Vec<Value>) {
    let mut count = std::collections::BTreeMap::<String, u64>::new();
    let mut named = Vec::new();
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else {
        return (Value::Null, named);
    };
    for entry in dir.flatten() {
        let path = entry.path();
        let Ok(stat) = std::fs::read_to_string(path.join("stat")) else {
            continue;
        };
        let Some((comm, state)) = parse_stat(&stat) else {
            continue;
        };
        *count.entry(state.clone()).or_default() += 1;
        if comm == CYCLE_THREAD || comm.starts_with("tokio") || comm == "e36-producer" {
            named.push(json!({
                "tid": entry.file_name().to_string_lossy(),
                "comm": comm,
                "state": state,
                "wchan": read_in(&path, "wchan"),
                "syscall": read_in(&path, "syscall").split(' ').next().unwrap_or("").to_owned(),
            }));
        }
    }
    (json!(count), named)
}

fn read_in(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file))
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

/// `comm` and the state letter of a `/proc/<pid>/stat` line (the name may hold spaces and
/// parentheses, so it is cut at the last `)`).
fn parse_stat(stat: &str) -> Option<(String, String)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat.get(open + 1..close)?.to_owned();
    let state = stat.get(close + 2..)?.split(' ').next()?.to_owned();
    Some((comm, state))
}

fn second_writer(pid: u64) -> Value {
    if pid == 0 {
        return Value::Null;
    }
    let dir = std::path::PathBuf::from(format!("/proc/{pid}"));
    let state = std::fs::read_to_string(dir.join("stat"))
        .ok()
        .and_then(|s| parse_stat(&s))
        .map(|(_, state)| state);
    json!({ "pid": pid, "state": state, "wchan": read_in(&dir, "wchan") })
}

/// Nearest-rank percentile of nanosecond samples, for the hold-time tables.
pub fn percentile(sorted: &[u64], q: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (q * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_name_with_a_parenthesis_still_parses() {
        let line = "1234 (tokio (rt) worker) D 1 2 3 4";
        assert_eq!(
            parse_stat(line),
            Some(("tokio (rt) worker".to_owned(), "D".to_owned()))
        );
    }

    #[test]
    fn a_slow_append_is_logged_and_a_fast_one_is_not() {
        let watch = StallWatch::new(2, Instant::now());
        watch.begin(0);
        watch.end(0, Duration::from_millis(999), true);
        watch.begin(1);
        watch.end(1, Duration::from_millis(1500), false);
        let report = watch.finish(std::thread::spawn(|| {}));
        let events = report["events"].as_array().expect("events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["worker"], 1);
        assert_eq!(events[0]["took_ms"], 1500);
    }

    #[test]
    fn an_append_in_flight_for_over_a_second_is_seen_by_the_watchdog() {
        let watch = StallWatch::new(1, Instant::now());
        let dog = watch.watch();
        watch.begin(0);
        std::thread::sleep(Duration::from_millis(2200));
        watch.end(0, Duration::from_millis(2200), true);
        let report = watch.finish(dog);
        assert!(
            !report["samples"].as_array().expect("samples").is_empty(),
            "{report}"
        );
    }
}
