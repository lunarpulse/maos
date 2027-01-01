//! Story 43.8 — the recovery cases of the one replay-safe class, `native.mira.peer_signal`: an A2A peer sends a signal
//! to the native Mira of a real Host that lists the class, the Host is killed at a boundary of the dispatch and
//! restarted, and recovery runs the task again with no inference port.
//!
//! A peer's task is not served to the operator door, so its outcome is read from the store (the authority) and
//! checked against the peer's own `GetTask`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{SocketAddr, TcpListener};
use std::time::{Duration, Instant};

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status, TaskResult};
use maos_iac::adapter::transparency_log::FrameKind;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

use crate::a2a_fixture::{rpc_body, rpc_post, send_params, Conn, Identity};
use crate::graded::{labelled, not_reached, Out};
use crate::host::{Cast, Host, WAIT};

const ALIAS: &str = "front";
/// A known metric: Mira diagnoses it with no completion, so the text is of the replay-safe class.
const SIGNAL: &str =
    r#"{"subject":"orders-api","metric":"error_rate","observed":0.42,"baseline":0.02}"#;

/// A loopback port the Host binds again after each kill. It lies below the kernel's ephemeral range, where no `bind`
/// to port 0 and no outgoing connection can take it in between, and each call starts from an offset of its own.
fn free_port() -> u16 {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let seed = (std::process::id() as usize)
        .wrapping_mul(613)
        .wrapping_add(nth.wrapping_mul(7_919));
    (0..4_096)
        .map(|step| 20_480 + ((seed + step) % 12_288) as u16)
        .find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free loopback port below the ephemeral range")
}

struct Peer {
    host: Host,
    server: Identity,
    client: Identity,
    addr: SocketAddr,
    boots: usize,
}

impl Peer {
    fn new() -> Self {
        let host = Host::new(Cast {
            installed: true,
            native: false,
        });
        let server = Identity::new(&["localhost", "127.0.0.1"]);
        let client = Identity::new(&["acme"]);
        let port = free_port();
        let dir = host.config.parent().expect("the Host file's directory");
        std::fs::write(dir.join("server.pem"), &server.cert_pem).unwrap();
        std::fs::write(dir.join("server.key"), &server.key_pem).unwrap();
        let mut config = std::fs::read_to_string(&host.config).expect("the Host file");
        config.push_str(&format!(
            "\n[[host.spirits]]\nmanifest = '{mira}'\n\
             \n[host.tasks]\nreplay_safe_classes = ['native.mira.peer_signal']\n\
             \n[host.a2a]\nbind = '127.0.0.1:{port}'\npublic_url = 'https://localhost:{port}'\n\
             tls_cert = 'server.pem'\ntls_key = 'server.key'\n\
             \n[[host.a2a.expose]]\nspirit = 'mira'\nalias = '{ALIAS}'\n\
             \n[[host.a2a.peer]]\nname = 'acme'\ncert_fingerprint = '{fingerprint}'\n\
             intents = {{ {ALIAS} = ['a2a-task:send', 'a2a-task:read'] }}\n",
            mira = crate::support::root()
                .join("spirits/mira/manifest.toml")
                .display(),
            fingerprint = client.fingerprint(),
        ));
        std::fs::write(&host.config, config).expect("expose mira to the peer");
        Self {
            host,
            server,
            client,
            addr: ([127, 0, 0, 1], port).into(),
            boots: 0,
        }
    }

    /// Start the Host armed at `point`; `ready` waits for its listener.
    fn boot(&mut self, point: Option<&str>, ready: bool) {
        self.host.boot_armed(point, ready);
        self.boots += 1;
        if ready {
            self.await_listener();
        }
    }

