#![cfg(feature = "online-adapters")]

//! Story 39.3 — every `cards` case of the frozen `reach-v1` through the production outbound client: the pins, their
//! retirement, the specification's signed form, the epoch floor and its file, `card_version` and the change row. A
//! refused card sends nothing.

use maos_a2a_http::CardSigner;
use maos_bin::a2a_outbound::{A2aOutbound, OutboundPeer};
use maos_bin::operator_door::{A2aCardRow, A2aCardVerdict, A2aOutboundPort, A2aVerdictSink};
use maos_control::OperatorOutcome;
use maos_domain::outbound::fixture::policed;
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

type Post = (String, Vec<u8>, Vec<(String, String)>);

struct Mock {
    card: Mutex<Result<Vec<u8>, IoError>>,
    reply: Mutex<Result<HttpExchange, IoError>>,
    gets: Mutex<Vec<String>>,
    posts: Mutex<Vec<Post>>,
}

impl Mock {
    fn new(card: Result<Vec<u8>, IoError>, reply: Result<HttpExchange, IoError>) -> Arc<Self> {
        Arc::new(Self {
            card: Mutex::new(card),
            reply: Mutex::new(reply),
            gets: Mutex::default(),
            posts: Mutex::default(),
        })
    }

    fn posts(&self) -> usize {
        self.posts.lock().unwrap().len()
    }
}

struct Io(Arc<Mock>);

impl IoSubsystemPort for Io {
    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        self.0.gets.lock().unwrap().push(url.to_owned());
        self.0.card.lock().unwrap().clone()
    }

    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the client must use http_post_exchange");
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        _response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.0.posts.lock().unwrap().push((
            url.to_owned(),
            body.to_vec(),
            headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        ));
        self.0.reply.lock().unwrap().clone()
    }

    fn never_follows_redirects(&self) -> bool {
        true
    }
}

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/reach-v1")
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn unix(rfc3339: &str) -> i64 {
    time::OffsetDateTime::parse(rfc3339, &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp()
}

fn accepted() -> Result<HttpExchange, IoError> {
    Ok(HttpExchange {
        status: 200,
        header: None,
        body: serde_json::to_vec(&json!({ "jsonrpc": "2.0", "id": 1, "result": { "task":
            { "id": "t-1", "contextId": "c-1", "status": { "state": "TASK_STATE_SUBMITTED" } } } }))
        .unwrap(),
    })
}

/// One fetch and, when the card is admitted, one `SendMessage`.
struct Fetch {
    verdicts: Vec<A2aCardVerdict>,
    /// The digest of each `a2a.card_change` row.
    changes: Vec<String>,
    /// The floor on disk when the verdict was written.
    floor_told: Value,
    posts: usize,
}

fn fetch(peer: OutboundPeer, floors: &Path, now: i64, card: Vec<u8>) -> Fetch {
    fetch_when(peer, floors, now, card, true)
}

/// `change_writes` is whether the log takes a change row.
fn fetch_when(
    peer: OutboundPeer,
    floors: &Path,
    now: i64,
    card: Vec<u8>,
    change_writes: bool,
) -> Fetch {
    let mock = Mock::new(Ok(card), accepted());
    let rows = Arc::new(Mutex::new((Vec::new(), Vec::new(), Value::Null)));
    let seen = Arc::clone(&rows);
    let floor_dir = floors.to_owned();
    let sink: A2aVerdictSink = Arc::new(move |row: &A2aCardRow| {
        let mut seen = seen.lock().unwrap();
        match row {
            A2aCardRow::Change { card_sha256, .. } => {
                if change_writes {
                    seen.1.push(card_sha256.clone());
                }
                change_writes
            }
            A2aCardRow::Verdict(verdict) => {
                seen.0.push(verdict.clone());
                seen.2 = stored(&floor_dir);
                true
            }
        }
    });
    let client = A2aOutbound::new(
        vec![peer],
        policed(Io(Arc::clone(&mock))),
        sink,
        floors.to_owned(),
    )
    .unwrap()
    .with_clock(move || now);
    let outcome = client.send("partner", "hi");
    let posts = mock.posts();
    // Nothing but the configured card was fetched: no key from its header, no second look at it.
    let gets = mock.gets.lock().unwrap().clone();
    assert!(
        matches!(&gets[..], [url] if url.ends_with("/.well-known/agent-card.json")),
        "{gets:?}"
    );
    let (verdicts, changes, floor_told) = rows.lock().unwrap().clone();
    if posts == 0 {
        assert!(
            matches!(outcome, OperatorOutcome::Conflict { .. }),
            "{outcome:?}"
        );
    }
    Fetch {
        verdicts,
        changes,
        floor_told,
        posts,
    }
}

fn pinned(keys: &[Value], origin: &str, card_version: Option<&str>) -> OutboundPeer {
    OutboundPeer::pinned(
        "partner",
        &format!("{origin}/.well-known/agent-card.json"),
        keys,
        None,
    )
    .unwrap()
    .with_card_version(card_version.map(str::to_owned))
}

fn stored(floors: &Path) -> Value {
    let Ok(bytes) = std::fs::read(floors.join("partner.json")) else {
        return Value::Null;
    };
    let record: Value = serde_json::from_slice(&bytes).unwrap();
    if record["epoch"].is_null() {
        return Value::Null;
    }
    json!({ "epoch": record["epoch"], "card_sha256": record["card_sha256"] })
}

fn record(epoch: &Value, card_sha256: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema": "maos.a2a-card-floor.v1", "peer": "partner", "kid": "seeded",
        "epoch": epoch, "card_sha256": card_sha256, "first_seen_unix": 1, "last_seen_unix": 1,
    }))
    .unwrap()
}

