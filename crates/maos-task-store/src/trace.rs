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

/// Record a task's event from a site that holds no store handle (the turn's assignment, delivery and reply events),
/// to the installed sink. A no-op where none is installed.
pub fn global_task_event(event: &'static str, task: &str, attempt: &str) {
    if let Some(sink) = GLOBAL.get() {
        sink.event(event, Some(task), Some(attempt));
    }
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

    /// Whether `event` for `task` was already recorded (in this run or an earlier one of the same file). A sink that
    /// cannot say answers `false`.
    fn seen(&self, event: &str, task: Option<&str>) -> bool {
        let _ = (event, task);
        false
    }
}

/// A sink that appends one JSON line per event to a file. `seq` continues after the lines already in the file,
/// so one file can carry the events of several runs of the Host in order.
pub struct JsonLinesTrace {
    state: Mutex<(std::fs::File, u64, std::collections::HashSet<String>)>,
}

impl JsonLinesTrace {
    /// Open `path` for appending, creating it.
    ///
    /// # Errors
    /// The file cannot be opened or read.
    pub fn append(path: &Path) -> std::io::Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let existing = text.lines().filter(|line| !line.trim().is_empty()).count() as u64;
        let seen: std::collections::HashSet<String> = text
            .lines()
            .filter_map(|line| {
                Some(seen_key(
                    json_field(line, "event")?,
                    json_field(line, "task"),
                ))
            })
            .collect();
        let file = crate::fs::private_options()
            .append(true)
            .create(true)
            .open(path)?;
        Ok(Self {
            state: Mutex::new((file, existing, seen)),
        })
    }
}

fn seen_key(event: &str, task: Option<&str>) -> String {
    format!("{event}\0{}", task.unwrap_or(""))
}

/// The string value of `key` in one of this sink's own lines (event names and ids need no unescaping).
fn json_field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":\"");
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    Some(&rest[..rest.find('"')?])
}

impl TraceSink for JsonLinesTrace {
    fn seen(&self, event: &str, task: Option<&str>) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .2
            .contains(&seen_key(event, task))
    }

    fn event(&self, event: &'static str, task: Option<&str>, attempt: Option<&str>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.1 += 1;
        state.2.insert(seen_key(event, task));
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
