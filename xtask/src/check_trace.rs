#![forbid(unsafe_code)]

//! `check-trace` — the event order of real task runs against the precedence table of the ordering
//! model (E43 story 43.1; contract `model.trace_conformance`).
//!
//! `cargo xtask check-trace <trace.jsonl>...` reads JSON lines of schema `maos.task-trace.v1`:
//!
//! ```json
//! {"schema":"maos.task-trace.v1","seq":7,"event":"assignment_row","task":"01J..","attempt":"01J.."}
//! ```
//!
//! `seq` strictly increases down a file. `event` is one of [`EVENTS`], the names in
//! `docs/formal/transition-map.md`. A global event carries neither id, a task event carries `task`, an
//! attempt event carries `task` and `attempt`. The first line that breaks a rule fails the run and the
//! message names the edge, the file line and the sequence number.
//!
//! **Claim boundary.** The table is derived from `docs/formal/TaskOrdering.tla`. The gate validates only
//! the traces it is given: the order of the runs that were executed. It is no proof that the code can
//! never produce another order, and it reads no Host, store or log.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const GATE: &str = "check-trace";
pub(crate) const SCHEMA: &str = "maos.task-trace.v1";

/// Which ids an event carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Global,
    Task,
    Attempt,
}

/// Every event a trace may hold, and the ids it must carry. One per action of the model that a run
/// can observe; `docs/formal/transition-map.md` lists the same names.
pub(crate) const EVENTS: &[(&str, Kind)] = &[
    ("client_request", Kind::Global),
    ("store_commit", Kind::Task),
    ("replay", Kind::Task),
    ("acknowledge", Kind::Task),
    ("acceptance_append", Kind::Task),
    ("acceptance_marker", Kind::Task),
    ("enqueue", Kind::Task),
    ("begin_attempt", Kind::Attempt),
    ("dispatch_marker", Kind::Attempt),
    ("assignment_row", Kind::Attempt),
    ("mailbox_delivery", Kind::Attempt),
    ("reply_produced", Kind::Attempt),
    ("terminalize", Kind::Attempt),
    ("terminalize_fail", Kind::Attempt),
    ("fail_unstarted", Kind::Task),
    ("terminal_append", Kind::Task),
    ("crash", Kind::Global),
    ("boot", Kind::Global),
    ("recover", Kind::Task),
    ("boot_complete", Kind::Global),
    ("rotate_and_expire", Kind::Global),
    ("log_restore", Kind::Global),
    ("claim_retire", Kind::Task),
    ("checkpoint", Kind::Global),
    ("erase", Kind::Task),
];

/// A terminal commit of a task.
const TERMINAL_COMMITS: &[&str] = &["terminalize", "terminalize_fail", "fail_unstarted"];
/// Work that never follows a terminal commit or an erasure of the same task.
const WORK: &[&str] = &[
    "enqueue",
    "begin_attempt",
    "dispatch_marker",
    "assignment_row",
    "mailbox_delivery",
];
/// Events that happen at most once per task (or per attempt for an attempt event).
const ONCE: &[&str] = &[
    "acceptance_append",
    "terminal_append",
    "begin_attempt",
    "dispatch_marker",
    "assignment_row",
    "mailbox_delivery",
];

/// Whose earlier event satisfies an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Task,
    Attempt,
}

/// One precedence edge: some event of `before` must already have been seen under the same key
/// before an event `after` is accepted.
pub(crate) struct Edge {
    pub(crate) id: &'static str,
    pub(crate) before: &'static [&'static str],
    pub(crate) after: &'static str,
    pub(crate) key: Key,
}

