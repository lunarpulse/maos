#![cfg(feature = "online-adapters")]

//! Story 39.4 — every scenario of the frozen `reach-cards-issue-v2` against the Host's own card issuing: the form,
//! the epoch and its store, and the staged key rotation. Each signed card also verifies under the pinned client.

use std::collections::HashMap;
use std::path::Path;

use maos_a2a_http::{build_card, verify_card, PublicCardInput, TrustedKey};
use maos_bin::a2a_card_issue::{abandon, issue, promote, stage, Issued};
use serde_json::{json, Value};

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/reach-cards-issue-v2")
        .join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn unsigned(cards: &Value) -> Vec<(String, Value)> {
    cards
        .as_array()
        .unwrap()
        .iter()
        .map(|card| {
            let alias = card["alias"].as_str().unwrap();
            let built = build_card(&PublicCardInput {
                alias,
                description: card["description"].as_str().unwrap(),
                version: "1.0.0",
                public_url: "https://host.example",
                bearer: true,
                mtls: true,
            })
            .unwrap();
            (alias.to_owned(), built)
        })
        .collect()
}

/// Every value `path` names in `card`; `[]` after a segment means each element (or map value).
fn at<'a>(card: &'a Value, path: &str) -> (Vec<&'a Value>, usize) {
    let mut found = vec![card];
    let mut missing = 0;
    for segment in path.split('.') {
        let (name, each) = match segment.strip_suffix("[]") {
            Some(name) => (name, true),
            None => (segment, false),
        };
        let mut next = Vec::new();
        for value in found {
            match value.get(name) {
                Some(Value::Array(items)) if each => next.extend(items),
                Some(Value::Object(entries)) if each => next.extend(entries.values()),
                Some(member) => next.push(member),
                None => missing += 1,
            }
        }
        found = next;
    }
    (found, missing)
}

fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(entries) => entries.is_empty(),
        _ => false,
    }
}

