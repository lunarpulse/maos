//! Story 37.4 — the frozen Host scenarios of `evidence-anchor-v1` that one worker's attempts decide, run against
//! `maos_tlog::exchange::attempt` with a virtual clock and a scripted witness. Scenarios with other events
//! (export, boot, offline files, hung threads) are run where those parts live.
//!
//! **Plants:** move the pointer on a 409 in `exchange` → `response_409_twice` and `clone_under_one_origin`; skip
//! `verify_cosignature` in `store` → `bad_signature_in_200`; drop the backoff in `fail` →
//! `four_oh_nine_forever_no_spin`.
#![cfg(feature = "store")]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

use maos_audit::cosignature::CosignatureVerifier;
use maos_tlog::exchange::{attempt, next_wake, Ask, Exchange, NoReply, Reply, Transport, Witness};
use maos_tlog::offline::{self, AnswerFor, OfflineError};
use maos_tlog::prune::prune_checkpoints;
use maos_tlog::store::LeafSource;
use maos_tlog::witness_state::{witness, witnesses};
use maos_tlog::{create_tables, insert_state, CycleError};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const EVENTS: [&str; 7] = [
    "interval",
    "run_virtual_clock",
    "process_killed",
    "restart",
    "append",
    "export",
    "checkpoint_prune",
];
/// These need the worker thread's one in-flight slot and the export's bounded wait.
const NEED_THE_THREAD: [&str; 2] = [
    "export_ask_one_post_only",
    "export_wait_bounded_with_stuck_worker",
];

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/evidence-anchor-v1")
}

fn fixture(path: &str) -> Value {
    let full = fixtures().join(path);
    let text = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()));
    serde_json::from_str(&text).expect("JSON")
}

fn hash32(hex_text: &str) -> [u8; 32] {
    hex::decode(hex_text)
        .expect("hex")
        .try_into()
        .expect("32 bytes")
}

/// The synthetic leaves of the set's leaf rule.
struct Synthetic {
    fork_after: u64,
    /// A leaf the store has damaged (the `fault` of a scenario).
    damaged: Option<u64>,
}

impl Synthetic {
    fn leaf(&self, i: u64) -> [u8; 32] {
        let branch = if i < self.fork_after {
            "main".to_owned()
        } else {
            format!("fork-after-{}", self.fork_after)
        };
        let mut hash = Sha256::new();
        hash.update([0u8]);
        hash.update(format!("maos-golden-evidence-anchor-v1/{branch}/leaf/{i}"));
        hash.finalize().into()
    }

    fn root(&self, size: u64) -> [u8; 32] {
        let leaves = self.leaf_hashes(0, size).expect("synthetic");
        maos_tlog::proof::mth(&leaves)
    }

    /// The branch whose roots are the Host's checkpoints.
    fn matching(checkpoints: &[Value]) -> Self {
        let heads: Vec<(u64, [u8; 32])> = checkpoints
            .iter()
            .map(|c| {
                (
                    c["size"].as_u64().expect("size"),
                    hash32(c["root"].as_str().expect("root")),
                )
            })
            .filter(|(size, _)| *size < 100_000)
            .collect();
        std::iter::once(u64::MAX)
            .chain(0..32)
            .map(|fork_after| Synthetic {
                fork_after,
                damaged: None,
            })
            .find(|s| heads.iter().all(|(size, root)| s.root(*size) == *root))
            .expect("a branch of the leaf rule")
    }
}

impl LeafSource for Synthetic {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<[u8; 32]>, CycleError> {
        Ok((start..start + len)
            .map(|i| {
                let mut leaf = self.leaf(i);
                leaf[0] ^= u8::from(self.damaged == Some(i));
                leaf
            })
            .collect())
    }
}

/// The scripted witnesses: each answers its POSTs in order.
struct Script<'a> {
    answers: BTreeMap<String, VecDeque<Value>>,
    posts: &'a RefCell<Vec<Value>>,
    urls: &'a BTreeMap<String, String>,
    at_secs: u64,
    dead: &'a Cell<bool>,
}