/// The precedence table, one row per ordering edge of the model.
pub(crate) const PRECEDENCE: &[Edge] = &[
    Edge {
        id: "store-commit-before-acceptance-row",
        before: &["store_commit"],
        after: "acceptance_append",
        key: Key::Task,
    },
    Edge {
        id: "store-commit-before-replay",
        before: &["store_commit"],
        after: "replay",
        key: Key::Task,
    },
    Edge {
        id: "store-commit-before-acknowledge",
        before: &["store_commit"],
        after: "acknowledge",
        key: Key::Task,
    },
    Edge {
        id: "store-commit-before-fail-unstarted",
        before: &["store_commit"],
        after: "fail_unstarted",
        key: Key::Task,
    },
    Edge {
        id: "store-commit-before-terminalize",
        before: &["store_commit"],
        after: "terminalize",
        key: Key::Task,
    },
    Edge {
        id: "store-commit-before-terminalize-fail",
        before: &["store_commit"],
        after: "terminalize_fail",
        key: Key::Task,
    },
    Edge {
        id: "acceptance-row-before-marker",
        before: &["acceptance_append"],
        after: "acceptance_marker",
        key: Key::Task,
    },
    Edge {
        id: "marker-before-enqueue",
        before: &["acceptance_marker"],
        after: "enqueue",
        key: Key::Task,
    },
    Edge {
        id: "enqueue-before-attempt",
        before: &["enqueue"],
        after: "begin_attempt",
        key: Key::Task,
    },
    Edge {
        id: "attempt-before-dispatch-marker",
        before: &["begin_attempt"],
        after: "dispatch_marker",
        key: Key::Attempt,
    },
    Edge {
        id: "acceptance-row-before-assignment-row",
        before: &["acceptance_append"],
        after: "assignment_row",
        key: Key::Task,
    },
    Edge {
        id: "dispatch-marker-before-assignment-row",
        before: &["dispatch_marker"],
        after: "assignment_row",
        key: Key::Attempt,
    },
    Edge {
        id: "assignment-row-before-delivery",
        before: &["assignment_row"],
        after: "mailbox_delivery",
        key: Key::Attempt,
    },
    Edge {
        id: "delivery-before-reply",
        before: &["mailbox_delivery"],
        after: "reply_produced",
        key: Key::Attempt,
    },
    Edge {
        id: "reply-before-terminalize",
        before: &["reply_produced"],
        after: "terminalize",
        key: Key::Attempt,
    },
    Edge {
        id: "attempt-before-terminalize-fail",
        before: &["begin_attempt"],
        after: "terminalize_fail",
        key: Key::Attempt,
    },
    Edge {
        id: "terminal-commit-before-terminal-row",
        before: &["terminalize", "terminalize_fail", "fail_unstarted"],
        after: "terminal_append",
        key: Key::Task,
    },
    Edge {
        id: "terminal-row-before-claim-retirement",
        before: &["terminal_append"],
        after: "claim_retire",
        key: Key::Task,
    },
    Edge {
        id: "store-commit-before-erase",
        before: &["store_commit"],
        after: "erase",
        key: Key::Task,
    },
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    schema: String,
    seq: u64,
    event: String,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    attempt: Option<String>,
}

/// The first rule a trace breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Violation {
    pub(crate) edge: String,
    pub(crate) line: usize,
    pub(crate) seq: Option<u64>,
    pub(crate) detail: String,
}

impl Violation {
    fn new(edge: &str, line: usize, seq: Option<u64>, detail: impl Into<String>) -> Self {
        Self {
            edge: edge.to_string(),
            line,
            seq,
            detail: detail.into(),
        }
    }
}

#[derive(Default)]
struct TaskState {
    seen: BTreeSet<&'static str>,
    /// Attempt ids in the order they began; the last is the current attempt.
    attempts: Vec<String>,
    /// A terminal commit or an erasure was seen.
    closed: bool,
    terminal_commits: u32,
}

fn kind_of(event: &str) -> Option<(&'static str, Kind)> {
    EVENTS
        .iter()
        .find(|(name, _)| *name == event)
        .map(|(name, kind)| (*name, *kind))
}

/// What a trace that passed held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Report {
    /// Events accepted.
    pub(crate) events: usize,
    /// Precedence edges that were evaluated and held: an event with a row of the table, whose earlier event was there.
    pub(crate) edges: usize,
}