fn assert_form(card: &Value, form: &Value) {
    for rule in form["forbidden"].as_array().unwrap() {
        let path = rule["path"].as_str().unwrap();
        let (found, missing) = at(card, path);
        match rule["rule"].as_str().unwrap() {
            "absent" => assert!(found.is_empty(), "{path} is present: {card}"),
            "non_empty" => {
                // The mTLS scheme is one value of the schemes map: the other schemes have no such member.
                let required_in_every_parent = !path.contains("mtlsSecurityScheme");
                assert!(!found.is_empty(), "{path} is missing: {card}");
                assert!(
                    !required_in_every_parent || missing == 0,
                    "{path} is missing somewhere: {card}"
                );
                assert!(
                    found.iter().all(|value| !empty(value)),
                    "{path} is empty: {card}"
                );
            }
            other => panic!("unknown rule {other}"),
        }
    }
    let extensions = card["capabilities"]["extensions"].as_array().unwrap();
    for wanted in form["extensions"].as_array().unwrap() {
        let extension = extensions
            .iter()
            .find(|extension| extension["uri"] == wanted["uri"])
            .unwrap_or_else(|| panic!("no extension {}", wanted["uri"]));
        let mut keys: Vec<&str> = extension["params"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(json!(keys), wanted["params_keys"]);
    }
}

/// One scenario's data root and the keys its labels name.
struct World {
    dir: tempfile::TempDir,
    labels: Vec<String>,
    keys: HashMap<String, TrustedKey>,
    /// The hash the store held at each epoch.
    hashes: HashMap<u64, Value>,
}

impl World {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            dir,
            labels: Vec::new(),
            keys: HashMap::new(),
            hashes: HashMap::new(),
        }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn label(&mut self, kid: &str) -> String {
        let index = match self.labels.iter().position(|known| known == kid) {
            Some(index) => index,
            None => {
                self.labels.push(kid.to_owned());
                self.labels.len() - 1
            }
        };
        format!("K{}", index + 1)
    }

    /// Remember the public keys on disk, so later signatures can be checked against the client's verifier.
    fn learn(&mut self) {
        for name in ["card-signing-key.pub.jwk", "card-signing-key.next.pub.jwk"] {
            if let Ok(bytes) = std::fs::read(self.path(name)) {
                let key = TrustedKey::from_jwk(&serde_json::from_slice(&bytes).unwrap()).unwrap();
                self.keys.insert(key.kid().to_owned(), key);
            }
        }
    }

    fn epoch_file(&self) -> Option<Vec<u8>> {
        std::fs::read(self.path("card-epoch.json")).ok()
    }

    fn booted(&mut self, issued: &Issued, form: &Value, scenario: &str) -> Value {
        self.learn();
        let record: Value = serde_json::from_slice(&self.epoch_file().unwrap()).unwrap();
        self.hashes
            .insert(issued.epoch, record["card_set_sha256"].clone());
        for card in &issued.cards {
            assert_form(&card.card, form);
            // Every pin of a signing key verifies the card, under the client of story 39.3.
            for kid in &issued.kids {
                let pinned = self.keys.get(kid).expect("a key on disk").clone();
                assert_eq!(
                    &verify_card(&card.card, &[pinned]).unwrap(),
                    kid,
                    "{scenario}"
                );
            }
            assert_eq!(
                card.card["signatures"].as_array().unwrap().len(),
                issued.kids.len(),
                "{scenario}"
            );
        }
        let kids: Vec<String> = issued.kids.iter().map(|kid| self.label(kid)).collect();
        json!({ "starts": true, "epoch": issued.epoch, "signed_by": kids,
                "row": { "epoch": issued.epoch, "kids": kids } })
    }

    fn step(&mut self, step: &Value, form: &Value, scenario: &str) -> Value {
        use std::os::unix::fs::PermissionsExt as _;
        match step["do"].as_str().unwrap() {
            "boot" => {
                let before = self.epoch_file();
                match issue(
                    self.dir.path(),
                    unsigned(&step["cards"]),
                    step["now"].as_u64().unwrap(),
                ) {
                    Ok(issued) => self.booted(&issued, form, scenario),
                    Err(_) => {
                        let unchanged = self.epoch_file() == before;
                        json!({ "starts": false, "epoch_file": if unchanged { "unchanged" } else { "changed" } })
                    }
                }
            }
            "stage" => json!({ "ok": stage(self.dir.path()).is_ok() }),
            "promote" => json!({ "ok": promote(self.dir.path()).is_ok() }),
            "abandon" => json!({ "ok": abandon(self.dir.path()).is_ok() }),
            "break_staged_key" => {
                let next = self.path("card-signing-key.next.p8");
                match step["how"].as_str().unwrap() {
                    "garbage" => std::fs::write(&next, b"not a key").unwrap(),
                    "loose_mode" => {
                        std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o644))
                            .unwrap()
                    }
                    "wrong_curve" => std::fs::write(&next, p384()).unwrap(),
                    other => panic!("unknown breakage {other}"),
                }
                json!({})
            }
            "make_epoch_store_unwritable" => {
                // A directory where the temporary file goes: the write fails whoever runs the test.
                std::fs::create_dir(
                    self.path(&format!(".card-epoch.json.{}.tmp", std::process::id())),
                )
                .unwrap();
                json!({})
            }
            "restore_epoch_file" => {
                let epoch = step["to_epoch"].as_u64().unwrap();
                let record = json!({ "epoch": epoch, "card_set_sha256": self.hashes[&epoch] });
                std::fs::write(
                    self.path("card-epoch.json"),
                    serde_json::to_vec(&record).unwrap(),
                )
                .unwrap();
                json!({})
            }
            other => panic!("unknown action {other}"),
        }
    }
}

