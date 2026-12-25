//! Story 24.1 (fix round R1) — what the authenticated operator CARRIES and may READ, through the
//! production loopback listener and the real door:
//!
//! * a header-only ask mints under the HEADER's verified identity, never under the daemon's
//!   ambient `MAOS_SSO_ASSERTION` (an actual directed-task turn reads the assertion seam);
//! * `GET /v1/tasks/{id}` and the remote task poll answer only the operator that created the
//!   task; another operator, the shared bearer and an unknown id are the same 404.

#[cfg(all(feature = "network", unix))]
#[path = "support/operator_trust_fixture_24_1.rs"]
mod operator_trust_fixture_24_1;
#[path = "support/shell_world_16_2.rs"]
mod shell_world;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_bin::assertion_supply;
use maos_bin::directed_task::{
    AssertionCheck, AssertionRefused, DirectedTasks, RowError, RowWrite, RunFailure,
    SpiritRunState, TaskHalt, TaskHost, TaskLimits, TaskRecord, TaskRunner, TaskState,
};
use maos_bin::operator_door::A2aOutboundPort;
use maos_control::{Assertion, OperatorOutcome};

#[path = "support/operator_plane_support_24.rs"]
mod operator_plane_support_24;
use operator_plane_support_24::*;
#[path = "support/ask_task_host_24_1.rs"]
mod ask_task_host_24_1;

const AMBIENT: &str = "ambient-head.ambient-claims.ambient-signature";
const TURN_PID: u32 = 924_101;

#[derive(Default)]
struct Journal {
    replies: Mutex<HashMap<String, String>>,
}

impl TaskHost for Journal {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        1
    }
    fn write_accepted(&self, _record: &TaskRecord) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn write_terminal(&self, _record: &TaskRecord) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn write_store_opened(&self, _store_id: &str) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn retire_claims(&self, _task_id: &str, _spirit_id: &str) -> Result<usize, RowError> {
        Ok(0)
    }
    fn reply_result(&self, task_id: &str) -> Option<(String, u64)> {
        Some((self.replies.lock().unwrap().get(task_id)?.clone(), 2))
    }
    fn orphan_row(&self, _task_id: &str) -> bool {
        false
    }
    fn halt_since(&self, _spirit_id: &str, _since_ns: u64) -> Option<TaskHalt> {
        None
    }
}

/// A turn that "mints" exactly as production does: it enters the scope for its pid with the
/// carried assertion, then resolves the assertion the mint seam supplies.
struct Turn {
    journal: Arc<Journal>,
    minted_under: Mutex<Vec<Option<String>>>,
}

impl TaskRunner for Turn {
    fn run(
        &self,
        task_id: [u8; 16],
        _text: &str,
        carried: Option<&Assertion>,
    ) -> Result<String, RunFailure> {
        let _scope = assertion_supply::enter(TURN_PID, carried).map_err(|_| RunFailure {
            reason: "dispatch_refused",
            detail: "scope busy".into(),
        })?;
        self.minted_under
            .lock()
            .unwrap()
            .push(assertion_supply::supply(TURN_PID));
        self.journal.replies.lock().unwrap().insert(
            ulid::Ulid::from_bytes(task_id).to_string(),
            "the answer".into(),
        );
        Ok("the answer".into())
    }
}

struct AcceptAlice;

impl AssertionCheck for AcceptAlice {
    fn check(&self, assertion: &Assertion) -> Result<(), AssertionRefused> {
        (assertion.expose() == "alice-assertion")
            .then_some(())
            .ok_or(AssertionRefused)
    }
}