/// Check the text of one trace. `Ok` carries what was accepted.
pub(crate) fn check_text(text: &str) -> Result<Report, Violation> {
    let mut last_seq: Option<u64> = None;
    let mut tasks: BTreeMap<String, TaskState> = BTreeMap::new();
    let mut attempt_task: BTreeMap<String, String> = BTreeMap::new();
    let mut attempt_seen: BTreeMap<(String, &'static str), ()> = BTreeMap::new();
    let mut accepted = 0usize;
    let mut edges_held = 0usize;
    for (index, raw) in text.lines().enumerate() {
        let line_no = index + 1;
        if raw.trim().is_empty() {
            continue;
        }
        let line: Line = serde_json::from_str(raw)
            .map_err(|e| Violation::new("malformed-line", line_no, None, e.to_string()))?;
        let seq = Some(line.seq);
        if line.schema != SCHEMA {
            return Err(Violation::new(
                "schema",
                line_no,
                seq,
                format!("schema is {:?}, expected {SCHEMA:?}", line.schema),
            ));
        }
        if let Some(prev) = last_seq {
            if line.seq <= prev {
                return Err(Violation::new(
                    "sequence-not-increasing",
                    line_no,
                    seq,
                    format!("seq {} does not exceed the previous {prev}", line.seq),
                ));
            }
        }
        last_seq = Some(line.seq);
        let Some((event, kind)) = kind_of(&line.event) else {
            return Err(Violation::new(
                "unknown-event",
                line_no,
                seq,
                format!("{:?} is not an event of the model", line.event),
            ));
        };
        let nonempty = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.is_empty());
        match kind {
            Kind::Global => {
                if line.task.is_some() || line.attempt.is_some() {
                    return Err(Violation::new(
                        "unexpected-id",
                        line_no,
                        seq,
                        format!("{event} carries neither a task nor an attempt id"),
                    ));
                }
                accepted += 1;
                continue;
            }
            Kind::Task => {
                if !nonempty(&line.task) {
                    return Err(Violation::new(
                        "missing-task-id",
                        line_no,
                        seq,
                        format!("{event} needs a task id"),
                    ));
                }
                if line.attempt.is_some() {
                    return Err(Violation::new(
                        "unexpected-id",
                        line_no,
                        seq,
                        format!("{event} carries no attempt id"),
                    ));
                }
            }
            Kind::Attempt => {
                if !nonempty(&line.task) {
                    return Err(Violation::new(
                        "missing-task-id",
                        line_no,
                        seq,
                        format!("{event} needs a task id"),
                    ));
                }
                if !nonempty(&line.attempt) {
                    return Err(Violation::new(
                        "missing-attempt-id",
                        line_no,
                        seq,
                        format!("{event} needs an attempt id"),
                    ));
                }
            }
        }
        let task = line.task.clone().unwrap_or_default();
        let attempt = line.attempt.clone();
        if let Some(att) = &attempt {
            match attempt_task.get(att) {
                Some(owner) if *owner != task => {
                    return Err(Violation::new(
                        "attempt-task-mismatch",
                        line_no,
                        seq,
                        format!("attempt {att} belongs to task {owner}, not {task}"),
                    ));
                }
                Some(_) => {}
                None => {
                    attempt_task.insert(att.clone(), task.clone());
                }
            }
        }
        let state = tasks.entry(task.clone()).or_default();
        let at_task = |name: &str| state.seen.contains(name);

        // Nothing after a terminal commit or an erasure.
        if state.closed && WORK.contains(&event) {
            return Err(Violation::new(
                "work-after-terminal",
                line_no,
                seq,
                format!("{event} after the task was terminal or erased"),
            ));
        }

        // Edges of the precedence table.
        for edge in PRECEDENCE.iter().filter(|e| e.after == event) {
            let satisfied = match edge.key {
                Key::Task => edge.before.iter().any(|b| at_task(*b)),
                Key::Attempt => attempt.as_ref().is_some_and(|att| {
                    edge.before
                        .iter()
                        .any(|b| attempt_seen.contains_key(&(att.clone(), *b)))
                }),
            };
            if !satisfied {
                return Err(Violation::new(
                    edge.id,
                    line_no,
                    seq,
                    format!(
                        "{event} for {} before {}",
                        attempt.as_deref().unwrap_or(&task),
                        edge.before.join(" or ")
                    ),
                ));
            }
            edges_held += 1;
        }
        // At most once.
        if ONCE.contains(&event) {
            let again = match (&attempt, kind) {
                (Some(att), Kind::Attempt) => attempt_seen.contains_key(&(att.clone(), event)),
                _ => at_task(event),
            };
            if again {
                return Err(Violation::new(
                    "duplicate-event",
                    line_no,
                    seq,
                    format!("{event} happens at most once per key; seen again"),
                ));
            }
        }
        if TERMINAL_COMMITS.contains(&event) {
            if state.terminal_commits > 0 || state.closed {
                return Err(Violation::new(
                    "second-terminal",
                    line_no,
                    seq,
                    format!("{event} for a task that already has a terminal outcome or was erased"),
                ));
            }
            if let Some(att) = &attempt {
                if state.attempts.last() != Some(att) {
                    return Err(Violation::new(
                        "stale-attempt-terminalizes",
                        line_no,
                        seq,
                        format!(
                            "{event} by attempt {att}, the current attempt is {}",
                            state.attempts.last().map_or("none", String::as_str)
                        ),
                    ));
                }
            }
        }

        // Accept the event.
        if event == "begin_attempt" {
            if let Some(att) = &attempt {
                state.attempts.push(att.clone());
            }
        }
        if TERMINAL_COMMITS.contains(&event) {
            state.terminal_commits += 1;
            state.closed = true;
        }
        if event == "erase" {
            state.closed = true;
        }
        state.seen.insert(event);
        if let Some(att) = attempt {
            attempt_seen.insert((att, event), ());
        }
        accepted += 1;
    }
    Ok(Report {
        events: accepted,
        edges: edges_held,
    })
}