fn p384() -> Vec<u8> {
    let rng = ring::rand::SystemRandom::new();
    ring::signature::EcdsaKeyPair::generate_pkcs8(
        &ring::signature::ECDSA_P384_SHA384_FIXED_SIGNING,
        &rng,
    )
    .unwrap()
    .as_ref()
    .to_vec()
}

#[test]
fn every_frozen_issuing_scenario_runs_as_recorded() {
    let form = fixture("card_form.json");
    let scenarios = fixture("scenarios.json");
    let scenarios = scenarios["scenarios"].as_array().unwrap();
    assert!(!scenarios.is_empty(), "the golden set holds no scenario");
    let mut wrong = Vec::new();
    for scenario in scenarios {
        let name = scenario["id"].as_str().unwrap();
        let mut world = World::new();
        for (index, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
            let got = world.step(step, &form, name);
            if got != step["expect"] {
                wrong.push(format!(
                    "{name} step {index} ({}): expected {} got {got}",
                    step["do"], step["expect"]
                ));
                break;
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ: {wrong:#?}",
        wrong.len(),
        scenarios.len()
    );
}

/// The card the outside verifiers judge: two signatures, one staged key. With `REACH_CARD_OUT` set, the card and both
/// public keys are written there for `tools/verify-agent-card/sdk_gate.py`.
#[test]
fn a_card_with_a_staged_key_verifies_under_either_key() {
    let world = World::new();
    let cards = json!([{ "alias": "mira", "description": "a scripted Spirit" }]);
    issue(world.dir.path(), unsigned(&cards), 1_800_000_000).unwrap();
    stage(world.dir.path()).unwrap();
    let issued = issue(world.dir.path(), unsigned(&cards), 1_800_000_100).unwrap();
    let card = &issued.cards[0].card;
    let pins: Vec<Value> = ["card-signing-key.pub.jwk", "card-signing-key.next.pub.jwk"]
        .iter()
        .map(|name| serde_json::from_slice(&std::fs::read(world.path(name)).unwrap()).unwrap())
        .collect();
    assert_eq!(issued.kids.len(), 2);
    // The epoch is inside the signed bytes: a card served with another one verifies under neither key.
    let mut raised = card.clone();
    let epoch = raised["capabilities"]["extensions"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find_map(|entry| entry["params"].get_mut("epoch"))
        .unwrap();
    *epoch = json!(issued.epoch + 1);
    for (pin, kid) in pins.iter().zip(&issued.kids) {
        let key = TrustedKey::from_jwk(pin).unwrap();
        assert_eq!(&verify_card(card, std::slice::from_ref(&key)).unwrap(), kid);
        assert!(verify_card(&raised, &[key]).is_err());
    }
    if let Some(out) = std::env::var_os("REACH_CARD_OUT") {
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("card.json"), serde_json::to_vec(card).unwrap()).unwrap();
        std::fs::write(out.join("pins.json"), serde_json::to_vec(&pins).unwrap()).unwrap();
    }
}

/// The card as `a2a-sdk` canonicalizes it: every empty string, list and map is left out, at any depth.
fn without_empty(value: &Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::String(text) if text.is_empty() => None,
        Value::Array(items) => {
            let kept: Vec<Value> = items.iter().filter_map(without_empty).collect();
            (!kept.is_empty()).then(|| kept.into())
        }
        Value::Object(members) => {
            let kept: serde_json::Map<String, Value> = members
                .iter()
                .filter_map(|(name, value)| Some((name.clone(), without_empty(value)?)))
                .collect();
            (!kept.is_empty()).then(|| kept.into())
        }
        other => Some(other.clone()),
    }
}

/// The specification's rule and the SDK's give the same bytes for every form of card this Host issues, so one signature
/// serves a reader of either.
#[test]
fn both_canonical_forms_of_an_issued_card_are_the_same_bytes() {
    let mut compared = 0;
    for (bearer, mtls) in [(true, false), (false, true), (true, true)] {
        let world = World::new();
        for (staged, now) in [(false, 1_800_000_000), (true, 1_800_000_100)] {
            if staged {
                stage(world.dir.path()).unwrap();
            }
            let card = build_card(&PublicCardInput {
                alias: "mira",
                description: "a scripted Spirit, \u{e9}t\u{e9} \u{1f6f0}",
                version: "1.0.0",
                public_url: "https://host.example",
                bearer,
                mtls,
            })
            .unwrap();
            let issued = issue(world.dir.path(), vec![("mira".to_owned(), card)], now).unwrap();
            let card = &issued.cards[0].card;
            assert_eq!(issued.kids.len(), 1 + usize::from(staged));
            let mut unsigned = card.clone();
            unsigned.as_object_mut().unwrap().remove("signatures");
            let sdk = maos_a2a_http::jcs::canonicalize(&without_empty(&unsigned).unwrap()).unwrap();
            let specification = maos_a2a_http::jws::signing_payload(card).unwrap();
            assert_eq!(
                String::from_utf8(specification).unwrap(),
                String::from_utf8(sdk).unwrap(),
                "bearer {bearer}, mtls {mtls}, staged {staged}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 6);
}

fn public_kid(path: &Path) -> String {
    let jwk = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    TrustedKey::from_jwk(&jwk).unwrap().kid().to_owned()
}

/// What `promote` hands the operator is the promoted key's public file, and a promotion that cannot write it says so.
#[test]
fn promote_leaves_the_promoted_keys_public_file_or_fails() {
    let world = World::new();
    let cards = json!([{ "alias": "mira", "description": "a scripted Spirit" }]);
    let public = world.path("card-signing-key.pub.jwk");
    let kid = || public_kid(&public);
    issue(world.dir.path(), unsigned(&cards), 1_800_000_000).unwrap();
    let staged = stage(world.dir.path()).unwrap();
    std::fs::remove_file(world.path("card-signing-key.next.pub.jwk")).unwrap();
    assert_eq!(promote(world.dir.path()).unwrap(), staged);
    assert_eq!(kid(), staged);

    let staged = stage(world.dir.path()).unwrap();
    std::fs::remove_file(&public).unwrap();
    std::fs::create_dir(&public).unwrap();
    let error = promote(world.dir.path()).unwrap_err();
    assert!(error.contains(&staged), "{error}");
    // The next start signs with the promoted key and writes its file.
    std::fs::remove_dir(&public).unwrap();
    let issued = issue(world.dir.path(), unsigned(&cards), 1_800_000_100).unwrap();
    assert_eq!(issued.kids, [staged.clone()]);
    assert_eq!(kid(), staged);
}

/// `maos a2a card-key stage|promote|abandon` on the real binary.
#[test]
fn the_card_key_verbs_rotate_the_key_of_the_data_root() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("a2a");
    let cards = json!([{ "alias": "mira", "description": "a scripted Spirit" }]);
    let maos = |action: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_maos"))
            .args(["a2a", "card-key", action])
            .env("HOME", home.path())
            .env("MAOS_HOME", home.path())
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(maos("stage"), Some(1), "no key yet");
    let first = issue(&dir, unsigned(&cards), 1_800_000_000).unwrap();
    assert_eq!(maos("promote"), Some(1), "nothing staged");
    assert_eq!(maos("stage"), Some(0));
    assert_eq!(maos("stage"), Some(1), "a staged key is never replaced");
    assert_eq!(maos("abandon"), Some(0));
    assert_eq!(maos("stage"), Some(0));
    assert_eq!(maos("promote"), Some(0));
    let after = issue(&dir, unsigned(&cards), 1_800_000_200).unwrap();
    assert_eq!(after.kids.len(), 1);
    assert_ne!(after.kids, first.kids);
    assert_eq!(
        public_kid(&dir.join("card-signing-key.pub.jwk")),
        after.kids[0]
    );
    assert!(dir.join("card-signing-key.p8.retired").is_file());
    assert_eq!(maos("shred"), Some(2), "not a verb");
}