    fn await_listener(&self) {
        let until = Instant::now() + WAIT;
        // A Host killed during its boot never serves, so count the lines this far, not the boots.
        while self
            .host
            .stderr()
            .matches("A2A v1.0 listener serving on")
            .count()
            == 0
            || std::net::TcpStream::connect(self.addr).is_err()
        {
            assert!(
                Instant::now() < until,
                "the listener never came up:\n{}",
                self.host.stderr()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let body = rpc_body(json!(1), method, params);
        Conn::open(self.addr, &self.server, Some(&self.client))
            .exchange(&rpc_post(ALIAS, Some("1.0"), None, &body))
            .expect("an HTTP response")
            .json()
    }

    /// Send the signal once, returning at once; the task's id.
    fn send(&self, message_id: &str) -> Option<String> {
        let reply = self.rpc("SendMessage", send_params(message_id, &[SIGNAL], true));
        reply["result"]["task"]["id"].as_str().map(str::to_owned)
    }

    fn wire_state(&self, id: &str) -> String {
        let reply = self.rpc("GetTask", json!({ "id": id }));
        reply["result"]["status"]["state"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    /// The stored state and reason of `id`.
    fn stored(&self, id: &str) -> (String, Option<String>) {
        let conn = Connection::open_with_flags(
            self.host.store_dir().join("task-store.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the task store opens");
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn.query_row(
            "SELECT state, reason FROM task WHERE task_id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the task is stored")
    }

    fn await_end(&self, id: &str) -> (String, Option<String>) {
        let until = Instant::now() + WAIT;
        loop {
            let stored = self.stored(id);
            if !matches!(stored.0.as_str(), "accepted" | "running") || Instant::now() >= until {
                return stored;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn await_delivery(&self, id: &str, deliveries: u32) -> bool {
        let until = Instant::now() + Duration::from_secs(30);
        while self.host.runner_deliveries(id) < deliveries {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    fn inference_rows(&self) -> i64 {
        self.host
            .journal()
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE kind = ?1",
                [FrameKind::InferenceCall as i64],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn result(
        mut self,
        out: &Out,
        case: &str,
        point: &str,
        id: &str,
        at_kill: &BTreeSet<String>,
        mut observed: Vec<String>,
        note: String,
    ) -> CaseResult {
        std::thread::sleep(Duration::from_secs(2));
        let (state, reason) = self.stored(id);
        let wire = self.wire_state(id);
        let outcome = match state.as_str() {
            "failed" => format!("failed:{}", reason.as_deref().unwrap_or("unspecified")),
            other => other.to_owned(),
        };
        let deliveries: BTreeMap<String, u32> = self.host.runner_deliveries_by_attempt(id);
        let ids = self.host.store_ledger();
        if self.inference_rows() == 0 {
            observed.push("inference_port_never_called".to_owned());
        }
        self.host.stop("-TERM");
        CaseResult {
            id: case.to_owned(),
            status: Status::Reached,
            trigger: Some(announce(point)),
            preparation_ids: Vec::new(),
            ledger: labelled(&ids, "t1"),
            ledger_at_kill: Some(labelled(at_kill, "t1")),
            evidence: out.standard_evidence(&case.replace('/', "-"), &self.host, at_kill, &ids),
            tasks: vec![TaskResult {
                id: id.to_owned(),
                acknowledged: true,
                outcomes: vec![outcome],
                last_state: Some(state),
                deliveries,
                legacy_deliveries: 0,
                effect_observations: None,
            }],
            observed,
            not_measured: Vec::new(),
            rows_at_kill: Vec::new(),
            note: Some(format!("{note}; wire state: {wire}")),
        }
    }
}

/// Keep only the observations the frozen case names.
fn only(mut result: CaseResult, names: &[&str]) -> CaseResult {
    result
        .observed
        .retain(|seen| names.contains(&seen.as_str()));
    result
}

/// Send, stop at `point` (after `delivered` deliveries) and kill there. The Host is left dead.
fn killed_at(
    case: &str,
    point: &str,
    delivered: u32,
) -> Result<(Peer, String, String, BTreeSet<String>), CaseResult> {
    let trigger = announce(point);
    let mut peer = Peer::new();
    peer.boot(Some(point), true);
    let Some(id) = peer.send("recovery") else {
        return Err(not_reached(
            case,
            &trigger,
            "the send was refused".to_owned(),
        ));
    };
    if !peer.host.wait_announce(point, Duration::from_secs(60)) {
        return Err(not_reached(
            case,
            &trigger,
            "the point never came".to_owned(),
        ));
    }
    if !peer.await_delivery(&id, delivered) {
        return Err(not_reached(
            case,
            &trigger,
            "no delivery was seen".to_owned(),
        ));
    }
    let live = peer.wire_state(&id);
    if let Err(error) = peer.host.kill_at_point(point) {
        return Err(not_reached(
            case,
            &trigger,
            format!("the kill failed: {error}"),
        ));
    }
    let at_kill = peer.host.store_ledger();
    Ok((peer, id, live, at_kill))
}

/// Kill at `point` once, restart unarmed, read the end.
fn kill_restart(out: &Out, case: &str, point: &str, delivered: u32) -> CaseResult {
    let (mut peer, id, live, at_kill) = match killed_at(case, point, delivered) {
        Ok(killed) => killed,
        Err(unreached) => return unreached,
    };
    peer.boot(None, true);
    let after = peer.await_end(&id);
    let mut observed = Vec::new();
    if live != "TASK_STATE_COMPLETED" {
        observed.push("no_caller_saw_terminal_answer_before_commit".to_owned());
    }
    let note = format!("live: {live}; after: {after:?}");
    peer.result(out, case, point, &id, &at_kill, observed, note)
}

pub(crate) fn k09(out: &Out) -> CaseResult {
    only(
        kill_restart(out, "K09", "dispatch.after_marker", 0),
        &["inference_port_never_called"],
    )
}

pub(crate) fn k11_native(out: &Out) -> CaseResult {
    only(
        kill_restart(out, "K11/native_peer_signal", "runner.mid_turn", 1),
        &["inference_port_never_called"],
    )
}

pub(crate) fn k12_safe(out: &Out) -> CaseResult {
    only(
        kill_restart(out, "K12/peer_signal_safe", "reply.after_reply_row", 1),
        &[
            "no_caller_saw_terminal_answer_before_commit",
            "inference_port_never_called",
        ],
    )
}

/// The first attempt is killed mid turn; the restart runs a second one and is killed at `second`; the third start
/// reads what recovery decides.
fn second_boundary(out: &Out, case: &str, second: &str) -> CaseResult {
    let trigger = announce(second);
    let (mut peer, id, _, at_kill) = match killed_at(case, "runner.mid_turn", 1) {
        Ok(killed) => killed,
        Err(unreached) => return unreached,
    };
    peer.boot(Some(second), false);
    if let Err(error) = peer.host.kill_at_point(second) {
        return not_reached(
            case,
            &trigger,
            format!("the second point never came: {error}"),
        );
    }
    peer.boot(None, true);
    let after = peer.await_end(&id);
    let note = format!("after: {after:?}");
    only(
        peer.result(out, case, second, &id, &at_kill, Vec::new(), note),
        &[],
    )
}

pub(crate) fn k21(out: &Out) -> CaseResult {
    second_boundary(out, "K21", "attempt.second_dispatch_marker_commit")
}

pub(crate) fn k32(out: &Out) -> CaseResult {
    second_boundary(out, "K32", "attempt.second_begin_commit")
}

/// The first attempt is killed mid turn; while the second finishes, the Host is offered the first one's late reply and
/// stale terminal proposal. Nothing more is killed.
fn stale_input(out: &Out, variant: &str) -> CaseResult {
    const POINT: &str = "terminal.stale_attempt";
    let case = format!("K34/{variant}");
    let trigger = announce(POINT);
    let (mut peer, id, _, at_kill) = match killed_at(&case, "runner.mid_turn", 1) {
        Ok(killed) => killed,
        Err(unreached) => return unreached,
    };
    peer.boot(Some(POINT), true);
    if !peer.host.wait_announce(POINT, Duration::from_secs(60)) {
        return not_reached(&case, &trigger, "the input point never came".to_owned());
    }
    let after = peer.await_end(&id);
    std::thread::sleep(Duration::from_secs(1));
    let refused = peer
        .host
        .stdout_text()
        .lines()
        .any(|line| line == format!("stale-input-refused {variant} {id}"));
    let mut observed = Vec::new();
    if refused {
        observed.push("stale_input_refused".to_owned());
    }
    let terminal_rows: i64 = peer
        .host
        .journal()
        .query_row(
            "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
            [format!("task.{id}:completed")],
            |row| row.get(0),
        )
        .unwrap();
    if after.0 == "completed" && terminal_rows == 1 {
        observed.push("only_current_attempt_finishes".to_owned());
    }
    let note = format!("after: {after:?}; completed rows: {terminal_rows}");
    let mut result = peer.result(out, &case, POINT, &id, &at_kill, observed, note);
    // The frozen manifest names this input point as the harness's: the Host's line only says it was reached.
    result.trigger = Some(format!("harness:{POINT}"));
    only(
        result,
        &["stale_input_refused", "only_current_attempt_finishes"],
    )
}

pub(crate) fn k34_late_wire_reply(out: &Out) -> CaseResult {
    stale_input(out, "late_wire_reply")
}

pub(crate) fn k34_stale_store_proposal(out: &Out) -> CaseResult {
    stale_input(out, "stale_store_proposal")
}
