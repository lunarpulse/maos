//! Story 23-5 (D-23-5-05, -10, -12, -22) — a peer's request reaches a directed task only
//! through the shared consent entry; the task is `a2a`-origin, peer-actor, quota-bounded and
//! readable by its own peer only. The kernel and the Spirit's turn are scripted; no socket.
#![cfg(feature = "network")]
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use maos_a2a_core::cohort::ConsentRuptureSink;
use maos_a2a_core::ConsentRefusalKind;
use maos_bin::a2a_authority::{A2aAuthority, AuthorityRefusal, CancelOutcome};
use maos_bin::directed_task::{
    AcceptError, DirectedTasks, PeerTask, RunFailure, SpiritRunState, TaskHalt, TaskHost,
    TaskLimits, TaskRecord, TaskRunner, TaskState, INTENT_A2A_SEND, ORIGIN_A2A, ORIGIN_DOOR,
};
use maos_bin::host_config::HostConfig;
use maos_domain::frame::IacFrame;

const WAIT: Duration = Duration::from_secs(20);

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[derive(Default)]
struct FakeHost {
    events: Mutex<Vec<String>>,
    accepted: Mutex<HashMap<String, TaskRecord>>,
    terminals: Mutex<HashMap<String, TaskRecord>>,
    /// The next accept-row write panics (a Transparency Log SQLite failure).
    panic_next_accept: std::sync::atomic::AtomicBool,
    /// The next accept-row write blocks on `stall` until it is released.
    stall_accept: std::sync::atomic::AtomicBool,
    stalled: AtomicUsize,
    stall: Gate,
    /// No reply row is journaled for any task.
    no_reply: std::sync::atomic::AtomicBool,
}

impl TaskHost for FakeHost {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64
    }
    fn write_accepted(&self, record: &TaskRecord) -> Result<(), String> {
        if self.panic_next_accept.swap(false, Ordering::SeqCst) {
            panic!("the Transparency Log write failed");
        }
        if self.stall_accept.swap(false, Ordering::SeqCst) {
            self.stalled.fetch_add(1, Ordering::SeqCst);
            self.stall.hold();
        }
        self.events
            .lock()
            .unwrap()
            .push(format!("accepted:{}", record.task_id));
        self.accepted
            .lock()
            .unwrap()
            .insert(record.task_id.clone(), record.clone());
        Ok(())
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<(), String> {
        self.terminals
            .lock()
            .unwrap()
            .insert(record.task_id.clone(), record.clone());
        Ok(())
    }
    fn reply_result(&self, task_id: &str) -> Option<(String, u64)> {
        // The journaled reply row: a peer's task completes only on it, never on the runner's
        // raw answer.
        if self.no_reply.load(Ordering::SeqCst) {
            return None;
        }
        self.accepted
            .lock()
            .unwrap()
            .contains_key(task_id)
            .then(|| ("journaled answer".to_owned(), self.now_ns()))
    }
    fn orphan_row(&self, _task_id: &str) -> bool {
        false
    }
    fn halt_since(&self, _spirit_id: &str, _since_ns: u64) -> Option<TaskHalt> {
        None
    }
    fn find_key(&self, _key_hash: &str) -> Option<String> {
        None
    }
    fn read_back(&self, task_id: &str) -> Option<TaskRecord> {
        if let Some(terminal) = self.terminals.lock().unwrap().get(task_id) {
            return Some(terminal.clone());
        }
        let mut record = self.accepted.lock().unwrap().get(task_id)?.clone();
        record.state = TaskState::Interrupted;
        Some(record)
    }
}

/// Holds every turn until released; counts which entry point the pump used.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
    plain_runs: AtomicUsize,
    peer_runs: Mutex<Vec<(String, String)>>,
}

impl Gate {
    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
    fn hold(&self) {
        let mut open = self.open.lock().unwrap();
        let until = Instant::now() + WAIT;
        while !*open {
            let left = until.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the gate was never released");
            open = self.changed.wait_timeout(open, left).unwrap().0;
        }
    }
}

