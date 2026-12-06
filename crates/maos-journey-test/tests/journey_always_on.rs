#![forbid(unsafe_code)]

//! J5 — the always-on scene (Story 22-8; epic 22 exit line 1).
//!
//! One Host file names Mira and Nash. `maosctl ask mira "<incident>"` hands Mira a task; she
//! turns the text into a signal (one cassette completion), diagnoses it deterministically and
//! sends Nash a read-only advisory through the in-process A2A router under the typed-intent
//! consent the file declares; Nash journals the admitted frame, then proposes a fix. A severe
//! unknown-metric incident ends the task `halted`. After a SIGTERM the same `serve` brings the
//! same cast back, Mira remembers what she diagnosed, and the halt she raised is still waiting
//! for the operator. No key, no network, no wall-clock assertion.

#[path = "support/binaries.rs"]
mod binaries;

use maos_journey_test::host::{text, workspace_root, Binaries, Host, WAIT};
use rusqlite::{Connection, OpenFlags};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const ADMIT_INTENT: &str = "diagnosis-handoff:read-only-evidence";
const CASSETTE: &str = "crates/maos-journey-test/cassettes/j5/always-on.json";
/// Free text: the cassette's first entry is the signal the adapter makes of it.
const INCIDENT: &str = "payments-api error rate jumped to 42% right after the 14:02 deploy";
/// A severe anomaly on a metric Mira has no pattern for: a JSON signal, so no completion.
const SEVERE: &str =
    r#"{"subject":"ledger-sync","metric":"queue_skew","observed":9.0,"baseline":1.0}"#;

fn new_host(peers: &str) -> Host {
    Host::new(
        Binaries {
            maos: PathBuf::from(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"))),
            maosctl: PathBuf::from(binaries::resolve("maosctl", None)),
        },
        workspace_root().join(CASSETTE),
        peers,
    )
}

/// The Transparency Log, read-only (the shared helper only names its path).
fn journal(host: &Host) -> Connection {
    let conn = Connection::open_with_flags(
        host.journal_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("the audit store opens read-only");
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn
}

fn result_of(shown: &serde_json::Value) -> serde_json::Value {
    serde_json::from_str(
        shown["result"]
            .as_str()
            .expect("a completed task has a result"),
    )
    .expect("Mira's answer is JSON")
}

fn peers(accept: &str) -> String {
    format!(
        "[[host.a2a_peers]]\nspirit = 'mira'\nsend_allowlist = ['{ADMIT_INTENT}']\n\n\
         [[host.a2a_peers]]\nspirit = 'nash'\naccept_allowlist = [{accept}]\n"
    )
}

#[test]
fn the_standing_cast_takes_a_task_and_survives_a_restart() {
    let mut host = new_host(&peers(&format!("'{ADMIT_INTENT}'")));
    host.boot();
    // (3) the cast, read by id and state only.
    assert_eq!(
        host.await_cast(),
        [
            ("mira".to_owned(), "Running".to_owned()),
            ("nash".to_owned(), "Running".to_owned())
        ]
    );

    // (4) one authenticated call hands Mira a task; her answer is journaled and read back.
    let (code, waited) = host.ask_waited(INCIDENT);
    assert_eq!(code, Some(0), "{waited}\n{}", host.stderr());
    assert_eq!(waited["state"], "completed", "{waited}");
    let first_id = waited["task_id"].as_str().unwrap().to_owned();
    let shown = host.show(&first_id);
    assert_eq!(shown["state"], "completed");
    let answer = result_of(&shown);
    for field in ["subject", "finding", "severity", "confidence"] {
        assert!(answer.get(field).is_some(), "{field} in {answer}");
    }
    assert_eq!(answer["subject"], "payments-api");
    assert_eq!(answer["advisory"], "delivered", "{answer}");
    assert_eq!(answer["prior_diagnoses"], 0);

    // (5) the admitted advisory is in the log at Nash's pid under the declared intent, and a
    // proposal row answers it, correlated to the advisory's frame id.
    let nash_pid = host.pid_of("nash");
    let until = Instant::now() + WAIT;
    let proposal = loop {
        let row: Option<String> = journal(&host)
            .query_row(
                "SELECT CAST(p.payload_redacted AS TEXT) \
                 FROM transparency_log a \
                 JOIN transparency_log_consent c ON c.frame_id = a.frame_id \
                 JOIN transparency_log p \
                   ON p.correlation_id = 'maos.a2a-proposal/' || lower(hex(a.frame_id)) \
                 WHERE a.intent = 'a2a.advisory.admitted' AND a.spirit_pid = ?1 \
                   AND c.intent_class = ?2 AND p.spirit_pid = ?1 AND p.intent = 'nash.proposal'",
                rusqlite::params![nash_pid, ADMIT_INTENT],
                |row| row.get(0),
            )
            .ok();
        if let Some(row) = row {
            break row;
        }
        assert!(
            Instant::now() < until,
            "no admitted advisory and proposal at nash's pid\n{}",
            host.stderr()
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    let proposal: serde_json::Value = serde_json::from_str(&proposal).unwrap();
    assert_eq!(proposal["proposal"]["subject"], "payments-api");
    assert_eq!(proposal["phrased"], true, "{proposal}");
    assert!(proposal["proposal"]["proposed_fix"]
        .as_str()
        .is_some_and(|fix| fix.contains("retry")));

    // (6) a severe unknown-metric incident she cannot diagnose ends halted.
    let (code, halted) = host.ask_waited(SEVERE);
    assert_eq!(code, Some(1), "{halted}\n{}", host.stderr());
    assert_eq!(halted["state"], "halted", "{halted}");
    let halt_id = halted["halt"]["halt_id"]
        .as_str()
        .expect("halt_id")
        .to_owned();
    assert!(halted["halt"]["state"].is_string());

    // (7) SIGTERM, then the same `serve` again.
    host.stop();
    host.boot();

    // (8) the same cast, the same answer, the pending halt and Mira's memory.
    assert_eq!(
        host.await_cast(),
        [
            ("mira".to_owned(), "Running".to_owned()),
            ("nash".to_owned(), "Running".to_owned())
        ]
    );
    assert_eq!(
        host.show(&first_id),
        shown,
        "task show survives the restart"
    );
    let listed = host.ctl(&["halt", "list", "--spirit", "mira"]);
    assert!(
        String::from_utf8_lossy(&listed.stdout).contains(&halt_id),
        "halt list shows the carried halt: {}",
        text(&listed)
    );
    let resolved = host.ctl(&[
        "halt",
        "resolve",
        &halt_id,
        "--spirit",
        "mira",
        "--kind",
        "accepted-halt",
    ]);
    assert_eq!(
        resolved.status.code(),
        Some(0),
        "{}\n{}",
        text(&resolved),
        host.stderr()
    );
    let (code, again) = host.ask_waited(INCIDENT);
    assert_eq!(code, Some(0), "{again}\n{}", host.stderr());
    assert_eq!(
        result_of(&again)["prior_diagnoses"],
        1,
        "Mira remembers the subject across the restart: {again}"
    );
    host.stop();
}
