#![forbid(unsafe_code)]

//! Epic 35 wave-1 exit — `claims_hold_35` (story 35.8, C-9, D-35.8-14 A, -16 A).
//!
//! ONE test, ONE home. The claims of OKR-1 holes 1, 3, 4 and 5 are checked together, each by real
//! processes over the same `MAOS_HOME` and registry root, one after another (the store lock is a
//! process lock). Everything is `127.0.0.1`; no name is resolved, nothing leaves the machine.
//!
//! 1. **Hole 1 (outbound).** A Butler pass whose model is a fake Ollama at an undeclared loopback
//!    endpoint is refused, and the fixture provider sees no connection; the same pass with the
//!    endpoint declared reaches it (the control that keeps the red honest).
//! 2. **Hole 3 (metering), start gate.** With `budget_refusal = "refuse"` an installed Spirit with
//!    no budget entry does not start: `maos serve` refuses the Host `budget_absent`.
//! 3. **Hole 4 (publisher pin).** A pinned installed Spirit boots; a package and a registry-root
//!    ledger rewritten to another publisher are refused `installed_publisher_mismatch`.
//! 4. **Hole 5 (launch parity).** `maos-spirit validate --host` gives the outcome and code that boot
//!    wrote for one accepted and one refused package of the same Host file.
//! 5. **The offline report.** `maos verify --offline --config <host.toml>` over the Host file: the
//!    holes with a `claim.hole<N>.*` leg at `PASS` are exactly the `closed` rows of
//!    `docs/controls/failure-modes.toml`, and the hole 3 leg names the Host's `budget_refusal`.
//! 6. **Hole 2 (off-host operator), story 35.9.** A Host serving `[host.remote_door]` over TLS with a
//!    static-JWKS SSO fixture: `maosctl` with an https endpoint, a CA file and an assertion gets a
//!    permitted verb's result; the same door refuses a request that carries a bearer instead of an
//!    assertion with 400 and a request with neither with 401; `maosctl` itself refuses to send a
//!    bearer to an https endpoint. Leg 5 then finds hole 2's leg at `PASS` with the table.
//!
//! Not here: a budgeted Worker's over-budget provider call made by a real Worker process through
//! its proxy (story 35.8 AC19, D-35.8-14 A). No Worker CLI fixture makes a provider call
//! (`worker-cli-fixture` makes none, `worker-probe-fixture` only its admission probe) and the T3
//! substrate it would run in is not provisioned (no signed T3 image for a posting fixture exists;
//! deferred in `_bmad-output/initiative-maos/deferred-work.md` and `RELEASE-HOLDS.md` row 35-8.a); the call is proven in process by
//! `egress_budget_35_5::after_a_breach_a_worker_call_is_refused_503_with_no_upstream_byte` and
//! the leg `claim.hole3.metering` (compared in leg 5). See the plan's Implementation Notes.
//!
//! Prerequisites are PREBUILT, never built here: `maos`, `maos-spirit` and `maos-wasm-runner` in
//! the selected `target/debug` (`cargo build -p maos-bin -p maos-cli -p maos-spirit-cli`).

#[path = "support/a2a_fixture.rs"]
mod a2a;
#[path = "support/binaries.rs"]
mod binaries;
#[path = "../../maos-bin/tests/support/launch_host_35_7.rs"]
mod host;

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use maos_journey_test::{wait_until, BoundedRun, ConformantMcp, DaemonHome, McpEra};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_registry::install::install_signed_package_offline;
use serde_json::{json, Value};

type Env = Vec<(String, String)>;

fn maos() -> String {
    binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"))
}