/// Implements both entry points.
struct PeerAwareRunner(Arc<Gate>);

impl TaskRunner for PeerAwareRunner {
    fn run(
        &self,
        _task_id: [u8; 16],
        _text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.0.plain_runs.fetch_add(1, Ordering::SeqCst);
        self.0.hold();
        Ok("door answer".into())
    }

    fn run_peer(
        &self,
        _task_id: [u8; 16],
        text: &str,
        peer: &PeerTask<'_>,
    ) -> Result<String, RunFailure> {
        self.0
            .peer_runs
            .lock()
            .unwrap()
            .push((peer.peer.to_owned(), peer.intent.to_owned()));
        self.0.hold();
        Ok(format!("peer answer to {text}"))
    }
}

/// Implements only `run`: the default `run_peer` must refuse.
struct DoorOnlyRunner(Arc<Gate>);

impl TaskRunner for DoorOnlyRunner {
    fn run(
        &self,
        _task_id: [u8; 16],
        _text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.0.plain_runs.fetch_add(1, Ordering::SeqCst);
        Ok("ran with the operator's authority".into())
    }
}

#[derive(Default)]
struct Ruptures(Mutex<Vec<IacFrame>>);

impl ConsentRuptureSink for Ruptures {
    fn append(&self, frame: &IacFrame) -> Result<(), String> {
        self.0.lock().unwrap().push(frame.clone());
        Ok(())
    }
}

struct World {
    host: Arc<FakeHost>,
    tasks: Arc<DirectedTasks>,
    authority: A2aAuthority,
    ruptures: Arc<Ruptures>,
    gate: Arc<Gate>,
    _dir: tempfile::TempDir,
}

const HOST_TOML: &str = r#"
[host.a2a]
bind = "127.0.0.1:7643"
public_url = "https://agents.example.com"
tls_cert = "cert.pem"
tls_key = "key.pem"

[[host.a2a.expose]]
spirit = "canary-spirit-id"
alias = "mira"

[[host.a2a.expose]]
spirit = "other-spirit"
alias = "other"

[[host.a2a.peer]]
name = "acme"
issuer = "https://idp.acme.example"
subject = "agent-7"
intents = { mira = ["a2a-task:send", "a2a-task:read", "a2a-task:cancel"] }

[[host.a2a.peer]]
name = "reader"
cert_fingerprint = "sha256:@FP@"
intents = { mira = ["a2a-task:read"] }

[[host.a2a.peer]]
name = "rival"
issuer = "https://idp.rival.example"
subject = "agent-9"
intents = { mira = ["a2a-task:send", "a2a-task:read"], other = ["a2a-task:send"] }

[[host.a2a.peer]]
name = "third"
issuer = "https://idp.third.example"
subject = "agent-3"
intents = { mira = ["a2a-task:send"] }
"#;

async fn world(limits: TaskLimits, peer_aware: bool) -> World {
    let ruptures = Arc::new(Ruptures::default());
    let mut world = world_with(limits, peer_aware, ruptures.clone()).await;
    world.ruptures = ruptures;
    world
}

async fn world_with(
    limits: TaskLimits,
    peer_aware: bool,
    sink: Arc<dyn ConsentRuptureSink>,
) -> World {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cert.pem"), b"c").unwrap();
    std::fs::write(dir.path().join("key.pem"), b"k").unwrap();
    let path = dir.path().join("host.toml");
    let fingerprint = format!("{}1", "0".repeat(63));
    std::fs::write(&path, HOST_TOML.replace("@FP@", &fingerprint)).unwrap();
    let config = HostConfig::load(&path).expect("valid host file");
    let a2a = Arc::new(config.a2a().expect("a2a table").clone());
    let host = Arc::new(FakeHost::default());
    let tasks = DirectedTasks::new(host.clone(), limits);
    let gate = Arc::new(Gate::default());
    let runner: Arc<dyn TaskRunner> = if peer_aware {
        Arc::new(PeerAwareRunner(gate.clone()))
    } else {
        Arc::new(DoorOnlyRunner(gate.clone()))
    };
    tasks.register("canary-spirit-id", runner.clone());
    tasks.register("other-spirit", runner);
    let authority = A2aAuthority::new(a2a, tasks.clone(), sink).await;
    World {
        host,
        tasks,
        authority,
        ruptures: Arc::new(Ruptures::default()),
        gate,
        _dir: dir,
    }
}

