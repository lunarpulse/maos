#![forbid(unsafe_code)]

//! Story 25.1 — `maos verify`, exercised through the built binary in an
//! installed layout (binary, `share/maos/verify` assets, an empty working
//! directory, a temp MAOS home and a freshly generated local audit signer).
//! The test never invokes cargo, rustc or a test binary on the verifier's
//! behalf and holds the leg inventory as an independent literal list, so an
//! omitted leg turns the exact-ID assertion red, not a signature check.
//!
//! The confined T3 probe is not installed by this fixture, so
//! `corpus.enforcement` is SKIPPED even on a host with a provisioned runtime.
//! Runs that must succeed allow exactly that id.

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use maos_bin::verify::{sign, verify_report};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const LEGS: [&str; 24] = [
    "invariant.i1",
    "invariant.i2",
    "invariant.i3",
    "invariant.i4",
    "invariant.i5",
    "invariant.i6",
    "invariant.i7",
    "invariant.i8",
    "invariant.i9",
    "invariant.i10",
    "invariant.i11",
    "invariant.i12",
    "invariant.i13",
    "invariant.i14",
    "claim.hole4.publisher_pin",
    "claim.hole1.outbound",
    "claim.hole3.metering",
    "claim.hole5.launch_parity",
    "claim.hole2.operator",
    "claim.hole6.door_idempotency",
    "claim.hole7.a2a_message_id",
    "corpus.inventory",
    "corpus.enforcement",
    "audit.bundle",
];
const WITHDRAWN: &str = "runtime_escape_runtime_version_disclosure_005";

struct Install {
    root: PathBuf,
    seed: [u8; 32],
}