/// What the frozen expected file says, as this client answers it.
fn run(case: &Value) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let floors = dir.path();
    match &case["floor"] {
        Value::Null => {}
        Value::String(_) => std::fs::create_dir(floors.join("partner.json")).unwrap(),
        floor => std::fs::write(
            floors.join("partner.json"),
            record(&floor["epoch"], &floor["card_sha256"]),
        )
        .unwrap(),
    }
    if case["floor_writable"] == json!(false) {
        // A directory where the temporary file goes: the write fails whoever runs the test.
        std::fs::create_dir(floors.join(format!(".partner.{}.tmp", std::process::id()))).unwrap();
    }
    let keys: Vec<Value> = case["peer"]["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pin| {
            let mut jwk = pin["jwk"].clone();
            if !pin["retire_after"].is_null() {
                jwk["retire_after"] = pin["retire_after"].clone();
            }
            jwk
        })
        .collect();
    let peer = pinned(
        &keys,
        case["peer"]["origin"].as_str().unwrap(),
        case["peer"]["card_version"].as_str(),
    );
    let got = fetch(
        peer,
        floors,
        unix(case["now"].as_str().unwrap()),
        case["card"].as_str().unwrap().as_bytes().to_vec(),
    );
    assert_eq!(
        got.verdicts.len(),
        1,
        "{}: one verdict row per fetch",
        case["case"]
    );
    let verdict = &got.verdicts[0];
    assert_eq!(
        got.floor_told,
        stored(floors),
        "{}: the floor is on disk before the verdict row",
        case["case"]
    );
    assert_eq!(
        got.posts,
        usize::from(verdict.verdict == "verified"),
        "{}: only a verified card is sent to",
        case["case"]
    );
    json!({
        "verdict": verdict.verdict,
        "floor_after": stored(floors),
        "card_change_row": !got.changes.is_empty(),
    })
}