fn limits() -> TaskLimits {
    TaskLimits {
        orphan_grace: Duration::ZERO,
        ..TaskLimits::default()
    }
}

#[tokio::test]
async fn an_authorized_send_mints_an_a2a_task_for_the_peer_before_delivery() {
    let w = world(limits(), true).await;
    let auth = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    let accepted = w
        .authority
        .send_message(&auth, "hello", Some("m-1"))
        .unwrap()
        .unwrap();
    wait_until("the peer turn", || {
        !w.gate.peer_runs.lock().unwrap().is_empty()
    });
    let record = w.tasks.get(&accepted.task_id).unwrap();
    assert_eq!(record.origin, ORIGIN_A2A);
    assert_eq!(record.actor, "acme");
    assert_eq!(record.spirit_id, "canary-spirit-id");
    // The accept row is the first event, and the pump never took the door's entry point.
    assert_eq!(
        w.host.events.lock().unwrap().first().unwrap(),
        &format!("accepted:{}", accepted.task_id)
    );
    assert_eq!(w.gate.plain_runs.load(Ordering::SeqCst), 0);
    assert_eq!(
        w.gate.peer_runs.lock().unwrap()[0],
        ("acme".to_owned(), INTENT_A2A_SEND.to_owned())
    );
    w.gate.release();
    wait_until("completion", || {
        w.tasks.get(&accepted.task_id).unwrap().state == TaskState::Completed
    });
    assert!(
        w.ruptures.0.lock().unwrap().is_empty(),
        "an admission writes no rupture"
    );
}