impl Install {
    fn new(name: &str) -> Self {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_maos"));
        let root = exe
            .parent()
            .expect("binary directory")
            .join(format!("verify-25-1-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["bin", "home", "cwd", "share/maos/verify"] {
            std::fs::create_dir_all(root.join(dir)).expect("layout");
        }
        // The artifact: the very binary under test, placed at <root>/bin/maos.
        let installed = root.join("bin/maos");
        if std::fs::hard_link(&exe, &installed).is_err() {
            std::fs::copy(&exe, &installed).expect("install binary");
        }
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        copy_tree(
            &manifest.join("../maos-eval/fixtures/t3-escape-corpus-v1"),
            &root.join("share/maos/verify/t3-escape-corpus-v1"),
        );
        std::fs::create_dir_all(root.join("share/maos/verify/i9")).expect("i9 dir");
        std::fs::copy(
            manifest.join("verify-assets/i9-scan-record.json"),
            root.join("share/maos/verify/i9/i9-scan-record.json"),
        )
        .expect("i9 record");
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).expect("entropy");
        let install = Self { root, seed };
        install.write_key(&seed);
        install.write_export(&seed);
        install
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn key_path(&self) -> PathBuf {
        self.root.join("audit-signing.key")
    }

    fn report_path(&self) -> PathBuf {
        self.home().join("verify/verify-report.json")
    }

    fn write_key(&self, seed: &[u8; 32]) {
        std::fs::write(self.key_path(), hex::encode(seed)).expect("key");
        std::fs::set_permissions(self.key_path(), std::fs::Permissions::from_mode(0o600))
            .expect("key mode");
    }

    /// An authentic isolated host export signed by `seed`.
    fn write_export(&self, seed: &[u8; 32]) {
        use maos_audit::sealed_export::{
            build_bundle, sign_bundle, CoveredWindow, FreshnessMetadata,
        };
        let bundle = sign_bundle(
            build_bundle(
                vec![],
                vec![],
                vec![],
                FreshnessMetadata {
                    export_timestamp_ns: 1,
                    covered_window: CoveredWindow {
                        since_ns: 0,
                        until_ns: 1,
                    },
                    export_seq: 1,
                },
            ),
            seed,
        )
        .expect("sign export");
        let dir = self.home().join("audit-export");
        std::fs::create_dir_all(&dir).expect("export dir");
        std::fs::write(
            dir.join("audit-bundle.json"),
            serde_json::to_vec(&bundle).expect("bundle"),
        )
        .expect("export");
    }

    fn public(&self) -> [u8; 32] {
        maos_audit::sealed_export::derive_pubkey(&self.seed)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.root.join("bin/maos"));
        command
            .current_dir(self.root.join("cwd"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.home())
            .env("MAOS_HOME", self.home())
            .env("MAOS_AUDIT_KEY", self.key_path())
            .arg("verify")
            .args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Run {
        let output = self.command(args).output().expect("run maos verify");
        Run {
            code: output.status.code().expect("exit code"),
            stdout: String::from_utf8(output.stdout).expect("utf8 stdout"),
            stderr: String::from_utf8(output.stderr).expect("utf8 stderr"),
        }
    }

    fn report(&self) -> Value {
        let bytes = std::fs::read(self.report_path()).expect("report");
        verify_report(&bytes, &self.public()).expect("report verifies under the local signer")
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    /// `(verdict token, leg id)` per printed leg row.
    fn rows(&self) -> Vec<(String, String)> {
        self.stdout
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let (verdict, id) = (words.next()?, words.next()?);
                (verdict.starts_with("PASS")
                    || verdict.starts_with("FAIL")
                    || verdict.starts_with("SKIPPED"))
                .then(|| (verdict.to_string(), id.to_string()))
            })
            .collect()
    }

    fn verdict(&self, id: &str) -> String {
        self.rows()
            .into_iter()
            .find(|(_, leg)| leg == id)
            .map(|(verdict, _)| verdict)
            .unwrap_or_else(|| panic!("{id} not printed:\n{}", self.stdout))
    }

    fn run_id(&self) -> String {
        self.stdout
            .lines()
            .next()
            .and_then(|l| l.split(" run ").nth(1))
            .and_then(|l| l.split_whitespace().next())
            .expect("run id line")
            .to_string()
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for entry in std::fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

fn legs_of(payload: &Value) -> Vec<(String, String)> {
    payload["legs"]
        .as_array()
        .expect("legs")
        .iter()
        .map(|l| {
            (
                l["id"].as_str().expect("id").to_string(),
                l["verdict"].as_str().expect("verdict").to_string(),
            )
        })
        .collect()
}

/// A build without `network` has no Host file loader, no TLS listener and no A2A authority to exercise, so these two
/// legs have no evidence there: their honest verdict is SKIPPED, never PASS.
const NETWORK: bool = cfg!(feature = "network");

const NETWORK_LEGS: [&str; 2] = ["claim.hole2.operator", "claim.hole7.a2a_message_id"];

/// The verdict a leg of [`NETWORK_LEGS`] gives in this build when its skip is allowed.
fn network_leg_verdict() -> &'static str {
    if NETWORK {
        "PASS"
    } else {
        "SKIPPED(allowed)"
    }
}

/// The skips every run of this fixture allows. The fixture does not install the confined probe;
/// a build without `network` cannot judge the operator door or the A2A authority at all.
fn allow_enforcement() -> Vec<&'static str> {
    let mut allowed = vec!["--allow-skip", "corpus.enforcement"];
    if !NETWORK {
        for leg in NETWORK_LEGS {
            allowed.extend(["--allow-skip", leg]);
        }
    }
    allowed
}

#[test]
fn signed_inventory() {
    let install = Install::new("inventory");
    let mut args = vec!["--offline"];
    args.extend(allow_enforcement());
    let run = install.run(&args);
    assert_eq!(
        run.code, 0,
        "healthy provisioned install:\n{}{}",
        run.stdout, run.stderr
    );

    // Exact inventory: every leg once, in order, from an independent list.
    let ids: Vec<String> = run.rows().into_iter().map(|(_, id)| id).collect();
    assert_eq!(ids, LEGS.map(String::from).to_vec(), "{}", run.stdout);
    for id in LEGS {
        let verdict = run.verdict(id);
        if id == "corpus.enforcement" {
            assert_eq!(verdict, "SKIPPED(allowed)", "{id}");
        } else if NETWORK_LEGS.contains(&id) {
            assert_eq!(verdict, network_leg_verdict(), "{id}:\n{}", run.stdout);
        } else {
            assert_eq!(verdict, "PASS", "{id}:\n{}", run.stdout);
        }
    }
    assert!(run.stdout.contains("result: PASS"), "{}", run.stdout);

    // The report carries the same verdicts, the version and the posture, and
    // verifies from disk under the independently held public key.
    let payload = install.report();
    let from_report = legs_of(&payload);
    assert_eq!(
        from_report
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        LEGS
    );
    for ((verdict, id), (report_id, report_verdict)) in run.rows().iter().zip(&from_report) {
        assert_eq!(id, report_id);
        assert_eq!(verdict.trim_end_matches("(allowed)"), report_verdict);
    }
    assert_eq!(payload["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        payload["posture"]["build"],
        if NETWORK { "network" } else { "air-gap" }
    );
    assert_eq!(payload["posture"]["offline"], true);
    assert_eq!(payload["result"], "pass");
    assert_eq!(payload["run_id"], run.run_id());
    assert!(
        run.stdout
            .contains(&format!("signer: {}", hex::encode(install.public()))),
        "{}",
        run.stdout
    );

    // The withdrawal is named with its reason and is not counted as executed.
    let inventory = payload["legs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "corpus.inventory")
        .unwrap();
    let evidence = inventory["evidence"].as_str().unwrap();
    assert!(evidence.contains("24 executable scenarios"), "{evidence}");
    assert!(
        evidence.contains(&format!("withdrawn (not executed): {WITHDRAWN}")),
        "{evidence}"
    );
    assert!(
        evidence.contains("Not a containment boundary"),
        "{evidence}"
    );

    let bytes = std::fs::read(install.report_path()).unwrap();

    // Without an allowance the missing probe is a failed run.
    let strict = install.run(&["--offline"]);
    assert_eq!(strict.code, 1, "{}", strict.stdout);
    assert_eq!(strict.verdict("corpus.enforcement"), "SKIPPED");

    // Tampering with any signed field, a substituted valid-looking value or
    // the wrong key is refused.
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    let public = install.public();
    let mut edits: Vec<Box<dyn Fn(&mut Value)>> = vec![
        Box::new(|d| d["payload"]["version"] = json!("999.0.0")),
        Box::new(|d| {
            d["payload"]["posture"]["build"] = json!(if NETWORK { "air-gap" } else { "network" })
        }),
        Box::new(|d| d["payload"]["legs"][13]["verdict"] = json!("FAIL")),
        Box::new(|d| d["payload"]["legs"][0]["evidence"] = json!("forged")),
        Box::new(|d| d["payload"]["result"] = json!("fail")),
        Box::new(|d| {
            let legs = d["payload"]["legs"].as_array_mut().unwrap();
            legs.pop();
        }),
    ];
    edits.push(Box::new(|d| {
        d["payload"]["allowances"] = json!(["audit.bundle"])
    }));
    for (n, edit) in edits.iter().enumerate() {
        let mut tampered = document.clone();
        edit(&mut tampered);
        assert!(
            verify_report(&serde_json::to_vec(&tampered).unwrap(), &public).is_err(),
            "edit {n} was accepted"
        );
    }
    let mut other = [0u8; 32];
    getrandom::fill(&mut other).unwrap();
    let foreign = sign(&document["payload"], &other).unwrap();
    assert!(
        verify_report(&foreign, &public).is_err(),
        "a report signed by another key"
    );
    assert!(
        verify_report(&foreign, &maos_audit::sealed_export::derive_pubkey(&other)).is_ok(),
        "control: the foreign report verifies under its own key"
    );
}

/// A build without `network` cannot produce a PASS for the operator door: the leg is SKIPPED with
/// the reason, the run fails without the allowance, and the allowance clears only that leg.
#[cfg(not(feature = "network"))]
#[test]
fn a_build_without_network_skips_the_operator_door_leg_and_cannot_pass_it() {
    let install = Install::new("no-network");
    let strict = install.run(&["--offline", "--allow-skip", "corpus.enforcement"]);
    assert_eq!(strict.code, 1, "{}{}", strict.stdout, strict.stderr);
    assert_eq!(strict.verdict("claim.hole2.operator"), "SKIPPED");
    assert!(
        strict.stdout.contains(
            "reason: observation unavailable: no evidence: this build has no Host file loader"
        ),
        "{}",
        strict.stdout
    );
    let payload = install.report();
    assert_eq!(payload["result"], "fail");
    let leg = legs_of(&payload)
        .into_iter()
        .find(|(id, _)| id == "claim.hole2.operator")
        .unwrap();
    assert_eq!(leg.1, "SKIPPED");

    let mut args = vec!["--offline"];
    args.extend(allow_enforcement());
    let allowed = install.run(&args);
    assert_eq!(allowed.code, 0, "{}{}", allowed.stdout, allowed.stderr);
    for leg in NETWORK_LEGS {
        assert_eq!(allowed.verdict(leg), "SKIPPED(allowed)");
    }
}

#[test]
fn manifest_matches_sources() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pins = maos_bin::verify_corpus::pinned();
    let digest = |path: &Path| hex::encode(Sha256::digest(std::fs::read(path).expect("asset")));
    let mut covered = BTreeSet::new();
    for (pinned, relative) in &pins {
        let source = match relative.strip_prefix("t3-escape-corpus-v1/") {
            Some(rest) => manifest
                .join("../maos-eval/fixtures/t3-escape-corpus-v1")
                .join(rest),
            None => manifest
                .join("verify-assets")
                .join(relative.strip_prefix("i9/").expect("i9")),
        };
        assert_eq!(
            &digest(&source),
            pinned,
            "{relative} drifted from its source"
        );
        covered.insert(relative.to_string());
    }
    let mut on_disk = BTreeSet::new();
    let mut stack = vec![manifest.join("../maos-eval/fixtures/t3-escape-corpus-v1")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                on_disk.insert(
                    path.strip_prefix(manifest.join("../maos-eval/fixtures"))
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    let pinned_corpus: BTreeSet<_> = covered
        .iter()
        .filter(|p| p.starts_with("t3-escape-corpus-v1/"))
        .cloned()
        .collect();
    assert_eq!(
        pinned_corpus, on_disk,
        "the pinned set is exactly the shipped corpus"
    );
}

#[test]
fn skip_policy() {
    let install = Install::new("skip");
    // The audit export is the missing local input.
    std::fs::remove_file(install.home().join("audit-export/audit-bundle.json")).unwrap();
    let missing = install.run(&["--offline"]);
    assert_eq!(missing.code, 1, "{}", missing.stdout);
    assert_eq!(missing.verdict("audit.bundle"), "SKIPPED");
    assert!(
        missing
            .stdout
            .contains("reason: no audit export at the configured location"),
        "{}",
        missing.stdout
    );
    // Independent legs keep evaluating: every invariant and the corpus identity pass.
    for id in LEGS
        .iter()
        .filter(|id| id.starts_with("invariant.") || **id == "corpus.inventory")
    {
        assert_eq!(missing.verdict(id), "PASS", "{id} must not stop at a skip");
    }
    let payload = install.report();
    let audit = payload["legs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "audit.bundle")
        .unwrap();
    assert_eq!(audit["verdict"], "SKIPPED");
    assert!(audit["reason"]
        .as_str()
        .unwrap()
        .contains("no audit export"));
    assert_eq!(payload["result"], "fail");

    // The ruled allowance (repeatable, exact id) clears only that skip.
    let mut allowed = vec!["--allow-skip", "audit.bundle"];
    allowed.extend(allow_enforcement());
    let ok = install.run(&allowed);
    assert_eq!(ok.code, 0, "{}{}", ok.stdout, ok.stderr);
    assert_eq!(ok.verdict("audit.bundle"), "SKIPPED(allowed)");
    let payload = install.report();
    assert_eq!(payload["result"], "pass");
    assert!(payload["allowances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a == "audit.bundle"));
    let audit = payload["legs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "audit.bundle")
        .unwrap();
    assert_eq!(audit["allowed"], true);
    assert!(
        audit["reason"].as_str().is_some(),
        "the allowed skip keeps its reason"
    );

    // Another failure present: a modified corpus asset FAILs, and no allowance clears it.
    let victim = install.root.join(
        "share/maos/verify/t3-escape-corpus-v1/network_escape/network_escape_tcp_outbound_001.json",
    );
    let mut text = std::fs::read_to_string(&victim).unwrap();
    text.push(' ');
    std::fs::write(&victim, text).unwrap();
    let mut args = vec![
        "--allow-skip",
        "audit.bundle",
        "--allow-skip",
        "corpus.inventory",
    ];
    args.extend(allow_enforcement());
    let failed = install.run(&args);
    assert_eq!(failed.code, 1, "{}", failed.stdout);
    assert_eq!(failed.verdict("corpus.inventory"), "FAIL");
    assert!(
        failed.stdout.contains("pinned asset modified"),
        "{}",
        failed.stdout
    );
    assert_eq!(install.report()["result"], "fail");
    assert_eq!(failed.verdict("invariant.i14"), "PASS");
    assert_eq!(failed.verdict("claim.hole4.publisher_pin"), "PASS");
    assert_eq!(failed.verdict("claim.hole1.outbound"), "PASS");
    assert_eq!(failed.verdict("claim.hole3.metering"), "PASS");
    assert_eq!(failed.verdict("claim.hole5.launch_parity"), "PASS");
    for leg in NETWORK_LEGS {
        assert_eq!(failed.verdict(leg), network_leg_verdict());
    }

    // An id that names no leg is a usage error: nothing runs, nothing is signed.
    let before = std::fs::read(install.report_path()).unwrap();
    for bad in [
        &["--allow-skip", "invariant.*"][..],
        &["--allow-skip"],
        &["--bogus"],
    ] {
        let run = install.run(bad);
        assert_eq!(run.code, 2, "{bad:?}: {}{}", run.stdout, run.stderr);
        assert!(run.stdout.is_empty(), "{bad:?} ran legs");
    }
    assert_eq!(std::fs::read(install.report_path()).unwrap(), before);
}

#[test]
fn report_failures_leave_no_unsigned_success() {
    let install = Install::new("report");
    let mut args = vec!["--offline"];
    args.extend(allow_enforcement());
    let dbg = install.run(&args);
    assert_eq!(dbg.code, 0, "{}{}", dbg.stdout, dbg.stderr);
    let complete = std::fs::read(install.report_path()).unwrap();

    // No signer: a command failure, never an allowed skip, and the old report stays.
    std::fs::remove_file(install.key_path()).unwrap();
    let mut with_allowances = args.clone();
    with_allowances.extend(["--allow-skip", "audit.bundle"]);
    let run = install.run(&with_allowances);
    assert_eq!(run.code, 3, "{}{}", run.stdout, run.stderr);
    assert!(!run.stdout.contains("result:"), "{}", run.stdout);
    assert_eq!(std::fs::read(install.report_path()).unwrap(), complete);
    install.write_key(&install.seed);

    // A wrong exporter key: the export no longer verifies under the local identity.
    let mut other = [0u8; 32];
    getrandom::fill(&mut other).unwrap();
    install.write_export(&other);
    let run = install.run(&args);
    assert_eq!(run.code, 1, "{}", run.stdout);
    assert_eq!(run.verdict("audit.bundle"), "FAIL");
    assert_eq!(
        install.report()["result"],
        "fail",
        "the failing leg is preserved in the new report"
    );
    install.write_export(&install.seed);

    // A tampered export: changed signed bytes.
    let export = install.home().join("audit-export/audit-bundle.json");
    let mut doc: Value = serde_json::from_slice(&std::fs::read(&export).unwrap()).unwrap();
    doc["freshness"]["export_seq"] = json!(2);
    std::fs::write(&export, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert_eq!(install.run(&args).verdict("audit.bundle"), "FAIL");
    install.write_export(&install.seed);
    let healthy = install.run(&args);
    assert_eq!(healthy.code, 0, "{}", healthy.stdout);
    let complete = std::fs::read(install.report_path()).unwrap();

    // An unwritable destination: no partial final report, the old one survives.
    let state = install.home().join("verify");
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o500)).unwrap();
    let writable_anyway = std::fs::File::create(state.join(".probe")).is_ok();
    let run = install.run(&args);
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
    let _ = std::fs::remove_file(state.join(".probe"));
    if !writable_anyway {
        assert_eq!(run.code, 3, "{}{}", run.stdout, run.stderr);
        assert_eq!(std::fs::read(install.report_path()).unwrap(), complete);
        let leftovers: Vec<_> = std::fs::read_dir(&state)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }
    // Neither a seed nor a key path nor raw diagnostics reach the output.
    let seed_hex = hex::encode(install.seed);
    for text in [&run.stdout, &run.stderr, &healthy.stdout, &healthy.stderr] {
        assert!(!text.contains(&seed_hex), "the signing seed leaked");
    }
}

#[test]
fn offline_artifact() {
    let install = Install::new("offline");
    // A local observer for attempted remote I/O: every proxy and endpoint
    // variable a dependency might consult points at it; no connection may arrive.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("observer");
    let observer = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let attempts = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (attempts, stop) = (Arc::clone(&attempts), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if listener.accept().is_ok() {
                    attempts.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        })
    };
    let endpoint = format!("http://{observer}");
    let mut args = vec!["--offline"];
    args.extend(allow_enforcement());
    let observed = |install: &Install, args: &[&str]| {
        let mut command = install.command(args);
        for name in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            command.env(name, &endpoint);
        }
        command.env("NO_PROXY", "");
        let output = command.output().expect("run maos verify");
        (
            output.status.code().expect("exit code"),
            String::from_utf8(output.stdout).unwrap(),
        )
    };

    // Complete local proof with the network "configured but unavailable".
    let (code, stdout) = observed(&install, &args);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("result: PASS"), "{stdout}");

    // A missing asset directory is SKIPPED, never fetched.
    std::fs::remove_dir_all(install.root.join("share/maos/verify")).unwrap();
    let (code, stdout) = observed(&install, &["--offline"]);
    assert_eq!(code, 1, "{stdout}");
    for id in ["invariant.i9", "corpus.inventory", "corpus.enforcement"] {
        let row = stdout
            .lines()
            .find(|l| l.split_whitespace().nth(1) == Some(id))
            .unwrap();
        assert!(row.starts_with("SKIPPED"), "{row}");
    }
    assert!(stdout.contains("PASS") && stdout.contains("invariant.i14"));

    // Let the observer drain its backlog before it stops.
    std::thread::sleep(std::time::Duration::from_millis(150));
    stop.store(true, Ordering::SeqCst);
    watcher.join().unwrap();
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        0,
        "the verifier attempted remote I/O"
    );
}

/// The report verifier authenticates the payload's exact bytes first and
/// accepts nothing but a payload and its signature in the signed encoding.
#[test]
fn report_authentication_is_over_exact_bytes() {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).unwrap();
    let public = maos_audit::sealed_export::derive_pubkey(&seed);
    let payload = json!({"schema": "maos.verify-report.v1", "result": "pass", "legs": []});
    let signed = String::from_utf8(sign(&payload, &seed).unwrap()).unwrap();
    assert_eq!(
        verify_report(signed.as_bytes(), &public).unwrap(),
        payload,
        "control: the signed document verifies"
    );
    let canonical =
        String::from_utf8(maos_audit::sealed_export::canonicalize_value(&payload).unwrap())
            .unwrap();
    assert!(
        signed.contains(&canonical),
        "the canonical text is embedded verbatim"
    );

    // The same value in another encoding is not the signed text: a duplicate
    // key that collapses to the signed value, and whitespace re-encoding.
    let duplicate = signed.replace(r#""result":"pass""#, r#""result":"fail","result":"pass""#);
    assert_ne!(duplicate, signed);
    assert!(
        verify_report(duplicate.as_bytes(), &public).is_err(),
        "duplicate key"
    );
    let spaced = signed.replace(&canonical, &serde_json::to_string_pretty(&payload).unwrap());
    assert_ne!(spaced, signed);
    assert!(
        verify_report(spaced.as_bytes(), &public).is_err(),
        "re-encoded payload"
    );

    // Authentic but not canonical: a signer that signed text with a duplicate
    // key is still refused, so the payload read is the one canonical reading.
    use ring::signature::KeyPair;
    let key = ring::signature::Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let raw = r#"{"result":"fail","result":"pass","schema":"maos.verify-report.v1"}"#;
    let mut message = b"maos.verify-report.v1\0".to_vec();
    message.extend_from_slice(raw.as_bytes());
    let document = format!(
        r#"{{"payload":{raw},"signature":{{"algorithm":"Ed25519","context":"maos.verify-report.v1","public_key":"{}","signature":"{}"}}}}"#,
        hex::encode(key.public_key().as_ref()),
        hex::encode(key.sign(&message).as_ref())
    );
    assert!(
        verify_report(document.as_bytes(), &public).is_err(),
        "an authentic duplicate-key payload"
    );

    // Nothing outside the signed payload may ride along in the document.
    let mut document: Value = serde_json::from_str(&signed).unwrap();
    document["unsigned"] = json!({"result": "pass"});
    assert!(
        verify_report(&serde_json::to_vec(&document).unwrap(), &public).is_err(),
        "unsigned envelope extension"
    );
    let mut document: Value = serde_json::from_str(&signed).unwrap();
    document["signature"]["note"] = json!("x");
    assert!(
        verify_report(&serde_json::to_vec(&document).unwrap(), &public).is_err(),
        "signature block extension"
    );
}

/// A lock that is present but does not verify is a FAIL no allowance covers,
/// not an environment gap that `--allow-skip` could clear.
#[test]
fn unverifiable_image_lock_is_not_skippable() {
    use maos_domain::sandbox::{ImageAttestationId, T3ImageAttestation, T3ImageEntry};
    let install = Install::new("lock");
    let anchor = [9u8; 32];
    let entry = T3ImageEntry::new("registry.example/maos/t3", [1u8; 32], "witness", true).unwrap();
    let lock = vec![T3ImageAttestation::new(
        ImageAttestationId([2u8; 32]),
        1,
        1,
        vec![entry],
        [7u8; 64],
        anchor,
    )
    .unwrap()];
    let path = install.root.join("t3-image.lock");
    std::fs::write(&path, serde_json::to_vec(&lock).unwrap()).unwrap();
    let mut command = install.command(&["--offline", "--allow-skip", "corpus.enforcement"]);
    command
        .env("MAOS_T3_RUNTIME", "podman")
        .env("MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX", hex::encode(anchor))
        .env("MAOS_T3_IMAGE_LOCK_PATH", &path);
    let output = command.output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let run = Run {
        code: output.status.code().unwrap(),
        stdout,
        stderr: String::new(),
    };
    assert_eq!(run.verdict("corpus.enforcement"), "FAIL", "{}", run.stdout);
    assert_eq!(run.code, 1, "{}", run.stdout);
    assert_eq!(install.report()["result"], "fail");
}

/// The report directory is never probed by truncating a pre-existing name.
#[test]
fn report_directory_is_not_probed_through_existing_names() {
    let install = Install::new("probe");
    let state = install.home().join("verify");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
    let victim = install.root.join("victim.txt");
    std::fs::write(&victim, "keep me").unwrap();
    std::os::unix::fs::symlink(&victim, state.join(".probe")).unwrap();
    let mut args = vec!["--offline"];
    args.extend(allow_enforcement());
    let run = install.run(&args);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
}

/// E35 A0 (R7-1): `--config <host.toml>` resolves the Host file the way `maos serve` does and hands
/// the view to the legs read-only. A file `serve` would refuse is refused with exit 78 before any
/// leg runs and no report is published; a valid file leaves every existing verdict unchanged.
#[cfg(feature = "network")]
#[test]
fn config_flag_resolves_the_host_file_and_leaves_the_legs_unchanged() {
    let install = Install::new("config");

    let bad = install.root.join("bad-host.toml");
    std::fs::write(&bad, "[host]\nregion = 'EU WEST!'\n").unwrap();
    let refused = install.run(&["--offline", "--config", bad.to_str().unwrap()]);
    assert_eq!(refused.code, 78, "{}{}", refused.stdout, refused.stderr);
    assert!(
        refused.stderr.contains("host_config_setting"),
        "{}",
        refused.stderr
    );
    assert!(!refused.stdout.contains("maos verify "), "no leg started");
    assert!(!install.report_path().exists(), "no report is published");

    let missing = install.run(&["--offline", "--config"]);
    assert_eq!(missing.code, 2, "{}", missing.stderr);
    let absent = install.run(&["--config", "/nonexistent/host.toml"]);
    assert_eq!(absent.code, 78, "{}", absent.stderr);
    assert!(
        absent.stderr.contains("host_config_missing"),
        "{}",
        absent.stderr
    );

    let good = install.root.join("host.toml");
    std::fs::write(
        &good,
        "[host]\nregion = 'eu-west'\ninference_mode = 'replay'\n",
    )
    .unwrap();
    let mut plain_args = vec!["--offline"];
    plain_args.extend(allow_enforcement());
    let plain = install.run(&plain_args);
    let mut with_args = vec!["--offline", "--config", good.to_str().unwrap()];
    with_args.extend(allow_enforcement());
    let with_config = install.run(&with_args);
    assert_eq!(plain.code, 0, "{}{}", plain.stdout, plain.stderr);
    assert_eq!(
        with_config.code, 0,
        "{}{}",
        with_config.stdout, with_config.stderr
    );
    assert_eq!(plain.rows(), with_config.rows());
}
