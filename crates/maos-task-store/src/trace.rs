//! The ordering events of the store (`maos.task-trace.v1`), for `cargo xtask check-trace`.
//!
//! The store emits the events of the actions it performs, each after the durability check of its commit and never
//! for a commit whose outcome is unknown: `store_commit` for an accepted task and `fail_unstarted` for a task ended
//! before it started. A fence emits nothing: the model has no event for it, and an accept that fenced was not
//! acknowledged, so no `store_commit` exists to follow. A sink is optional and off by default; the Host installs one
//! only in a build with the crash points.

use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;

static GLOBAL: std::sync::OnceLock<std::sync::Arc<dyn TraceSink>> = std::sync::OnceLock::new();

/// Install the sink the Host's global events go to (an event no task owns: a rotation of the log). One per process, the
/// first installation wins; the Host installs the same sink its store handle records to.
pub fn install_global(sink: std::sync::Arc<dyn TraceSink>) -> bool {
    GLOBAL.set(sink).is_ok()
}

/// Record a global event (`rotate_and_expire`, `checkpoint`) to the installed sink. A no-op where none is installed,
/// which is every build without the crash points.
pub fn global_event(event: &'static str) {
    if let Some(sink) = GLOBAL.get() {
        sink.event(event, None, None);
    }
}

/// Where trace events go.
pub trait TraceSink: Send + Sync {
    /// One event. `task` and `attempt` are present as the event's kind requires.
    fn event(&self, event: &'static str, task: Option<&str>, attempt: Option<&str>);
}

/// A sink that appends one JSON line per event to a file. `seq` continues after the lines already in the file,
/// so one file can carry the events of several runs of the Host in order.
pub struct JsonLinesTrace {
    state: Mutex<(std::fs::File, u64)>,
}

impl JsonLinesTrace {
    /// Open `path` for appending, creating it.
    ///
    /// # Errors
    /// The file cannot be opened or read.
    pub fn append(path: &Path) -> std::io::Result<Self> {
        let existing = match std::fs::read_to_string(path) {
            Ok(text) => text.lines().filter(|line| !line.trim().is_empty()).count() as u64,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
        };
        let file = crate::fs::private_options()
            .append(true)
            .create(true)
            .open(path)?;
        Ok(Self {
            state: Mutex::new((file, existing)),
        })
    }
}

impl TraceSink for JsonLinesTrace {
    fn event(&self, event: &'static str, task: Option<&str>, attempt: Option<&str>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.1 += 1;
        // Event names are static and ids are ULIDs: nothing here needs JSON escaping.
        let mut line = format!(
            "{{\"schema\":\"maos.task-trace.v1\",\"seq\":{},\"event\":\"{event}\"",
            state.1
        );
        if let Some(task) = task {
            line.push_str(&format!(",\"task\":\"{task}\""));
        }
        if let Some(attempt) = attempt {
            line.push_str(&format!(",\"attempt\":\"{attempt}\""));
        }
        line.push('}');
        // A trace that cannot be written is a missing trace, which the checker reports; it never blocks a task.
        let _ = writeln!(state.0, "{line}");
    }
}