#[tokio::test]
async fn a_runner_without_a_peer_shape_refuses_instead_of_running_as_the_operator() {
    let w = world(limits(), false).await;
    let auth = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    let accepted = w.authority.send_message(&auth, "x", None).unwrap().unwrap();
    wait_until("the refusal", || {
        w.tasks.get(&accepted.task_id).unwrap().state == TaskState::Failed
    });
    assert_eq!(
        w.tasks.get(&accepted.task_id).unwrap().reason.as_deref(),
        Some("peer_origin_unsupported")
    );
    assert_eq!(w.gate.plain_runs.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn refusals_mint_nothing_and_a_denial_earns_one_rupture() {
    let w = world(limits(), true).await;
    // Granted on `mira` only: another alias, and an intent it was not granted.
    for (peer, alias, intent) in [
        ("reader", "mira", "a2a-task:send"),
        ("acme", "other", "a2a-task:send"),
        ("acme", "nonexistent", "a2a-task:send"),
    ] {
        assert_eq!(
            w.authority
                .authorize(peer, alias, intent)
                .await
                .unwrap_err(),
            AuthorityRefusal::Consent(ConsentRefusalKind::Denied),
            "{peer} {alias} {intent}"
        );
    }
    assert_eq!(w.ruptures.0.lock().unwrap().len(), 3);
    // No row for a string the caller chose, an unknown peer, or an unknown intent.
    assert_eq!(
        w.authority
            .authorize("acme", "Bad Alias!", "a2a-task:send")
            .await
            .unwrap_err(),
        AuthorityRefusal::MalformedAlias
    );
    assert_eq!(
        w.authority
            .authorize("nobody", "mira", "a2a-task:send")
            .await
            .unwrap_err(),
        AuthorityRefusal::UnknownPeer
    );
    assert_eq!(
        w.authority
            .authorize("acme", "mira", "cohort:digest-read")
            .await
            .unwrap_err(),
        AuthorityRefusal::UnsupportedIntent
    );
    assert_eq!(w.ruptures.0.lock().unwrap().len(), 3);
    // The rupture rows name the public alias, never the Spirit id.
    for frame in w.ruptures.0.lock().unwrap().iter() {
        assert!(!format!("{frame:?}").contains("canary-spirit-id"));
    }
    assert!(
        w.host.events.lock().unwrap().is_empty(),
        "no accept row, no task id"
    );
    assert_eq!(w.tasks.counts().queued, 0);
}

#[tokio::test]
async fn an_authorization_is_good_for_its_own_intent_only() {
    let w = world(limits(), true).await;
    let read = w
        .authority
        .authorize("acme", "mira", "a2a-task:read")
        .await
        .unwrap();
    assert_eq!(
        w.authority.send_message(&read, "x", None).unwrap_err(),
        AuthorityRefusal::WrongIntent
    );
    assert_eq!(
        w.authority.cancel_task(&read, "x").unwrap_err(),
        AuthorityRefusal::WrongIntent
    );
    let send = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    assert_eq!(
        w.authority.get_task(&send, "x").unwrap_err(),
        AuthorityRefusal::WrongIntent
    );
}

#[tokio::test]
async fn a_peer_reads_only_its_own_tasks() {
    let w = world(limits(), true).await;
    let acme_send = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    let mine = w
        .authority
        .send_message(&acme_send, "a", None)
        .unwrap()
        .unwrap();
    let door = w
        .tasks
        .accept(&operator_actor(), "canary-spirit-id", "door", None, None)
        .unwrap();
    assert_eq!(w.tasks.get(&door.task_id).unwrap().origin, ORIGIN_DOOR);
    assert_eq!(
        w.tasks.get(&door.task_id).unwrap().actor,
        operator_actor().key()
    );

    let acme_read = w
        .authority
        .authorize("acme", "mira", "a2a-task:read")
        .await
        .unwrap();
    let rival_read = w
        .authority
        .authorize("rival", "mira", "a2a-task:read")
        .await
        .unwrap();
    assert!(w
        .authority
        .get_task(&acme_read, &mine.task_id)
        .unwrap()
        .is_some());
    // Another peer's task, the door's task and an unknown id are all the same `None`.
    assert!(w
        .authority
        .get_task(&rival_read, &mine.task_id)
        .unwrap()
        .is_none());
    assert!(w
        .authority
        .get_task(&acme_read, &door.task_id)
        .unwrap()
        .is_none());
    assert!(w
        .authority
        .get_task(&acme_read, "01ARZ3NDEKTSV4RRFFQ69G5FAV")
        .unwrap()
        .is_none());

    let listed = w.authority.list_tasks(&acme_read).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].task_id, mine.task_id);
    assert!(w.authority.list_tasks(&rival_read).unwrap().is_empty());

    // Cancel: owned is not cancelable, everything else is not found.
    let cancel = w
        .authority
        .authorize("acme", "mira", "a2a-task:cancel")
        .await
        .unwrap();
    assert_eq!(
        w.authority.cancel_task(&cancel, &mine.task_id).unwrap(),
        CancelOutcome::NotCancelable
    );
    assert_eq!(
        w.authority.cancel_task(&cancel, &door.task_id).unwrap(),
        CancelOutcome::NotFound
    );
    w.gate.release();
}

#[tokio::test]
async fn a_repeated_message_id_is_one_task_per_peer() {
    let w = world(limits(), true).await;
    let acme = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    let rival = w
        .authority
        .authorize("rival", "mira", "a2a-task:send")
        .await
        .unwrap();
    let first = w
        .authority
        .send_message(&acme, "a", Some("same"))
        .unwrap()
        .unwrap();
    let again = w
        .authority
        .send_message(&acme, "a", Some("same"))
        .unwrap()
        .unwrap();
    let other = w
        .authority
        .send_message(&rival, "a", Some("same"))
        .unwrap()
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.task_id, first.task_id);
    assert!(!other.replayed);
    assert_ne!(other.task_id, first.task_id);
    assert_eq!(
        w.host
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.starts_with("accepted:"))
            .count(),
        2
    );
    w.gate.release();
}