/// The task-store test that writes the trace of one real run (accept, an identical retry, a task
/// ended before it started) to the file named by `TASK_STORE_TRACE_OUT`.
const STORE_RUN_TEST: &str = "a_store_run_writes_the_trace_the_gate_checks";

/// Run [`STORE_RUN_TEST`] and return the file it wrote. A renamed or filtered-out test writes
/// nothing, and the missing file fails the gate.
fn store_run_trace(root: &Path) -> Result<String, String> {
    let out = std::env::temp_dir().join(format!("maos-store-run-{}.jsonl", std::process::id()));
    if let Err(error) = std::fs::remove_file(&out) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(format!("{GATE}: cannot clear {}: {error}", out.display()));
        }
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args([
            "test",
            "--locked",
            "--quiet",
            "-p",
            "maos-task-store",
            STORE_RUN_TEST,
        ])
        .env("TASK_STORE_TRACE_OUT", &out)
        .current_dir(root)
        // The gate's own report owns stdout.
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|error| format!("{GATE}: cannot run the store test: {error}"))?;
    if !status.success() {
        return Err(format!("{GATE}: the store test failed: {status}"));
    }
    out.into_os_string()
        .into_string()
        .map_err(|path| format!("{GATE}: the trace path is not UTF-8: {path:?}"))
}

