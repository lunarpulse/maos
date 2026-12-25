//! Kills at the crash points, as library checks (the graded K01, K02 and K07 run through the Host in story 43.3).
//!
//! Each test starts this test binary again as a child that opens the store and accepts one task, waits until the
//! child prints the announce line of the point (or its own result line), SIGKILLs it, and reads the store in the
//! parent. The child's test function does nothing unless the environment names its directory.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::kit::{door_key, keys_over, request, Fixture, SwitchKms, MASTER_KEY};
use crate::crash::{ACCEPT_BEFORE_COMMIT, COMMIT_SYNC_FAULT};
use crate::{clear_fence, StoreConfig, StoreError, StoredState, SystemClock, TaskStore};

const CHILD_ROOT: &str = "TASK_STORE_TEST_CHILD_ROOT";
const ARM: &str = crate::crash::ARM_VARIABLE;

/// The child: open the store under `$CHILD_ROOT/tasks`, accept one keyed request, report, then wait to be killed.
#[test]
fn child_accept() {
    let Ok(root) = std::env::var(CHILD_ROOT) else {
        return;
    };
    let keys = keys_over(&SwitchKms::new(&MASTER_KEY));
    let store = TaskStore::open(
        StoreConfig::new(PathBuf::from(root).join("tasks")),
        Some(keys),
        Arc::new(SystemClock),
    )
    .expect("the child opens the store");
    let outcome = store.accept(&request("child text", Some(door_key("K"))));
    {
        let mut out = std::io::stdout().lock();
        let _ = match outcome {
            Ok(accepted) => writeln!(out, "accepted {}", accepted.task_id),
            Err(error) => writeln!(out, "refused {}", error.code()),
        };
        let _ = out.flush();
    }
    loop {
        std::thread::park();
    }
}

fn spawn_child(root: &Path, point: Option<&str>) -> Child {
    let mut command = Command::new(std::env::current_exe().expect("this test binary"));
    command
        .args([
            "--exact",
            "tests::task_crash::child_accept",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ROOT, root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(point) = point {
        command.env(ARM, point);
    }
    command.spawn().expect("start the child")
}

/// Read the child's standard output until a line starts with `prefix`, within a minute.
fn read_line_with(child: &mut Child, prefix: &str) -> String {
    let stdout = child.stdout.take().expect("piped output");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            // libtest prints `test <name> ... ` before the first captured-off line, so the prefix may follow it.
            Ok(line) if line.contains(prefix) => {
                return line[line.find(prefix).unwrap_or(0)..].to_owned()
            }
            Ok(_) => {}
            Err(error) => panic!("the child never printed a line starting {prefix:?}: {error}"),
        }
    }
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// K01: a kill inside the accept transaction, before `COMMIT`, leaves no task and no key mapping; the retry of
/// the same request is then accepted once and a second retry is that task.
#[test]
fn k01_kill_before_commit_leaves_no_task_and_the_retry_is_the_task() {
    let fixture = Fixture::new();
    let mut child = spawn_child(fixture.root.path(), Some(ACCEPT_BEFORE_COMMIT));
    let line = read_line_with(&mut child, "crash-point ");
    assert_eq!(line, format!("crash-point {ACCEPT_BEFORE_COMMIT}"));
    kill(&mut child);

    let store = fixture.open();
    assert!(
        store.ledger().expect("ledger").is_empty(),
        "the killed accept committed nothing"
    );
    assert!(store.non_terminal().expect("tasks").is_empty());
    assert!(
        store
            .replay_of(&request("child text", Some(door_key("K"))))
            .expect("replay_of")
            .is_none(),
        "no mapping without a task"
    );
    let first = store
        .accept(&request("child text", Some(door_key("K"))))
        .expect("the retry");
    assert!(!first.replayed);
    let second = store
        .accept(&request("child text", Some(door_key("K"))))
        .expect("the second retry");
    assert!(second.replayed);
    assert_eq!(second.task_id, first.task_id);
    assert_eq!(store.ledger().expect("ledger").len(), 1);
}

/// K03 at crate level: a kill after the commit and its acknowledgement keeps the task with its operation id; the
/// retry finds it instead of making another.
#[test]
fn k03_kill_after_commit_keeps_the_task_and_its_operation_id() {
    let fixture = Fixture::new();
    let mut child = spawn_child(fixture.root.path(), None);
    let line = read_line_with(&mut child, "accepted ");
    let task_id = line.trim_start_matches("accepted ").to_owned();
    kill(&mut child);

    let store = fixture.open();
    let view = store
        .task(&task_id)
        .expect("read")
        .expect("the committed task survives the kill");
    assert_eq!(view.state, StoredState::Accepted);
    assert_eq!(view.operation_id, "op-1");
    let retry = crate::AcceptRequest {
        operation_id: "op-after-restart",
        ..request("child text", Some(door_key("K")))
    };
    let retry = store.accept(&retry).expect("retry");
    assert!(retry.replayed);
    assert_eq!(
        (retry.task_id.as_str(), retry.operation_id.as_str()),
        (task_id.as_str(), "op-1")
    );
    assert_eq!(store.ledger().expect("ledger").len(), 1);
    assert_eq!(
        store.request_text(&task_id).expect("decrypt").as_deref(),
        Some("child text")
    );
}

/// K02 at crate level: the fence a failed durability check wrote is durable: it survives a SIGKILL of the process
/// that raised it, the next open refuses, and after the operator clears it the open reads what committed.
#[test]
fn k02_the_fence_outlives_a_kill_and_the_open_reads_what_committed() {
    let fixture = Fixture::new();
    let mut child = spawn_child(fixture.root.path(), Some(COMMIT_SYNC_FAULT));
    let line = read_line_with(&mut child, "refused ");
    assert_eq!(
        line, "refused task_store_fenced",
        "the caller got the typed fence, not an acknowledgement"
    );
    kill(&mut child);

    let refused = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(refused, Err(StoreError::Fenced { .. })),
        "{:?}",
        refused.err()
    );
    assert!(clear_fence(&fixture.dir()).expect("clear"));
    let store = fixture.open();
    assert_eq!(
        store.ledger().expect("ledger").len(),
        1,
        "the commit preceded the injected sync fault"
    );
}