#[tokio::test]
async fn the_a2a_quotas_leave_the_door_its_room() {
    let w = world(
        TaskLimits {
            a2a_peer: 2,
            a2a_host: 3,
            per_spirit: 6,
            ..limits()
        },
        true,
    )
    .await;
    let acme = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    let rival = w
        .authority
        .authorize("rival", "mira", "a2a-task:send")
        .await
        .unwrap();
    let rival_other = w
        .authority
        .authorize("rival", "other", "a2a-task:send")
        .await
        .unwrap();
    for n in 0..2 {
        w.authority
            .send_message(&acme, "t", Some(&format!("a{n}")))
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        w.authority
            .send_message(&acme, "t", Some("a2"))
            .unwrap()
            .unwrap_err(),
        AcceptError::QueueFull {
            scope: "a2a_peer",
            limit: 2
        }
    );
    w.authority
        .send_message(&rival, "t", Some("r0"))
        .unwrap()
        .unwrap();
    // Three a2a tasks Host-wide: the fourth, from anyone, is refused.
    assert_eq!(
        w.authority
            .send_message(&rival_other, "t", Some("r1"))
            .unwrap()
            .unwrap_err(),
        AcceptError::QueueFull {
            scope: "a2a_host",
            limit: 3
        }
    );
    // The operator's door still accepts into the same Spirit and the other one.
    w.tasks
        .accept(&operator_actor(), "canary-spirit-id", "door", None, None)
        .unwrap();
    w.tasks
        .accept(&operator_actor(), "other-spirit", "door", None, None)
        .unwrap();
    w.gate.release();
}

#[test]
fn the_a2a_room_of_one_spirit_is_half_of_its_queue_never_a_free_field() {
    let defaults = TaskLimits::default();
    assert_eq!((defaults.a2a_peer, defaults.a2a_host), (8, 128));
    assert_eq!(defaults.a2a_spirit_room(), 16);
    let small = |per_spirit| TaskLimits {
        per_spirit,
        ..TaskLimits::default()
    };
    assert_eq!(small(6).a2a_spirit_room(), 3);
    assert_eq!(small(7).a2a_spirit_room(), 3);
    assert_eq!(small(2).a2a_spirit_room(), 1);
    // No floor: a queue of one (or none) has no room for peers, so the door keeps its slot.
    assert_eq!(small(1).a2a_spirit_room(), 0);
    assert_eq!(small(0).a2a_spirit_room(), 0);
}

/// Guards R6: with `per_spirit = 1` the room is 0. A floor of 1 gives a peer the Spirit's only
/// queue slot and the operator's `ask` then answers `QueueFull`; with no floor the peer is
/// refused as `a2a_spirit` (limit 0) and the door's task is accepted.
#[tokio::test]
async fn a_queue_of_one_admits_no_peer_task_and_keeps_its_slot_for_the_door() {
    let w = world(
        TaskLimits {
            per_spirit: 1,
            ..limits()
        },
        true,
    )
    .await;
    let acme = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    assert_eq!(
        w.authority
            .send_message(&acme, "t", Some("k0"))
            .unwrap()
            .unwrap_err(),
        AcceptError::QueueFull {
            scope: "a2a_spirit",
            limit: 0
        }
    );
    w.tasks
        .accept(&operator_actor(), "canary-spirit-id", "door", None, None)
        .unwrap();
    w.gate.release();
}