fn install_tasks(rig: &Rig) -> (Arc<DirectedTasks>, Arc<Turn>) {
    let journal = Arc::new(Journal::default());
    let tasks = DirectedTasks::new(
        journal.clone(),
        ask_task_host_24_1::store_for(rig),
        TaskLimits::default(),
    );
    tasks.set_assertion_check(Arc::new(AcceptAlice));
    let turn = Arc::new(Turn {
        journal,
        minted_under: Mutex::new(Vec::new()),
    });
    tasks.register(SPIRIT, turn.clone());
    rig.door.set_directed_tasks(Arc::clone(&tasks));
    (tasks, turn)
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// An ask that authenticates with the header ALONE (no body assertion) mints under the header's
/// identity. The daemon's ambient assertion names someone else and must never be the one used.
#[test]
fn a_header_only_ask_mints_under_the_verified_header_identity_not_the_ambient_one() {
    let rig = sso_rig(permit(&alice(), "task.ask", &format!("spirit:{SPIRIT}")));
    let (_tasks, turn) = install_tasks(&rig);
    std::env::set_var("MAOS_SSO_ASSERTION", AMBIENT);
    let reply = call(
        &rig,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/ask"),
        Some("alice-assertion"),
        r#"{"text":"do it"}"#,
    );
    let outcome = (reply.status, reply.body.clone());
    wait_until("the turn to mint", || {
        !turn.minted_under.lock().unwrap().is_empty()
    });
    let minted = turn.minted_under.lock().unwrap().clone();
    std::env::remove_var("MAOS_SSO_ASSERTION");
    assert_eq!(outcome.0, 200, "{}", outcome.1);
    assert_eq!(
        minted,
        vec![Some("alice-assertion".to_owned())],
        "the mint must resolve the header's assertion, not the ambient environment's"
    );
}

/// The task's result is the creator's: Bob (another operator), the shared bearer and an unknown
/// id are indistinguishable 404s; Alice reads her own result.
#[test]
fn a_task_result_is_readable_only_by_the_operator_that_created_it() {
    let rig = sso_rig(permit(&alice(), "task.ask", &format!("spirit:{SPIRIT}")));
    let (tasks, _turn) = install_tasks(&rig);
    let accepted = tasks
        .accept(
            &alice(),
            SPIRIT,
            "do it",
            None,
            Some(&Assertion::parse("alice-assertion").unwrap()),
        )
        .expect("alice's task is accepted");
    let id = accepted.task_id;
    wait_until("the task to finish", || {
        tasks
            .get(&id)
            .unwrap()
            .is_some_and(|record| !matches!(record.state, TaskState::Queued | TaskState::Running))
    });
    let path = format!("/v1/tasks/{id}");
    let absent = call(
        &rig,
        "GET",
        "/v1/tasks/01J9ZZZZZZZZZZZZZZZZZZZZZY",
        Some("bob-assertion"),
        "",
    );
    assert_eq!(absent.status, 404, "{}", absent.body);

    let own = call(&rig, "GET", &path, Some("alice-assertion"), "");
    assert_eq!(own.status, 200, "{}", own.body);
    assert_eq!(own.json()["result"], "the answer");

    for (who, label) in [
        (Some("bob-assertion"), "another operator"),
        (Some("mallory-assertion"), "another issuer, same subject"),
    ] {
        let reply = call(&rig, "GET", &path, who, "");
        assert_eq!(reply.status, 404, "{label}: {}", reply.body);
        assert_eq!(reply.body, absent.body, "{label}: refusal equals absence");
        assert!(!reply.body.contains("the answer"), "{label}");
    }
}

struct Stub;

impl A2aOutboundPort for Stub {
    fn send(&self, _peer: &str, _text: &str) -> OperatorOutcome {
        OperatorOutcome::Completed(
            serde_json::json!({"task_id": "peer-task-1", "state": "working"}),
        )
    }
    fn poll(&self, peer: &str, task_id: &str) -> OperatorOutcome {
        OperatorOutcome::Completed(serde_json::json!({
            "peer": peer,
            "task_id": task_id,
            "text": "peer-secret-text",
        }))
    }
}

/// A remote task is polled only by the operator that sent it.
#[test]
fn a_remote_task_poll_is_answered_only_to_the_operator_that_sent_it() {
    let rig = sso_rig(permit(&alice(), "a2a.send", "peer:p1"));
    rig.door.set_a2a_outbound(Arc::new(Stub));
    let sent = call(
        &rig,
        "POST",
        "/v1/a2a/send",
        Some("alice-assertion"),
        r#"{"peer":"p1","text":"hello"}"#,
    );
    assert_eq!(sent.status, 200, "{}", sent.body);
    let path = "/v1/a2a/send/p1/peer-task-1";
    let own = call(&rig, "GET", path, Some("alice-assertion"), "");
    assert_eq!(own.status, 200, "{}", own.body);
    assert!(own.body.contains("peer-secret-text"));
    let unknown = call(
        &rig,
        "GET",
        "/v1/a2a/send/p1/never-sent",
        Some("alice-assertion"),
        "",
    );
    assert_eq!(unknown.status, 404);
    for who in ["bob-assertion", "mallory-assertion"] {
        let reply = call(&rig, "GET", path, Some(who), "");
        assert_eq!(reply.status, 404, "{who}: {}", reply.body);
        assert_eq!(reply.body, unknown.body, "{who}: refusal equals absence");
        assert!(!reply.body.contains("peer-secret-text"), "{who}");
    }
}