impl Transport for Script<'_> {
    fn post(&mut self, url: &str, body: &[u8]) -> Result<Reply, NoReply> {
        let name = self.urls.get(url).expect("a configured url").clone();
        self.posts.borrow_mut().push(json!({
            "at_secs": self.at_secs, "witness": name, "url": url,
            // A refused or unresolved connection never hands the request to a witness.
            "delivered": !matches!(
                self.answers.get(&name).and_then(|q| q.front()).and_then(|a| a["transport"].as_str()),
                Some("connection_refused" | "connect_black_holed" | "dns_never_returns")
            ),
            "body": std::str::from_utf8(body).expect("utf-8"),
        }));
        let queue = self.answers.get_mut(&name).expect("a script");
        // A POST beyond the script gets no answer; the list of posts then differs.
        let front = queue.front().cloned().ok_or(NoReply::Unreachable)?;
        if front.get("repeat").and_then(Value::as_bool) != Some(true) {
            queue.pop_front();
        }
        if let Some(how) = front.get("transport").and_then(Value::as_str) {
            if how == "answer_lost_with_the_process" {
                self.dead.set(true);
            }
            return Err(NoReply::Unreachable);
        }
        let body = match front.get("body_file").and_then(Value::as_str) {
            Some(file) => std::fs::read(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../maos-eval/fixtures/evidence-anchor-v1")
                    .join(file),
            )
            .expect("body file"),
            None => front["body"].as_str().expect("body").as_bytes().to_vec(),
        };
        Ok(Reply {
            status: u16::try_from(front["status"].as_u64().expect("status")).expect("status"),
            retry_after_secs: front["headers"]["Retry-After"]
                .as_str()
                .and_then(|v| v.parse().ok()),
            body,
        })
    }
}

fn store_before(scenario: &Value) -> Connection {
    let conn = Connection::open_in_memory().expect("memory");
    create_tables(&conn).expect("tables");
    insert_state(&conn, &[0; 16], 0).expect("state");
    for c in scenario["host_before"]["checkpoints"]
        .as_array()
        .expect("checkpoints")
    {
        conn.execute(
            "INSERT INTO tlog_checkpoint (size, root, note, signed_at_ns) VALUES (?1, ?2, ?3, ?4)",
            params![
                c["size"].as_i64(),
                &hash32(c["root"].as_str().expect("root"))[..],
                c["note"].as_str(),
                c["signed_at_unix"].as_i64().unwrap_or(0) * 1_000_000_000
            ],
        )
        .expect("checkpoint");
    }
    for w in scenario["host_before"]["witness_rows"]
        .as_array()
        .into_iter()
        .flatten()
    {
        conn.execute(
            "INSERT INTO tlog_witness (name, keys, cosigned_size, cosigned_root, cosigned_unix, sent_size,
                 claimed_size, state, state_since_ns, last_code, failures, next_try_ns)
             VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, 0, ?9)",
            params![
                w["name"].as_str(),
                w["cosigned_size"].as_i64(),
                w["cosigned_root"].as_str().map(|h| hash32(h).to_vec()),
                w["cosigned_unix"].as_i64(),
                w["sent_size"].as_i64(),
                w["claimed_size"].as_i64(),
                w["state"].as_str(),
                w["code"].as_str(),
                w["next_try_unix"].as_i64().map(|s| s * 1_000_000_000),
            ],
        )
        .expect("witness row");
    }
    conn
}

fn sizes(conn: &Connection) -> Vec<i64> {
    conn.prepare("SELECT size FROM tlog_checkpoint ORDER BY size")
        .expect("checkpoints")
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("sizes")
}

/// The witness rows as the expected files write them; `like` says which optional field they carry.
fn witness_view(conn: &Connection, like: &Value) -> Value {
    // Only the rate-limit cases say when the next try is.
    let timed = like[0].get("next_try_unix").is_some();
    Value::Array(
        witnesses(conn)
            .expect("rows")
            .into_iter()
            .map(|w| {
                let mut row = json!({
                    "name": w.name, "state": w.state.as_str(), "code": w.last_code,
                    "cosigned_size": w.cosigned.map(|c| c.0),
                    "cosigned_root": w.cosigned.map(|c| hex::encode(c.1)),
                    "cosigned_unix": w.cosigned_unix, "claimed_size": w.claimed_size,
                    "sent_size": w.sent_size,
                });
                if timed {
                    row["next_try_unix"] = json!(w.next_try_ns.map(|ns| ns / 1_000_000_000));
                }
                row
            })
            .collect(),
    )
}