/// Guards N1: under the DEFAULT limits several peers (each within its own cap of 8) fill the
/// per-Spirit `a2a` room, the next peer task is refused as `a2a_spirit`, and the operator's
/// door still accepts into the same Spirit. Without the derived room the shared per-Spirit
/// queue (32) fills with peer tasks (3 peers x 8 + more) and the door's `accept` answers
/// `QueueFull`.
#[tokio::test]
async fn peers_filling_the_a2a_room_under_the_default_limits_never_refuse_the_door() {
    let w = world(limits(), true).await;
    let room = TaskLimits::default().a2a_spirit_room();
    assert_eq!(room, 16);
    let mut accepted = 0;
    let mut refused = None;
    'fill: for peer in ["acme", "rival", "third"] {
        let auth = w
            .authority
            .authorize(peer, "mira", "a2a-task:send")
            .await
            .unwrap();
        for n in 0..8 {
            match w
                .authority
                .send_message(&auth, "t", Some(&format!("{peer}-{n}")))
                .unwrap()
            {
                Ok(_) => accepted += 1,
                Err(error) => {
                    refused = Some(error);
                    break 'fill;
                }
            }
        }
    }
    assert_eq!(accepted, room, "peers hold exactly the derived room");
    assert_eq!(
        refused,
        Some(AcceptError::QueueFull {
            scope: "a2a_spirit",
            limit: room
        })
    );
    // The other half of the queue is the operator's: sixteen door tasks all succeed.
    for n in 0..room {
        w.tasks
            .accept(&operator_actor(), "canary-spirit-id", "door", None, None)
            .unwrap_or_else(|error| panic!("door task {n} refused: {error:?}"));
    }
    w.gate.release();
}

/// Guards N1: one peer at its own default cap (8) leaves the room's other half to peers
/// and the door both; a peer cap above the room is a configuration refusal elsewhere.
#[tokio::test]
async fn one_peer_at_its_default_cap_cannot_fill_the_a2a_room() {
    let w = world(limits(), true).await;
    let acme = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    for n in 0..8 {
        w.authority
            .send_message(&acme, "t", Some(&format!("k{n}")))
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        w.authority
            .send_message(&acme, "t", Some("k8"))
            .unwrap()
            .unwrap_err(),
        AcceptError::QueueFull {
            scope: "a2a_peer",
            limit: 8
        }
    );
    w.tasks
        .accept(&operator_actor(), "canary-spirit-id", "door", None, None)
        .unwrap();
    w.gate.release();
}

#[tokio::test]
async fn a_panicking_accept_write_leaves_no_provisional_entry_and_the_message_id_retries_clean() {
    let w = world(limits(), true).await;
    let auth = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    w.host.panic_next_accept.store(true, Ordering::SeqCst);
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = w.authority.send_message(&auth, "x", Some("m-panic"));
    }));
    assert!(crashed.is_err(), "the fake log write panics");
    assert_eq!(w.tasks.counts().queued, 0);
    assert!(w.host.events.lock().unwrap().is_empty());
    // The same messageId is accepted again, as a fresh task, with no wait on the dead entry.
    let started = Instant::now();
    let again = w
        .authority
        .send_message(&auth, "x", Some("m-panic"))
        .unwrap()
        .unwrap();
    assert!(!again.replayed);
    assert!(started.elapsed() < Duration::from_secs(5));
    w.gate.release();
    wait_until("the retried task", || {
        w.tasks.get(&again.task_id).unwrap().state == TaskState::Completed
    });
}

#[tokio::test]
async fn a_repeat_waiting_on_a_stuck_accept_write_is_refused_after_a_bounded_wait() {
    let w = world(limits(), true).await;
    w.tasks.set_key_wait(Duration::from_millis(300));
    let auth = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    w.host.stall_accept.store(true, Ordering::SeqCst);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| w.authority.send_message(&auth, "x", Some("m-stuck")));
        wait_until("the stuck accept write", || {
            w.host.stalled.load(Ordering::SeqCst) == 1
        });
        let started = Instant::now();
        let refused = w
            .authority
            .send_message(&auth, "x", Some("m-stuck"))
            .unwrap()
            .unwrap_err();
        assert_eq!(
            refused,
            AcceptError::QueueFull {
                scope: "a2a_message_key",
                limit: 1
            }
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        w.host.stall.release();
        let accepted = first.join().unwrap().unwrap().unwrap();
        assert!(!accepted.replayed);
    });
    w.gate.release();
}