pub fn run(root: &Path, json: bool, traces: &[String], with_store_run: bool) -> Result<(), String> {
    if traces.is_empty() {
        return Err(format!("{GATE}: no trace file given"));
    }
    let mut traces = traces.to_vec();
    if with_store_run {
        traces.push(store_run_trace(root)?);
    }
    let mut report = Vec::new();
    let mut failed = 0usize;
    let mut edges_total = 0usize;
    for name in &traces {
        let path = root.join(name);
        let verdict = std::fs::read_to_string(&path)
            .map_err(|e| Violation::new("unreadable", 0, None, format!("{}: {e}", path.display())))
            .and_then(|text| check_text(&text));
        match verdict {
            Ok(ok) => {
                edges_total += ok.edges;
                if !json {
                    println!(
                        "{GATE}: {name}: PASSED ({} events, {} edges held)",
                        ok.events, ok.edges
                    );
                }
                report.push(serde_json::json!({
                    "trace": name, "passed": true, "events": ok.events, "edges": ok.edges,
                }));
            }
            Err(v) => {
                failed += 1;
                let seq = v.seq.map_or_else(|| "-".to_string(), |s| s.to_string());
                if !json {
                    eprintln!(
                        "{GATE}: {name}:{}: seq {seq}: edge {}: {}",
                        v.line, v.edge, v.detail
                    );
                }
                report.push(serde_json::json!({
                    "trace": name, "passed": false, "edge": v.edge,
                    "line": v.line, "seq": v.seq, "detail": v.detail,
                }));
            }
        }
    }
    // A set of traces that exercises no precedence edge proves nothing: it fails. The rule is over the whole
    // set, not per file: a run whose only events are imports, or that fenced, may hold none by itself.
    let vacuous = failed == 0 && edges_total == 0;
    if vacuous && !json {
        eprintln!(
            "{GATE}: no precedence edge was exercised by any trace given: nothing was checked"
        );
    }
    if json {
        println!(
            "{}",
            serde_json::json!({
                "gate": GATE, "passed": failed == 0 && !vacuous,
                "edges_exercised": edges_total, "traces": report,
            })
        );
    }
    if vacuous {
        return Err(format!("{GATE}: FAILED (no precedence edge exercised)"));
    }
    if failed == 0 {
        Ok(())
    } else {
        Err(format!("{GATE}: FAILED ({failed} trace(s))"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One task, two attempts: attempt 1 is dispatched and the Host crashes, attempt 2 completes.
    /// Every event of the model that a run observes appears at least once.
    fn good() -> Vec<(&'static str, Option<&'static str>, Option<&'static str>)> {
        let t = Some("T1");
        vec![
            ("client_request", None, None),
            ("store_commit", t, None),
            ("acknowledge", t, None),
            ("client_request", None, None),
            ("replay", t, None),
            ("acceptance_append", t, None),
            ("acceptance_marker", t, None),
            ("enqueue", t, None),
            ("begin_attempt", t, Some("A1")),
            ("dispatch_marker", t, Some("A1")),
            ("assignment_row", t, Some("A1")),
            ("mailbox_delivery", t, Some("A1")),
            ("crash", None, None),
            ("boot", None, None),
            ("recover", t, None),
            ("boot_complete", None, None),
            ("enqueue", t, None),
            ("begin_attempt", t, Some("A2")),
            ("dispatch_marker", t, Some("A2")),
            ("assignment_row", t, Some("A2")),
            ("mailbox_delivery", t, Some("A2")),
            ("reply_produced", t, Some("A2")),
            ("terminalize", t, Some("A2")),
            ("terminal_append", t, None),
            ("checkpoint", None, None),
            ("rotate_and_expire", None, None),
            ("log_restore", None, None),
            ("claim_retire", t, None),
            ("erase", t, None),
        ]
    }

    /// The same shape for a task failed by its runner and one failed before it started.
    fn good_failures() -> Vec<(&'static str, Option<&'static str>, Option<&'static str>)> {
        let a = Some("TA");
        let b = Some("TB");
        vec![
            ("store_commit", a, None),
            ("store_commit", b, None),
            ("acceptance_append", a, None),
            ("acceptance_marker", a, None),
            ("enqueue", a, None),
            ("begin_attempt", a, Some("AA1")),
            ("terminalize_fail", a, Some("AA1")),
            ("terminal_append", a, None),
            ("fail_unstarted", b, None),
            ("terminal_append", b, None),
        ]
    }

    type Ev = (&'static str, Option<&'static str>, Option<&'static str>);

    fn render(events: &[Ev]) -> String {
        let mut out = String::new();
        for (i, (event, task, attempt)) in events.iter().enumerate() {
            let mut v = serde_json::json!({"schema": SCHEMA, "seq": i + 1, "event": event});
            if let Some(t) = task {
                v["task"] = serde_json::json!(t);
            }
            if let Some(a) = attempt {
                v["attempt"] = serde_json::json!(a);
            }
            out.push_str(&v.to_string());
            out.push('\n');
        }
        out
    }

    fn verdict(events: &[Ev]) -> Result<Report, Violation> {
        check_text(&render(events))
    }

    #[test]
    fn the_good_traces_pass() {
        let ok = verdict(&good()).map_err(|v| v.detail).expect("good passes");
        assert_eq!(ok.events, good().len());
        assert!(ok.edges > 10, "the good trace exercises the table");
        let ok = verdict(&good_failures())
            .map_err(|v| v.detail)
            .expect("passes");
        assert_eq!(ok.events, good_failures().len());
    }

    /// The edge ids of the model's precedence table, written out here so that dropping a row of
    /// `PRECEDENCE` fails this list instead of silently shrinking the test.
    const EXPECTED_EDGES: &[&str] = &[
        "store-commit-before-acceptance-row",
        "store-commit-before-replay",
        "store-commit-before-acknowledge",
        "store-commit-before-fail-unstarted",
        "store-commit-before-terminalize",
        "store-commit-before-terminalize-fail",
        "acceptance-row-before-marker",
        "marker-before-enqueue",
        "enqueue-before-attempt",
        "attempt-before-dispatch-marker",
        "acceptance-row-before-assignment-row",
        "dispatch-marker-before-assignment-row",
        "assignment-row-before-delivery",
        "delivery-before-reply",
        "reply-before-terminalize",
        "attempt-before-terminalize-fail",
        "terminal-commit-before-terminal-row",
        "terminal-row-before-claim-retirement",
        "store-commit-before-erase",
    ];

    /// Events that can only follow `target` in the trace under test, transitively through the table.
    fn descendants(target: &str) -> BTreeSet<&'static str> {
        let mut out: BTreeSet<&'static str> = BTreeSet::new();
        let mut frontier = vec![target.to_string()];
        while let Some(next) = frontier.pop() {
            for edge in PRECEDENCE {
                if edge.before.contains(&next.as_str()) && out.insert(edge.after) {
                    frontier.push(edge.after.to_string());
                }
            }
        }
        out
    }

    /// A trace that breaks exactly edge `edge`: the events that lead to `after` without any of its
    /// `before` events or their dependents, then `after`, then `before` (reversed order).
    fn reversed(edge: &Edge, source: &[Ev]) -> Vec<Ev> {
        let mut banned: BTreeSet<&str> = BTreeSet::new();
        for b in edge.before {
            banned.insert(b);
            banned.extend(descendants(b));
        }
        let pos = source
            .iter()
            .position(|(e, _, _)| *e == edge.after)
            .expect("the source trace holds the edge's `after` event");
        let mut out: Vec<Ev> = source[..pos]
            .iter()
            .filter(|(e, _, _)| !banned.contains(e))
            .copied()
            .collect();
        out.push(source[pos]);
        let before = source[..pos]
            .iter()
            .rev()
            .find(|(e, _, _)| edge.before.contains(e))
            .or_else(|| source.iter().find(|(e, _, _)| edge.before.contains(e)))
            .expect("the source trace holds a `before` event");
        out.push(*before);
        out
    }

    #[test]
    fn every_edge_of_the_model_rejects_its_reversed_order() {
        let table_ids: Vec<&str> = PRECEDENCE.iter().map(|e| e.id).collect();
        for expected in EXPECTED_EDGES {
            assert!(
                table_ids.contains(expected),
                "the precedence table lost the row {expected}"
            );
        }
        assert_eq!(table_ids.len(), EXPECTED_EDGES.len(), "unlisted rows");
        let sources = [good(), good_failures()];
        for id in EXPECTED_EDGES {
            let edge = PRECEDENCE
                .iter()
                .find(|e| e.id == *id)
                .expect("row present, checked above");
            let source = sources
                .iter()
                .find(|s| s.iter().any(|(e, _, _)| *e == edge.after))
                .expect("a good trace holds the edge's after event");
            let trace = reversed(edge, source);
            let v = verdict(&trace).expect_err(id);
            assert_eq!(v.edge, *id, "{id}: wrong edge named: {}", v.detail);
            assert_eq!(
                v.seq,
                Some(trace.len() as u64 - 1),
                "{id}: names the event that came too early"
            );
        }
    }

    #[test]
    fn a_missing_attempt_id_an_unknown_event_and_a_stuck_sequence_are_refused() {
        let mut t = good();
        t[8] = ("begin_attempt", Some("T1"), None);
        assert_eq!(
            verdict(&t).expect_err("no attempt").edge,
            "missing-attempt-id"
        );

        let mut t = good();
        t[5] = ("acceptance_appended", Some("T1"), None);
        assert_eq!(verdict(&t).expect_err("unknown").edge, "unknown-event");

        let mut text = render(&good());
        text = text.replace("\"seq\":3", "\"seq\":2");
        let v = check_text(&text).expect_err("sequence");
        assert_eq!(v.edge, "sequence-not-increasing");
        assert_eq!(v.line, 3);

        let t: Vec<Ev> = vec![("store_commit", None, None)];
        assert_eq!(verdict(&t).expect_err("no task").edge, "missing-task-id");
        let t: Vec<Ev> = vec![("crash", Some("T1"), None)];
        assert_eq!(verdict(&t).expect_err("id on global").edge, "unexpected-id");
        let wrong = render(&good()).replace("maos.task-trace.v1", "maos.task-trace.v2");
        assert_eq!(check_text(&wrong).expect_err("schema").edge, "schema");
    }

    #[test]
    fn a_second_terminal_a_stale_attempt_and_work_after_terminal_are_refused() {
        // two terminal writers
        let mut t: Vec<Ev> = good()[..23].to_vec();
        t.push(("terminalize_fail", Some("T1"), Some("A2")));
        assert_eq!(verdict(&t).expect_err("second").edge, "second-terminal");
        // a reply of attempt 1 terminalizes while attempt 2 is current
        let mut t: Vec<Ev> = good()[..21].to_vec();
        t.push(("reply_produced", Some("T1"), Some("A1")));
        t.push(("terminalize", Some("T1"), Some("A1")));
        assert_eq!(
            verdict(&t).expect_err("stale").edge,
            "stale-attempt-terminalizes"
        );
        // a delivery after the terminal commit
        let mut t: Vec<Ev> = good_failures()[..7].to_vec();
        t.push(("assignment_row", Some("TA"), Some("AA1")));
        assert_eq!(verdict(&t).expect_err("late").edge, "work-after-terminal");
        // one delivery per attempt
        let mut t: Vec<Ev> = good()[..12].to_vec();
        t.push(("mailbox_delivery", Some("T1"), Some("A1")));
        assert_eq!(verdict(&t).expect_err("twice").edge, "duplicate-event");
        // a second acceptance row
        let mut t: Vec<Ev> = good()[..6].to_vec();
        t.push(("acceptance_append", Some("T1"), None));
        assert_eq!(verdict(&t).expect_err("twice").edge, "duplicate-event");
        // one attempt id, two tasks
        let t: Vec<Ev> = vec![
            ("store_commit", Some("T1"), None),
            ("store_commit", Some("T2"), None),
            ("acceptance_append", Some("T1"), None),
            ("acceptance_marker", Some("T1"), None),
            ("enqueue", Some("T1"), None),
            ("begin_attempt", Some("T1"), Some("A1")),
            ("dispatch_marker", Some("T2"), Some("A1")),
        ];
        assert_eq!(
            verdict(&t).expect_err("mismatch").edge,
            "attempt-task-mismatch"
        );
    }

    /// A set of traces that exercises no precedence edge fails; one edge anywhere in the set is enough.
    #[test]
    fn a_set_of_traces_that_exercises_no_edge_fails_and_one_edge_in_the_set_is_enough() {
        let dir = std::env::temp_dir().join(format!("check-trace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let write = |name: &str, events: &[Ev]| {
            let path = dir.join(name);
            std::fs::write(&path, render(events)).expect("write trace");
            path.to_string_lossy().into_owned()
        };
        let only_requests = write("req.jsonl", &[("client_request", None, None)]);
        let only_commits = write("commit.jsonl", &[("store_commit", Some("T1"), None)]);
        let with_edge = write(
            "edge.jsonl",
            &[
                ("store_commit", Some("T1"), None),
                ("acknowledge", Some("T1"), None),
            ],
        );
        let root = Path::new("/");
        let err = run(
            root,
            true,
            &[only_requests.clone(), only_commits.clone()],
            false,
        )
        .expect_err("no edge");
        assert!(err.contains("no precedence edge"), "{err}");
        assert!(run(root, true, &[only_requests, only_commits, with_edge], false).is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The names in `docs/formal/transition-map.md` and the events the gate knows are one set, and no
    /// event name is used by two rows.
    #[test]
    fn the_transition_map_and_the_gate_name_the_same_events() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let map = std::fs::read_to_string(root.join("docs/formal/transition-map.md"))
            .expect("docs/formal/transition-map.md is readable");
        let mut mapped: Vec<String> = Vec::new();
        for row in map.lines().filter(|l| l.starts_with("| `")) {
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            // | `action` | `spec operator` | code site | `event` |
            let event = cells.get(4).map(|c| c.trim_matches('`')).unwrap_or("");
            mapped.push(event.to_string());
        }
        let unique: BTreeSet<&String> = mapped.iter().collect();
        assert_eq!(
            unique.len(),
            mapped.len(),
            "an event name appears twice: {mapped:?}"
        );
        let known: BTreeSet<String> = EVENTS.iter().map(|(n, _)| (*n).to_string()).collect();
        let mapped: BTreeSet<String> = mapped.into_iter().collect();
        assert_eq!(mapped, known);
    }

    /// The boundary ADR lists the six exclusions of `model.exclusions`.
    #[test]
    fn the_boundary_adr_lists_every_exclusion() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let dir = root.join("docs/adr");
        let adr = std::fs::read_dir(&dir)
            .expect("docs/adr is readable")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains("ordering-model"))
            })
            .expect("an ADR whose file name holds `ordering-model`");
        let text = std::fs::read_to_string(&adr).expect("the ADR is readable");
        for exclusion in [
            "unbounded_states",
            "hardware_durability",
            "rust_refinement",
            "liveness",
            "external_exactly_once",
            "paired_restore",
        ] {
            assert!(
                text.contains(&format!("`{exclusion}`")),
                "the ADR does not list the exclusion {exclusion}"
            );
        }
    }

    /// The committed sample traces: the good one passes, the reversed one fails naming its edge.
    #[test]
    fn the_committed_sample_traces_behave() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let good = std::fs::read_to_string(root.join("docs/formal/traces/good.jsonl"))
            .expect("good.jsonl is readable");
        assert!(check_text(&good).is_ok());
        let bad = std::fs::read_to_string(root.join("docs/formal/traces/reversed.jsonl"))
            .expect("reversed.jsonl is readable");
        let v = check_text(&bad).expect_err("reversed trace must fail");
        assert_eq!(v.edge, "assignment-row-before-delivery");
    }
}