fn maos_spirit() -> String {
    // The sibling of `maos` in the selected target directory.
    Path::new(&maos())
        .with_file_name("maos-spirit")
        .to_string_lossy()
        .into_owned()
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// ----------------------------------------------------------------------------- the provider fixture

/// A loopback "Ollama": counts accepted connections, answers each request with `body`.
struct Provider {
    url: String,
    accepted: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Provider {
    fn start(body: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (accepted, stop) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (seen, halt) = (Arc::clone(&accepted), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !halt.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        seen.fetch_add(1, Ordering::SeqCst);
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut request = Vec::new();
                        let mut chunk = [0u8; 4096];
                        while !complete(&request) {
                            match stream.read(&mut chunk) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => request.extend_from_slice(&chunk[..n]),
                            }
                        }
                        let _ = stream.write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        );
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            url,
            accepted,
            stop,
        }
    }

    fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Whether `request` holds a whole HTTP request (headers and `Content-Length` body).
fn complete(request: &[u8]) -> bool {
    let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
    let length: usize = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    request.len() >= end + 4 + length
}

const PROPOSAL: &str = r#"{"pattern":"calendar-conflict","confidence":0.86,"evidence":"Board review overlaps Investor call; both are confirmed","options":["linear_note: Create a Linear issue to track the conflict resolution","reminder: Send a Slack reminder to reschedule","snooze: Snooze and revisit later"],"user_preference_drift":0.92}"#;

fn ollama_reply() -> String {
    json!({
        "model": "llama3.1:8b",
        "message": {"role": "assistant", "content": PROPOSAL},
        "done_reason": "stop", "prompt_eval_count": 50, "eval_count": 20,
    })
    .to_string()
}

/// The repository's Butler manifest pinned to a provider a loopback fixture can stand in for.
fn butler_on_ollama(dir: &Path) -> String {
    let official = std::fs::read_to_string(root().join("spirits/butler/manifest.toml")).unwrap();
    let pinned = official.replace(
        r#"provider.complete = ["anthropic.claude-haiku-5-5"]"#,
        r#"provider.complete = ["ollama.llama3.1:8b"]"#,
    );
    assert!(pinned.contains(r#"provider.complete = ["ollama.llama3.1:8b"]"#));
    let path = dir.join("butler-ollama.toml");
    std::fs::write(&path, pinned).unwrap();
    path.to_string_lossy().into_owned()
}

fn static_server(tool: &str, result: Value, bearer: &str) -> ConformantMcp {
    let server = ConformantMcp::start(McpEra::Modern, Some(bearer));
    server.set_tool_result(tool, result);
    server
}

fn declaration(class: &str, url: &str) -> String {
    maos_journey_test::loopback_declaration_in(class, url)
}

fn env(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

// ----------------------------------------------------------------------------- the one home

struct Journey {
    home: DaemonHome,
    dir: tempfile::TempDir,
    pins: Vec<(String, String)>,
}

impl Journey {
    fn registry(&self) -> PathBuf {
        self.home.path().join("registry")
    }

    fn work(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    /// Sign `name` with `[seed; 32]` and install it into the one registry root; returns the
    /// package and the publisher's hex key.
    fn install(
        &self,
        name: &str,
        seed: u8,
    ) -> (maos_domain::ports::registry::SignedPackage, String) {
        let (pkg, key) = host::signed_package(
            &self.work(&format!("pkg/{name}")),
            name,
            seed,
            "",
            &host::echo(),
        );
        install_signed_package_offline(&self.registry(), &pkg).expect("install offline");
        (pkg, key)
    }

    fn anchor(&mut self, name: &str, key: &str) {
        self.pins.push((name.to_owned(), key.to_owned()));
    }

    fn write_private(&self, name: &str, text: &str) -> PathBuf {
        let path = self.work(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path
    }

    fn pins_file(&self) -> PathBuf {
        let pins: Vec<String> = self
            .pins
            .iter()
            .map(|(name, key)| {
                format!(
                    r#"{{"kind":"spirit","name":"{name}","keys":[{{"algorithm":"ed25519","public_key":"{key}"}}]}}"#
                )
            })
            .collect();
        self.write_private(
            "pins.json",
            &format!(r#"{{"version":1,"pins":[{}]}}"#, pins.join(",")),
        )
    }

    /// A budget policy that names `budgeted` and nothing else.
    fn policy(&self, budgeted: &[&str]) -> PathBuf {
        let budgets: Vec<String> = budgeted
            .iter()
            .map(|name| format!(r#"{{"spirit":"{name}","limit_micro_usd":1000000}}"#))
            .collect();
        self.write_private(
            "budget.json",
            &format!(
                r#"{{"version":1,"delta_ms":1000,"max_admissions":4,"max_outstanding":4,
                    "max_attempt_micro_usd":100000000,"prices":[],"budgets":[{}]}}"#,
                budgets.join(",")
            ),
        )
    }

    /// A Host file over `installed`, `budget_refusal = "refuse"` and the pins and policy files.
    fn host_file(&self, name: &str, installed: &[&str], policy: &Path, pins: &Path) -> PathBuf {
        let spirits: String = installed
            .iter()
            .map(|installed| format!("\n[[host.spirits]]\ninstalled = '{installed}'\n"))
            .collect();
        let path = self.work(name);
        std::fs::write(
            &path,
            format!(
                "[host]\ninference_mode = 'replay'\nbudget_refusal = 'refuse'\n\
                 budget_policy_file = '{}'\npublisher_pins_file = '{}'\n{spirits}",
                policy.display(),
                pins.display()
            ),
        )
        .unwrap();
        path
    }

    /// The environment every process of the Host's world needs besides the home's own.
    fn world(&self) -> Env {
        let archive = self.work("archive");
        let crl = self.work("crl");
        std::fs::create_dir_all(&archive).unwrap();
        std::fs::create_dir_all(&crl).unwrap();
        env(&[
            ("MAOS_ARCHIVE_DIR", archive.to_str().unwrap()),
            ("MAOS_CRL_PATH", crl.to_str().unwrap()),
            ("MAOS_NOTIFY_DISABLE", "1"),
            ("MAOS_REGISTRY_URI", ""),
            ("MAOS_YANK_POLICY", "warn"),
            ("MAOS_REGISTRY_YANK_POLL_INTERVAL_S", "300"),
            (
                "MAOS_REPLAY_CASSETTE",
                root()
                    .join("crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json")
                    .to_str()
                    .unwrap(),
            ),
        ])
    }

    /// The `launch.<name>:<outcome>` rows boot wrote: `(member, outcome, code)`.
    fn launch_rows(&self) -> Vec<(String, String, Option<String>)> {
        let path = self.home.journal_path();
        let Ok(log) = TransparencyLogAdapter::open_read_only(&path) else {
            return Vec::new();
        };
        let Ok(rows) = log.query_frames(FrameFilter::default()) else {
            return Vec::new();
        };
        rows.into_iter()
            .filter(|row| row.intent.starts_with("launch."))
            .map(|row| {
                let payload: Value = serde_json::from_slice(&row.payload_redacted).unwrap();
                (
                    payload["member"].as_str().unwrap().to_owned(),
                    payload["outcome"].as_str().unwrap().to_owned(),
                    payload["code"].as_str().map(str::to_owned),
                )
            })
            .collect()
    }
}

/// Boot `host_file` and return `(exit code, rows boot wrote for these members)`: a refusing Host
/// exits 78 by itself; an accepting one is stopped once every member has its row.
fn boot(journey: &Journey, host_file: &Path, members: &[&str]) -> (Option<i32>, String) {
    let before = journey.launch_rows().len();
    let mut daemon = journey.home.spawn(
        &maos(),
        &["serve", "--config", host_file.to_str().unwrap()],
        &journey.world(),
    );
    let landed = wait_until(240, "boot writes a launch row per member", || {
        journey.launch_rows().len() >= before + members.len() || daemon.has_exited()
    });
    assert!(landed, "boot did not finish: {}", daemon.stderr());
    // A refusing boot writes its launch row and then exits 78: the row can be seen a moment before
    // the exit, so give the exit a bounded moment before calling the Host one that stays up
    // (story 35.10, D-35.10-12 A: a race in this helper, seen once on the final-tree rerun).
    let exited = daemon.has_exited()
        || wait_until(3, "a refusing boot exits after its launch rows", || {
            daemon.has_exited()
        });
    let code = if exited {
        Some(daemon.wait_exit(30, "serve exit").code().unwrap_or(-1))
    } else {
        let _ = daemon.terminate(60, "serve stop");
        None
    };
    (code, daemon.stderr())
}

// ----------------------------------------------------------------------------- the journey

#[test]
fn wave_1_claims_hold_together_over_one_home() {
    let mut journey = Journey {
        home: DaemonHome::new(),
        dir: tempfile::tempdir().unwrap(),
        pins: Vec::new(),
    };
    let init = journey.home.run(
        &maos(),
        &["init", "--plain"],
        &journey.world(),
        60,
        "maos init",
    );
    assert_eq!(init.code, Some(0), "init: {}", init.stderr);

    // ── Leg 1 — hole 1: an undeclared loopback provider endpoint is refused before any byte.
    let calendar = static_server(
        "list_events",
        json!([{"id": "evt-a", "title": "Board review", "start_min": 540, "end_min": 600, "status": "confirmed"},
               {"id": "evt-b", "title": "Investor call", "start_min": 570, "end_min": 630, "status": "confirmed"}]),
        "calendar-bearer",
    );
    let slack = static_server(
        "list_messages",
        json!([{"id": "msg-1", "from": "colleague", "urgency": 1, "awaiting_reply": false}]),
        "slack-bearer",
    );
    let butler = butler_on_ollama(journey.dir.path());
    let pass = |provider: &Provider, declare_provider: bool| -> (BoundedRun, usize) {
        let mut declared = vec![
            declaration("mcp", calendar.url()),
            declaration("mcp", slack.url()),
        ];
        if declare_provider {
            declared.push(declaration("provider", &provider.url));
        }
        let mut vars = journey.world();
        vars.extend(env(&[
            ("MAOS_OLLAMA_URL", &provider.url),
            ("MAOS_OUTBOUND_PRIVATE", &declared.join(",")),
            ("MAOS_MCP_CALENDAR_URI", calendar.url()),
            ("MAOS_MCP_CALENDAR_BEARER", "calendar-bearer"),
            ("MAOS_MCP_SLACK_URI", slack.url()),
            ("MAOS_MCP_SLACK_BEARER", "slack-bearer"),
        ]));
        let before = provider.accepted();
        let run = journey.home.run(
            &maos(),
            &["run", &butler, "--live", "--once"],
            &vars,
            120,
            "butler pass",
        );
        (run, provider.accepted() - before)
    };
    let provider = Provider::start(ollama_reply());
    let (refused, connections) = pass(&provider, false);
    assert_ne!(
        refused.code,
        Some(0),
        "an undeclared endpoint must fail the pass: {}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains("outbound_http_refused"),
        "the refusal names its outbound_* code (plain http to a loopback literal): {}",
        refused.stderr
    );
    assert_eq!(connections, 0, "the fixture provider saw a connection");
    let (declared, connections) = pass(&provider, true);
    assert_eq!(
        declared.code,
        Some(0),
        "the declared control pass: {}",
        declared.stderr
    );
    assert!(connections >= 1, "the declared endpoint is reached");

    // ── The installed Spirits of legs 2 to 4, in the one registry root.
    let (good, good_key) = journey.install("good", 0x81);
    let (unbudgeted, unbudgeted_key) = journey.install("unbudgeted", 0x82);
    let (_, swapped_key) = journey.install("swapped", 0x83);
    for (name, key) in [
        ("good", &good_key),
        ("unbudgeted", &unbudgeted_key),
        ("swapped", &swapped_key),
    ] {
        journey.anchor(name, key);
    }
    // The registry-root writer's move on `swapped`: the package and the ledger entry both become
    // another publisher's (hole 4). The pins file still anchors the first key.
    let (rewritten, rewritten_key) = host::signed_package(
        &journey.work("pkg/swapped-b"),
        "swapped",
        0x84,
        "",
        &host::echo(),
    );
    assert_ne!(rewritten_key, swapped_key);
    let installed = std::fs::read_dir(journey.registry().join("installed/swapped"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(installed.join("manifest.toml"), &rewritten.manifest_toml).unwrap();
    std::fs::write(installed.join("artifact.bin"), &rewritten.artifact_bytes).unwrap();
    std::fs::write(
        installed.join("dist/spirit.wasm"),
        &rewritten.artifact_bytes,
    )
    .unwrap();
    std::fs::write(
        installed.join("signed_package.json"),
        serde_json::to_vec(&rewritten).unwrap(),
    )
    .unwrap();
    let ledger_path = journey.registry().join("installed-pins.json");
    let mut ledger: Value = serde_json::from_slice(&std::fs::read(&ledger_path).unwrap()).unwrap();
    ledger["swapped"]["publisher"] = json!(rewritten.publisher_pubkey.to_vec());
    std::fs::write(&ledger_path, serde_json::to_vec(&ledger).unwrap()).unwrap();

    let pins = journey.pins_file();
    let policy = journey.policy(&["good", "swapped"]);

    // ── Leg 3 (hole 4, the boot half): a pinned installed Spirit boots.
    let pinned = journey.host_file("host-pinned.toml", &["good"], &policy, &pins);
    let (code, stderr) = boot(&journey, &pinned, &["good"]);
    assert_eq!(
        code, None,
        "a pinned, budgeted Spirit boots and stays up: {stderr}"
    );
    assert!(
        journey
            .launch_rows()
            .iter()
            .any(|row| row.0 == "good" && row.1 == "accepted"),
        "{:?}",
        journey.launch_rows()
    );

    // ── Leg 2 (hole 3, the start gate): under `refuse` an unbudgeted Spirit does not start.
    let refusing = journey.host_file("host-refuse.toml", &["good", "unbudgeted"], &policy, &pins);
    let (code, stderr) = boot(&journey, &refusing, &["good", "unbudgeted"]);
    assert_eq!(code, Some(78), "{stderr}");
    assert!(
        stderr.contains("unbudgeted") && stderr.contains("budget_absent"),
        "the Host is refused for the unbudgeted Spirit: {stderr}"
    );
    let boot_refuse: Vec<_> = journey.launch_rows().into_iter().rev().take(2).collect();
    let boot_of = |name: &str| -> (String, Option<String>) {
        let row = boot_refuse
            .iter()
            .find(|row| row.0 == name)
            .unwrap_or_else(|| panic!("no row for {name}: {boot_refuse:?}"));
        (row.1.clone(), row.2.clone())
    };
    assert_eq!(boot_of("good"), ("accepted".to_owned(), None));
    assert_eq!(
        boot_of("unbudgeted"),
        ("refused".to_owned(), Some("budget_absent".to_owned()))
    );

    // ── Leg 3 (hole 4, the refusal half): the rewritten package is refused.
    let rewritten_host =
        journey.host_file("host-rewritten.toml", &["good", "swapped"], &policy, &pins);
    let (code, stderr) = boot(&journey, &rewritten_host, &["good", "swapped"]);
    assert_eq!(code, Some(78), "{stderr}");
    assert!(stderr.contains("installed_publisher_mismatch"), "{stderr}");

    // ── Leg 4 (hole 5): `validate --host` gives boot's outcome and code for one accepted and one
    // refused package of the refusing Host file.
    let write_package = |name: &str, pkg: &maos_domain::ports::registry::SignedPackage| {
        let path = journey.work(&format!("{name}.json"));
        std::fs::write(&path, serde_json::to_vec(pkg).unwrap()).unwrap();
        path
    };
    let maos_path = maos();
    for (name, pkg) in [("good", &good), ("unbudgeted", &unbudgeted)] {
        let package = write_package(name, pkg);
        let mut vars = journey.world();
        vars.push(("MAOS_BIN_PATH".to_owned(), maos_path.clone()));
        vars.push((
            "MAOS_PUBLISHER_PINS_FILE".to_owned(),
            pins.display().to_string(),
        ));
        let run = journey.home.run(
            &maos_spirit(),
            &[
                "validate",
                "--host",
                refusing.to_str().unwrap(),
                "--package",
                package.to_str().unwrap(),
            ],
            &vars,
            120,
            "maos-spirit validate --host",
        );
        let doc: Value = serde_json::from_str(run.stdout.trim())
            .unwrap_or_else(|error| panic!("no document ({error}): {}{}", run.stdout, run.stderr));
        let member = doc["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap();
        let (outcome, code) = boot_of(name);
        assert_eq!(member["outcome"], outcome.as_str(), "{name}: {doc}");
        assert_eq!(
            member["code"].as_str().map(str::to_owned),
            code,
            "{name}: {doc}"
        );
        // The exit code is the verdict on the package asked about.
        assert_eq!(
            run.code,
            Some(if outcome == "accepted" { 0 } else { 1 }),
            "{name}"
        );
    }

    // ── Leg 6 — hole 2: a remote operator over TLS with a per-request assertion.
    off_host_leg(&journey);

    // ── Leg 5 — the offline report names exactly the closed holes.
    let mut vars = journey.world();
    vars.push((
        "MAOS_PUBLISHER_PINS_FILE".to_owned(),
        pins.display().to_string(),
    ));
    let verify = journey.home.run(
        &maos(),
        &["verify", "--offline", "--config", pinned.to_str().unwrap()],
        &vars,
        240,
        "maos verify --offline",
    );
    let legs = leg_rows(&verify.stdout);
    let passing: BTreeSet<u32> = legs
        .iter()
        .filter(|(verdict, id, _)| verdict == "PASS" && id.starts_with("claim.hole"))
        .filter_map(|(_, id, _)| {
            id.strip_prefix("claim.hole")?
                .split('.')
                .next()?
                .parse()
                .ok()
        })
        .collect();
    assert!(
        !legs
            .iter()
            .any(|(verdict, id, _)| verdict.starts_with("FAIL") && id.starts_with("claim.hole")),
        "a closed-hole leg failed:\n{}",
        verify.stdout
    );
    // Story 43.15 — all seven legs, by number: a hole row reopened in the table must not shrink the map.
    assert_eq!(
        passing,
        (1..=7).collect::<BTreeSet<u32>>(),
        "{}",
        verify.stdout
    );
    assert_eq!(
        passing,
        closed_holes(),
        "legs at PASS against closed rows:\n{}",
        verify.stdout
    );
    let metering = legs
        .iter()
        .find(|(_, id, _)| id == "claim.hole3.metering")
        .expect("the hole 3 leg is printed");
    assert!(
        metering.2.contains("budget_refusal = refuse"),
        "the hole 3 leg names the Host's budget_refusal: {}",
        metering.2
    );
}

/// Hole 2 through real processes: a booted Host serving `[host.remote_door]`, `maosctl` over https.
fn off_host_leg(journey: &Journey) {
    const AUDIENCE: &str = "https://door.journey.example/operator";
    const ISSUER: &str = "https://idp.journey.example";
    let identity = a2a::Identity::new(&["localhost", "127.0.0.1"]);
    let issuer = a2a::Issuer::new("journey-door-key");
    let door_dir = journey.work("remote-door");
    std::fs::create_dir_all(&door_dir).unwrap();
    let ca = door_dir.join("ca.pem");
    std::fs::write(&ca, &identity.cert_pem).unwrap();
    std::fs::write(door_dir.join("door.pem"), &identity.cert_pem).unwrap();
    let key = door_dir.join("door.key");
    std::fs::write(&key, &identity.key_pem).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let host_file = door_dir.join("host.toml");
    std::fs::write(
        &host_file,
        format!(
            "[host]\ninference_mode = 'replay'\n\n[[host.spirits]]\nmanifest = '{}'\n\n\
             [host.remote_door]\nbind = '127.0.0.1:{port}'\ntls_cert = '{}'\ntls_key = '{}'\n",
            root().join("spirits/nash/manifest.toml").display(),
            door_dir.join("door.pem").display(),
            key.display(),
        ),
    )
    .unwrap();
    let token = |subject: &str| {
        issuer.token(
            &issuer.kid,
            &json!({"iss": ISSUER, "sub": subject, "aud": AUDIENCE, "exp": 4_000_000_000u64, "iat": 1_700_000_000u64}),
        )
    };
    let assertion = journey.write_private("alice.jwt", &token("alice"));

    let mut vars = journey.world();
    vars.extend(env(&[
        ("MAOS_SSO_JWKS", &issuer.jwks()),
        ("MAOS_SSO_ISSUERS", ISSUER),
        ("MAOS_SSO_AUDIENCE", AUDIENCE),
        ("MAOS_SSO_ALGS", "ES256"),
    ]));
    let mut daemon = journey.home.spawn(
        &maos(),
        &["serve", "--config", host_file.to_str().unwrap()],
        &vars,
    );
    let served = wait_until(240, "the remote door serves", || {
        daemon.stderr().contains("remote operator door serving on") || daemon.has_exited()
    });
    assert!(
        served && !daemon.has_exited(),
        "the remote door did not come up: {}",
        daemon.stderr()
    );

    let maosctl = binaries::resolve("maosctl", option_env!("CARGO_BIN_EXE_maosctl"));
    let endpoint = format!("https://127.0.0.1:{port}");
    let mut client = journey.world();
    client.extend(env(&[
        ("MAOS_OPERATOR_HTTP_ENDPOINT", &endpoint),
        ("MAOS_OPERATOR_CA_FILE", ca.to_str().unwrap()),
        ("MAOS_OPERATOR_ASSERTION_FILE", assertion.to_str().unwrap()),
    ]));
    let run = journey.home.run(
        &maosctl,
        &["pause", "nash"],
        &client,
        60,
        "maosctl pause over https",
    );
    assert_eq!(
        run.code,
        Some(0),
        "a permitted verb over TLS with an assertion: {}{}",
        run.stdout,
        run.stderr
    );
    assert!(
        run.stderr.contains("operator:") && run.stderr.contains("alice"),
        "the reply names the asserted principal: {}",
        run.stderr
    );
    assert!(!run.stderr.contains("single-bearer"), "{}", run.stderr);

    // The shared bearer never goes off-host: maosctl refuses to send it, and the door refuses it.
    let mut with_bearer = client.clone();
    with_bearer.push((
        "MAOS_OPERATOR_BEARER_TOKEN".to_owned(),
        "0123456789abcdef0123456789abcdef".to_owned(),
    ));
    let refused = journey.home.run(
        &maosctl,
        &["pause", "nash"],
        &with_bearer,
        60,
        "maosctl with a bearer",
    );
    assert_eq!(
        refused.code,
        Some(78),
        "{}{}",
        refused.stdout,
        refused.stderr
    );
    let addr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut conn = a2a::Conn::open(addr, &identity, None);
    let bearer_only = conn
        .exchange(&a2a::http_request(
            "GET",
            "/v1/daemon",
            &[("Authorization", "Bearer 0123456789abcdef0123456789abcdef")],
            b"",
        ))
        .expect("the door answers a bearer");
    assert_eq!(bearer_only.status, 400, "{}", bearer_only.text());
    assert!(bearer_only.text().contains("operator_bearer_offhost"));
    let mut conn = a2a::Conn::open(addr, &identity, None);
    let neither = conn
        .exchange(&a2a::http_request("GET", "/v1/daemon", &[], b""))
        .expect("the door answers an unauthenticated request");
    assert_eq!(neither.status, 401, "{}", neither.text());

    let _ = daemon.terminate(60, "remote door host stop");
}

/// `(verdict, leg id, evidence line)` of every leg row `maos verify` printed.
fn leg_rows(stdout: &str) -> Vec<(String, String, String)> {
    let lines: Vec<&str> = stdout.lines().collect();
    let mut out = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let mut words = line.split_whitespace();
        let (Some(verdict), Some(id)) = (words.next(), words.next()) else {
            continue;
        };
        if !(verdict.starts_with("PASS")
            || verdict.starts_with("FAIL")
            || verdict.starts_with("SKIPPED"))
        {
            continue;
        }
        let evidence = lines
            .get(at + 1)
            .and_then(|next| next.trim().strip_prefix("evidence:"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        out.push((verdict.to_owned(), id.to_owned(), evidence));
    }
    out
}

/// The `[[hole]]` rows with `status = "closed"` in the failure-mode table.
fn closed_holes() -> BTreeSet<u32> {
    let table: toml::Value = toml::from_str(
        &std::fs::read_to_string(root().join("docs/controls/failure-modes.toml")).unwrap(),
    )
    .unwrap();
    table["hole"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hole| hole["status"].as_str() == Some("closed"))
        .map(|hole| u32::try_from(hole["id"].as_integer().unwrap()).unwrap())
        .collect()
}