fn rupture_rows(path: &std::path::Path) -> i64 {
    let conn = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn.query_row(
        "SELECT COUNT(*) FROM transparency_log WHERE kind = ?1",
        [maos_iac::adapter::transparency_log::FrameKind::ConsentRupture as i64],
        |row| row.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn a_denial_journals_exactly_one_rupture_row_through_the_real_transparency_log() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transparency.sqlite");
    let log = Arc::new(
        maos_iac::adapter::transparency_log::TransparencyLogAdapter::open(&path, 1)
            .expect("open the log file"),
    );
    let w = world_with(
        limits(),
        true,
        Arc::new(maos_cohort::CohortRuptureLogSink::new(log)),
    )
    .await;
    assert_eq!(rupture_rows(&path), 0);
    // Unexposed alias, then a peer admitted for another alias only, then each repeated:
    // exactly one row per denial, and never a task or an accept row.
    let mut expected = 0;
    for (peer, alias) in [
        ("acme", "nonexistent"),
        ("acme", "other"),
        ("reader", "other"),
        ("acme", "nonexistent"),
        ("acme", "other"),
    ] {
        assert_eq!(
            w.authority
                .authorize(peer, alias, "a2a-task:send")
                .await
                .unwrap_err(),
            AuthorityRefusal::Consent(ConsentRefusalKind::Denied),
            "{peer} {alias}"
        );
        expected += 1;
        assert_eq!(rupture_rows(&path), expected, "{peer} {alias}");
    }
    // A malformed alias, an unknown peer and an unknown intent write no row.
    for (peer, alias, intent) in [
        ("acme", "Bad Alias!", "a2a-task:send"),
        ("nobody", "mira", "a2a-task:send"),
        ("acme", "mira", "cohort:digest-read"),
    ] {
        assert!(w.authority.authorize(peer, alias, intent).await.is_err());
    }
    assert_eq!(rupture_rows(&path), expected);
    // The rows name the public alias, never the Spirit id behind it.
    let conn = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap();
    let leaks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM transparency_log WHERE from_spirit_id LIKE '%canary-spirit-id%' OR to_spirit_id LIKE '%canary-spirit-id%' OR CAST(payload_redacted AS TEXT) LIKE '%canary-spirit-id%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(leaks, 0);
    assert!(w.host.events.lock().unwrap().is_empty(), "no accept row");
    assert_eq!(w.tasks.counts().queued, 0);
}

#[tokio::test]
async fn a_peer_never_receives_the_runners_raw_answer_when_no_reply_row_exists() {
    let w = world(limits(), true).await;
    w.host.no_reply.store(true, Ordering::SeqCst);
    let auth = w
        .authority
        .authorize("acme", "mira", "a2a-task:send")
        .await
        .unwrap();
    let accepted = w.authority.send_message(&auth, "x", None).unwrap().unwrap();
    w.gate.release();
    wait_until("the typed failure", || {
        w.tasks.get(&accepted.task_id).unwrap().state == TaskState::Failed
    });
    let record = w.tasks.get(&accepted.task_id).unwrap();
    assert_eq!(record.reason.as_deref(), Some("reply_unavailable"));
    assert_eq!(record.result, None, "the raw answer never reaches a peer");
}

/// The authenticated operator a door-submitted task is accepted for (Story 24.1): the shared
/// bearer's principal, which these fixtures use wherever they previously had the `director`
/// default.
fn operator_actor() -> maos_domain::ports::OperatorPrincipal {
    maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    )
}