#[test]
fn every_frozen_card_case_is_judged_as_recorded() {
    let dir = fixtures().join("cards");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert!(!names.is_empty(), "the golden set holds no card case");
    let mut wrong = Vec::new();
    for name in &names {
        let expected = read(&fixtures().join("expected/cards").join(name));
        let got = run(&read(&dir.join(name)));
        if got != expected {
            wrong.push(format!(
                "{}: expected {expected} got {got}",
                name.to_string_lossy()
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ: {wrong:#?}",
        wrong.len(),
        names.len()
    );
}

fn epoch_card(signer: &CardSigner, epoch: u64, description: &str) -> Vec<u8> {
    let card = json!({
        "name": "mira",
        "description": description,
        "supportedInterfaces": [{ "url": "https://peer.example/a2a/mira",
            "protocolBinding": "JSONRPC", "protocolVersion": "1.0" }],
        "version": "1",
        "capabilities": { "extensions": [{ "uri": "urn:maos:a2a:ext:card-epoch:v1",
            "description": "monotone card epoch", "params": { "epoch": epoch } }] },
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": [],
    });
    serde_json::to_vec(&signer.sign_card(card).unwrap()).unwrap()
}

fn signer() -> CardSigner {
    CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap()
}

const NOW: i64 = 1_798_761_600;

/// A leaked key on its way out cannot poison the floor, and the floor outlives the key that set it.
#[test]
fn a_retiring_key_never_raises_the_floor_and_the_floor_outlives_a_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (signer(), signer());
    let mut retiring = old.public_jwk();
    retiring["retire_after"] = json!("2999-01-01T00:00:00Z");
    let both = [retiring, new.public_jwk()];
    let peer = || pinned(&both, "https://peer.example", None);
    let verdict = |card: Vec<u8>| fetch(peer(), dir.path(), NOW, card).verdicts[0].verdict;

    assert_eq!(verdict(epoch_card(&new, 10, "genuine")), "verified");
    assert_eq!(
        verdict(epoch_card(&old, (1 << 53) - 1, "leaked")),
        "verified"
    );
    assert_eq!(
        stored(dir.path())["epoch"],
        json!(10),
        "the leaked key raised nothing"
    );
    assert_eq!(verdict(epoch_card(&new, 11, "genuine, later")), "verified");
    assert_eq!(verdict(epoch_card(&new, 10, "genuine")), "card_rolled_back");

    // The rotation is over: only the new key is pinned, and the floor still holds.
    let after = pinned(&[new.public_jwk()], "https://peer.example", None);
    let got = fetch(after, dir.path(), NOW, epoch_card(&new, 9, "older"));
    assert_eq!(
        (got.verdicts[0].verdict, got.posts),
        ("card_rolled_back", 0)
    );
}

fn plain_card(signer: &CardSigner, description: &str) -> Vec<u8> {
    let card = json!({
        "name": "mira", "description": description, "version": "1", "capabilities": {},
        "supportedInterfaces": [{ "url": "https://peer.example/a2a/mira",
            "protocolBinding": "JSONRPC", "protocolVersion": "1.0" }],
        "defaultInputModes": ["text/plain"], "defaultOutputModes": ["text/plain"], "skills": [],
    });
    serde_json::to_vec(&signer.sign_card(card).unwrap()).unwrap()
}

/// A card that cannot raise the floor of an epoch peer is still one change, however often it is fetched.
#[test]
fn a_card_beside_the_floor_is_journaled_once() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (signer(), signer());
    let mut retiring = old.public_jwk();
    retiring["retire_after"] = json!("2999-01-01T00:00:00Z");
    let pins = [retiring, new.public_jwk()];
    let changes = |card: Vec<u8>| {
        let peer = pinned(&pins, "https://peer.example", None);
        let got = fetch(peer, dir.path(), NOW, card);
        assert_eq!(got.verdicts[0].verdict, "verified");
        assert_eq!(stored(dir.path())["epoch"], json!(10));
        got.changes.len()
    };
    let (genuine, plain) = (epoch_card(&new, 10, "genuine"), plain_card(&new, "plain"));
    let leaked = epoch_card(&old, 99, "signed by the retiring key");
    assert_eq!(changes(genuine.clone()), 0);
    assert_eq!([changes(plain.clone()), changes(plain.clone())], [1, 0]);
    assert_eq!([changes(leaked.clone()), changes(leaked)], [1, 0]);
    // Back to the floor's card is a change like any other, and so is leaving it again.
    assert_eq!([changes(genuine.clone()), changes(genuine)], [1, 0]);
    assert_eq!(changes(plain), 1);
}

/// A card first seen under a key on its way out sets no floor, and is still the one a later card is compared with.
#[test]
fn a_first_card_under_a_retiring_key_is_remembered_without_a_floor() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (signer(), signer());
    let mut retiring = old.public_jwk();
    retiring["retire_after"] = json!("2999-01-01T00:00:00Z");
    let pins = [retiring, new.public_jwk()];
    let changes = |card: Vec<u8>| {
        let peer = pinned(&pins, "https://peer.example", None);
        let got = fetch(peer, dir.path(), NOW, card);
        assert_eq!(got.verdicts[0].verdict, "verified");
        (got.changes.len(), stored(dir.path())["epoch"].clone())
    };
    assert_eq!(changes(epoch_card(&old, 50, "one")), (0, Value::Null));
    assert_eq!(changes(epoch_card(&old, 50, "two")), (1, Value::Null));
    assert_eq!(changes(epoch_card(&old, 50, "two")), (0, Value::Null));
    assert_eq!(changes(epoch_card(&new, 10, "genuine")), (0, json!(10)));
}

/// A floor file that cannot be written refuses a changed card before its row, however often it is fetched.
#[test]
fn a_change_that_cannot_be_noted_leaves_no_row() {
    let dir = tempfile::tempdir().unwrap();
    let key = signer();
    let jwk = [key.public_jwk()];
    let peer = || pinned(&jwk, "https://peer.example", None);
    fetch(peer(), dir.path(), NOW, plain_card(&key, "one"));
    // A directory where the temporary file goes: the write fails for any user.
    let blocked = dir
        .path()
        .join(format!(".partner.{}.tmp", std::process::id()));
    std::fs::create_dir(&blocked).unwrap();
    for _ in 0..2 {
        let got = fetch(peer(), dir.path(), NOW, plain_card(&key, "two"));
        assert_eq!(
            (got.verdicts[0].verdict, got.changes.len(), got.posts),
            ("card_floor_unwritable", 0, 0)
        );
    }
    std::fs::remove_dir(&blocked).unwrap();
    let got = fetch(peer(), dir.path(), NOW, plain_card(&key, "two"));
    assert_eq!((got.changes.len(), got.posts), (1, 1));
}

/// A change whose row cannot be written sends nothing and is not forgotten: the next fetch journals it.
#[test]
fn a_change_that_could_not_be_journaled_is_journaled_by_the_next_fetch() {
    let dir = tempfile::tempdir().unwrap();
    let key = signer();
    let jwk = [key.public_jwk()];
    let peer = || pinned(&jwk, "https://peer.example", None);
    fetch(peer(), dir.path(), NOW, plain_card(&key, "one"));
    let two = plain_card(&key, "two");
    let failed = fetch_when(peer(), dir.path(), NOW, two.clone(), false);
    assert_eq!(failed.verdicts.len(), 1, "one verdict per fetch");
    assert_eq!(
        (failed.verdicts[0].verdict, failed.posts),
        ("card_change_not_recorded", 0)
    );
    let next = fetch(peer(), dir.path(), NOW, two);
    assert_eq!((next.changes.len(), next.posts), (1, 1));
}

/// A peer without the epoch is journaled when its card changes, once per change, and never refused for it.
#[test]
fn a_changed_card_without_an_epoch_is_journaled_once() {
    let dir = tempfile::tempdir().unwrap();
    let key = signer();
    let jwk = [key.public_jwk()];
    let card = |description: &str| plain_card(&key, description);
    let changes: Vec<bool> = ["one", "one", "two", "two", "one"]
        .into_iter()
        .map(|description| {
            let peer = pinned(&jwk, "https://peer.example", None);
            let got = fetch(peer, dir.path(), NOW, card(description));
            assert_eq!(got.verdicts[0].verdict, "verified");
            let changed = got.changes.first();
            // Base64url: a hex digest would be redacted in the row.
            assert!(
                changed.is_none_or(|digest| digest.len() == 43),
                "{changed:?}"
            );
            changed.is_some()
        })
        .collect();
    assert_eq!(changes, [false, false, true, false, true]);
}

/// A member the specification's table does not know is part of the signed bytes: adding or changing one is tampering.
#[test]
fn a_member_the_table_does_not_know_is_signed() {
    let key = signer();
    let jwk = [key.public_jwk()];
    let mut card: Value = serde_json::from_slice(&epoch_card(&key, 1, "genuine")).unwrap();
    card["x-vendor"] = json!("added after signing");
    let dir = tempfile::tempdir().unwrap();
    let peer = pinned(&jwk, "https://peer.example", None);
    let got = fetch(peer, dir.path(), NOW, serde_json::to_vec(&card).unwrap());
    assert_eq!(
        (got.verdicts[0].verdict, got.posts),
        ("card_signature_invalid", 0)
    );
}

#[test]
fn a_pin_that_could_never_retire_is_refused_at_boot() {
    let key = signer().public_jwk();
    let with = |name: &str, value: Value| {
        let mut jwk = key.clone();
        jwk[name] = value;
        OutboundPeer::pinned("partner", "https://peer.example/card", &[jwk], None).is_ok()
    };
    assert!(with("retire_after", json!("2027-01-01T00:00:00Z")));
    assert!(
        !with("retire_afer", json!("2027-01-01T00:00:00Z")),
        "a misspelt member"
    );
    assert!(
        !with("retire_after", json!("2027-01-01T00:00:00+09:00")),
        "not UTC"
    );
    assert!(!with("retire_after", json!(1_798_761_600)), "not a string");
    let four = vec![key.clone(); 4];
    for keys in [&four[..], &[]] {
        assert!(OutboundPeer::pinned("partner", "https://peer.example/card", keys, None).is_err());
    }
}

/// `maos a2a card-floor show|reset` on the real binary: `reset` journals before the file goes.
#[test]
fn the_card_floor_verbs_show_and_reset_one_peer() {
    let home = tempfile::tempdir().unwrap();
    let floors = home.path().join("a2a/card-floor");
    std::fs::create_dir_all(&floors).unwrap();
    std::fs::write(floors.join("partner.json"), record(&json!(7), &json!("ab"))).unwrap();
    let audit = home.path().join("audit");
    std::fs::create_dir_all(&audit).unwrap();
    let db = audit.join("transparency.sqlite");
    drop(maos_iac::adapter::transparency_log::TransparencyLogAdapter::open(&db, 1).unwrap());
    let maos = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_maos"))
            .args(["a2a", "card-floor"])
            .args(args)
            .env("HOME", home.path())
            .env("MAOS_HOME", home.path())
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let rows = || -> Vec<String> {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let mut query = conn
            .prepare(
                "SELECT payload_redacted FROM transparency_log WHERE intent = 'a2a.card_floor'",
            )
            .unwrap();
        query
            .query_map([], |row| row.get::<_, Vec<u8>>(0))
            .unwrap()
            .map(|bytes| String::from_utf8(bytes.unwrap()).unwrap())
            .collect()
    };

    let (code, shown) = maos(&["show", "partner"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        serde_json::from_str::<Value>(&shown).unwrap()["epoch"],
        json!(7)
    );
    assert!(rows().is_empty(), "show writes nothing");

    assert_eq!(maos(&["reset", "partner"]).0, Some(0));
    assert!(!floors.join("partner.json").exists());
    let rows_after = rows();
    assert_eq!(rows_after.len(), 1);
    let row: Value = serde_json::from_str(&rows_after[0]).unwrap();
    assert_eq!(
        (&row["peer"], &row["epoch"]),
        (&json!("partner"), &json!(7))
    );

    assert_eq!(
        maos(&["reset", "partner"]).0,
        Some(0),
        "nothing left to clear"
    );
    assert_eq!(rows().len(), 1, "and no second row");
    assert_eq!(maos(&["reset", "../partner"]).0, Some(2), "not a peer name");
}