fn checkpoint_view(conn: &Connection, like: &Value) -> Value {
    let dated = like[0].get("signed_at_unix").is_some();
    let mut statement = conn
        .prepare("SELECT size, root, note, signed_at_ns FROM tlog_checkpoint ORDER BY size")
        .expect("checkpoints");
    let rows: Vec<Value> = statement
        .query_map([], |r| {
            let mut row = json!({
                "size": r.get::<_, i64>(0)?,
                "root": hex::encode(r.get::<_, Vec<u8>>(1)?),
                "note": r.get::<_, String>(2)?,
            });
            if dated {
                row["signed_at_unix"] = json!(r.get::<_, i64>(3)? / 1_000_000_000);
            }
            Ok(row)
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("rows");
    Value::Array(rows)
}

fn configured(config: &Value) -> Vec<Witness> {
    let interval = config["audit_witness_interval_secs"]
        .as_u64()
        .unwrap_or(300);
    config["audit_witnesses"]
        .as_array()
        .expect("witnesses")
        .iter()
        .map(|e| Witness::parse(e.as_str().expect("entry"), interval).expect("entry"))
        .collect()
}

/// One offline scenario: `maosctl audit witness …` steps over the files of the case.
fn run_offline(case_dir: &str, scenario: &Value, expected: &Value) -> Vec<String> {
    let conn = store_before(scenario);
    let checkpoints = scenario["host_before"]["checkpoints"]
        .as_array()
        .expect("checkpoints");
    let leaves = Synthetic::matching(checkpoints);
    let config = configured(&scenario["config"]);
    let clock = scenario["clock_unix"].as_u64().expect("clock");
    let now = i64::try_from(clock * 1_000_000_000).expect("clock");
    let log_id: [u8; 16] = hex::decode(
        scenario["origin"]
            .as_str()
            .expect("origin")
            .rsplit('/')
            .next()
            .expect("id"),
    )
    .expect("hex")
    .try_into()
    .expect("16 bytes");
    conn.execute("UPDATE tlog_state SET log_id = ?1", [&log_id[..]])
        .expect("origin");
    let mut written: BTreeMap<String, String> = BTreeMap::new();
    let read = |written: &BTreeMap<String, String>, file: &str| {
        written.get(file).cloned().unwrap_or_else(|| {
            let path = fixtures().join(case_dir).join(file);
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        })
    };
    let mut wrong = Vec::new();
    let steps = scenario["steps"].as_array().expect("steps");
    for (at, (step, want)) in steps
        .iter()
        .zip(expected["steps"].as_array().expect("steps"))
        .enumerate()
    {
        let argv: Vec<&str> = step["argv"]
            .as_array()
            .expect("argv")
            .iter()
            .map(|a| a.as_str().expect("arg"))
            .collect();
        assert_eq!(argv[..3], ["maosctl", "audit", "witness"]);
        let flag = |name: &str| argv.iter().position(|a| *a == name).map(|i| argv[i + 1]);
        let witness = flag("--witness")
            .map(|name| config.iter().find(|w| w.name == name).expect("configured"));
        let mut got = serde_json::Map::new();
        let mut set = |key: &str, value: Value| {
            got.insert(key.to_owned(), value);
        };
        let refused = |error: OfflineError, set: &mut dyn FnMut(&str, Value)| {
            set("result", json!("refused"));
            set("code", json!(error.code()));
            if let OfflineError::OldSizeMismatch { claimed_size } = error {
                set("printed_claimed_size", json!(claimed_size));
                set("printed_regenerate_command_old", json!(claimed_size));
            }
        };
        match argv[3] {
            "export-request" => {
                let old = flag("--old").map(|n| n.parse().expect("size"));
                match offline::request(&conn, &leaves, &witness.expect("witness").name, old) {
                    Ok(body) => {
                        let file = flag("--out").expect("out").to_owned();
                        set("result", json!("written"));
                        set("code", Value::Null);
                        set("file", json!(file));
                        set("file_body", json!(body));
                        written.insert(file, body);
                    }
                    Err(error) => refused(error, &mut set),
                }
            }
            "import" => {
                let answer = read(&written, flag("--response").expect("response"));
                let request = flag("--request").map(|file| read(&written, file));
                let of = match &request {
                    Some(text) => AnswerFor::Request(text),
                    None => AnswerFor::Size(flag("--size").expect("size").parse().expect("size")),
                };
                let mut write = |f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>| f(&conn);
                match offline::import(
                    &conn,
                    &mut write,
                    witness.expect("witness"),
                    answer.as_bytes(),
                    of,
                    &CosignatureVerifier,
                    now,
                ) {
                    Ok(added) => {
                        set("result", json!("imported"));
                        set("code", Value::Null);
                        set("lines_added", json!(added.len()));
                    }
                    Err(error) => refused(error, &mut set),
                }
            }
            "status" => {
                set("result", json!("status"));
                set("code", Value::Null);
            }
            other => panic!("verb {other}"),
        }
        set("witnesses", witness_view(&conn, &want["witnesses"]));
        set("checkpoints", checkpoint_view(&conn, &want["checkpoints"]));
        for (key, value) in want.as_object().expect("step") {
            let have = got.get(key).cloned().unwrap_or(Value::Null);
            if *value != have {
                wrong.push(format!(
                    "step {at} {key}: expected {value}\n      got {have}"
                ));
            }
        }
    }
    wrong
}

#[test]
fn the_frozen_offline_scenarios() {
    let manifest = fixture("manifest.json");
    let (mut ran, mut failed) = (0, Vec::new());
    for case in manifest["cases"].as_array().expect("cases") {
        let inputs = case["inputs"].as_array().expect("inputs");
        let Some(input) = inputs
            .iter()
            .filter_map(Value::as_str)
            .find(|p| p.ends_with("/scenario.json"))
        else {
            continue;
        };
        let scenario = fixture(input);
        // `no_witness_configured_status` and `air_gap_build_has_no_client` are facts of the Host and the build,
        // tested with them.
        let commands = scenario["steps"]
            .as_array()
            .is_some_and(|steps| steps.iter().all(|s| s["argv"][2] == "witness"));
        if !commands || scenario["config"]["audit_witnesses"].is_null() {
            continue;
        }
        ran += 1;
        let dir = input.trim_end_matches("/scenario.json");
        let wrong = run_offline(
            dir,
            &scenario,
            &fixture(case["expected"].as_str().expect("expected")),
        );
        if !wrong.is_empty() {
            failed.push(format!(
                "{}\n    {}",
                case["id"].as_str().expect("id"),
                wrong.join("\n    ")
            ));
        }
    }
    assert_eq!(ran, 10, "the offline scenarios");
    assert!(
        failed.is_empty(),
        "{} of {ran}:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// Returns what differs from the expected file.
fn run(scenario: &Value, expected: &Value) -> Vec<String> {
    let mut conn = store_before(scenario);
    let mut leaves = Synthetic::matching(
        scenario["host_before"]["checkpoints"]
            .as_array()
            .expect("checkpoints"),
    );
    leaves.damaged = scenario["given"]["fault"]["stored_node_leaf_range"][0].as_u64();
    let config = &scenario["config"];
    let interval = config["audit_witness_interval_secs"]
        .as_u64()
        .expect("interval");
    let configured: Vec<Witness> = config["audit_witnesses"]
        .as_array()
        .expect("witnesses")
        .iter()
        .map(|e| Witness::parse(e.as_str().expect("entry"), interval).expect("entry"))
        .collect();
    for w in &configured {
        maos_tlog::witness_state::register(&conn, &w.name, "", 0).expect("register");
    }
    let urls: BTreeMap<String, String> = configured
        .iter()
        .map(|w| (format!("{}/add-checkpoint", w.url), w.name.clone()))
        .collect();
    let posts = RefCell::new(Vec::new());
    let journal = RefCell::new(Vec::new());
    let dead = Cell::new(false);
    let clock = scenario["clock_unix"].as_u64().expect("clock");
    let mut transport = Script {
        answers: scenario["witness_script"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            v.as_array().expect("answers").iter().cloned().collect(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
        posts: &posts,
        urls: &urls,
        at_secs: 0,
        dead: &dead,
    };
    let mut starts: Vec<u64> = Vec::new();
    let one = |conn: &Connection,
               w: &Witness,
               ask: Ask,
               at: u64,
               starts: &mut Vec<u64>,
               transport: &mut Script<'_>| {
        transport.at_secs = at;
        let mut write = |f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>| {
            if dead.get() {
                return Err(CycleError::Host("the process is gone".into()));
            }
            f(conn)
        };
        let before = posts.borrow().len();
        let outcome = attempt(
            w,
            ask,
            i64::try_from((clock + at) * 1_000_000_000).expect("clock"),
            &mut Exchange {
                reader: conn,
                leaves: &leaves,
                write: &mut write,
                transport,
                verifier: &CosignatureVerifier,
            },
        );
        if posts.borrow().len() > before {
            starts.push(at);
        }
        match outcome {
            Ok(done) => {
                for row in done.journal {
                    journal
                        .borrow_mut()
                        .push(json!({"row": row.as_str(), "witness": w.name}));
                }
            }
            Err(error) => assert!(dead.get(), "{error}"),
        }
    };
    let mut pruned: Option<(Vec<i64>, Vec<i64>)> = None;
    for event in scenario["events"].as_array().expect("events") {
        let at = event["at_secs"].as_u64().expect("at");
        match event["event"].as_str().expect("event") {
            "interval" => {
                let order: Vec<&str> = match (event.get("witness"), event.get("order")) {
                    (Some(name), _) => vec![name.as_str().expect("name")],
                    (None, Some(order)) => order
                        .as_array()
                        .expect("order")
                        .iter()
                        .map(|v| v.as_str().expect("name"))
                        .collect(),
                    _ => configured.iter().map(|w| w.name.as_str()).collect(),
                };
                for name in order {
                    let w = configured
                        .iter()
                        .find(|w| w.name == name)
                        .expect("configured");
                    one(&conn, w, Ask::Interval, at, &mut starts, &mut transport);
                }
            }
            "export" => {
                for w in &configured {
                    one(&conn, w, Ask::Export, at, &mut starts, &mut transport);
                }
            }
            "checkpoint_prune" => {
                let before = sizes(&conn);
                let now = i64::try_from((clock + at) * 1_000_000_000).expect("clock");
                prune_checkpoints(&mut conn, now).expect("prune");
                let after = sizes(&conn);
                let gone = before.into_iter().filter(|s| !after.contains(s)).collect();
                pruned = Some((gone, after));
            }
            "append" => {}
            "run_virtual_clock" => {
                let until = event["until_secs"].as_u64().expect("until");
                let w = &configured[0];
                let mut now = at;
                while now <= until {
                    one(&conn, w, Ask::Interval, now, &mut starts, &mut transport);
                    let row = witness(&conn, &w.name).expect("row").expect("one");
                    let wake = next_wake(
                        &row,
                        i64::try_from((clock + now) * 1_000_000_000).expect("clock"),
                        interval,
                    );
                    now = u64::try_from(wake / 1_000_000_000).expect("wake") - clock;
                }
            }
            "process_killed" => {}
            "restart" => dead.set(false),
            other => panic!("event {other}"),
        }
    }
    let mut wrong = Vec::new();
    let mut check = |what: &str, got: Value| {
        if let Some(want) = expected.get(what) {
            if *want != got {
                wrong.push(format!("{what}: expected {want}\n      got {got}"));
            }
        }
    };
    check("posts", Value::Array(posts.borrow().clone()));
    check("journal", Value::Array(journal.borrow().clone()));
    for (what, got) in [
        ("witnesses", witness_view(&conn, &expected["witnesses"])),
        (
            "checkpoints",
            checkpoint_view(&conn, &expected["checkpoints"]),
        ),
    ] {
        check(what, got);
    }
    check("attempt_starts_secs", json!(starts));
    if let Some((gone, kept)) = pruned {
        check("pruned_sizes", json!(gone));
        check("retained_sizes", json!(kept));
    }
    wrong
}

#[test]
fn the_frozen_scenarios_of_one_worker() {
    let manifest = fixture("manifest.json");
    let (mut ran, mut failed) = (0, Vec::new());
    for case in manifest["cases"].as_array().expect("cases") {
        let input = case["inputs"][0].as_str().expect("input");
        if !input.ends_with("/scenario.json") {
            continue;
        }
        let scenario = fixture(input);
        let expected = fixture(case["expected"].as_str().expect("expected"));
        let variants = |v: &Value| match v.get("variants") {
            Some(list) => list.as_array().expect("variants").clone(),
            None => vec![v.clone()],
        };
        for (s, e) in variants(&scenario).iter().zip(variants(&expected)) {
            let Some(events) = s["events"].as_array() else {
                continue;
            };
            let ours = !events.is_empty()
                && !NEED_THE_THREAD.iter().any(|id| case["id"] == *id)
                && events
                    .iter()
                    .all(|e| EVENTS.contains(&e["event"].as_str().expect("event")));
            // The 63- and 64-line cases are over a tree too large to build leaf by leaf.
            let huge = s["host_before"]["checkpoints"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|c| c["size"].as_u64().is_some_and(|n| n > 100_000));
            if !ours || huge {
                continue;
            }
            ran += 1;
            let wrong = run(s, &e);
            if !wrong.is_empty() {
                let id = case["id"].as_str().expect("id");
                let name = s["name"].as_str().unwrap_or_default();
                failed.push(format!("{id} {name}\n    {}", wrong.join("\n    ")));
            }
        }
    }
    assert_eq!(ran, 44, "the scenarios one worker decides");
    assert!(
        failed.is_empty(),
        "{} of {ran}:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
