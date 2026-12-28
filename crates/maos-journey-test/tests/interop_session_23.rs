#![forbid(unsafe_code)]

//! Epic 23 exit line 1 — `interop_session_23` (Story 23-5 AC5; D-23-5-26 A, D-23-5-29).
//!
//! ONE test, ONE home, ONE Transparency Log. Three real surfaces, each a real `maos` process
//! over the same `MAOS_HOME`, one after another (the store lock is a process lock, so the
//! surfaces run in separate processes — the claim boundary of D-23-5-26 A):
//!
//! 1. an editor drives `maos acp-server` over NDJSON through one lifecycle verb and one halt
//!    decision, answered by the real kernel resolvers;
//! 2. Researcher's live MCP path (`maos run spirits/researcher/manifest.toml --live --once`,
//!    JR-2's invocation) reaches a `web` MCP server protected by 23-1's `ConformantMcp` +
//!    `OAuthFixture` (discovery, token request, resource-bound bearer). Two reds first: the
//!    credential-less pass and the static-bearer pass are refused, make no token request and
//!    journal no `McpInvocation`; then the OAuth pass delivers and journals one;
//! 3. a real `maos serve` Host exposes Mira over A2A v1.0 on its TLS listener: a fixture peer
//!    fetches and verifies the signed card against the Host's pinned key, sends a task, and
//!    reads Mira's answer back by `GetTask`; then the Host, through the operator door, sends
//!    outbound tasks to fixture peers, only after verifying each peer's card against its
//!    pinned key, and polls the task it created (`GET /v1/a2a/send/<peer>/<task_id>`).
//!
//! Everything is `127.0.0.1`: no wall clock, no fixed sleep, no secret beyond throw-away
//! fixture values, no network beyond loopback. Every wait is `wait_until` (a liveness bound
//! that fails closed) and every oracle below names the failure it catches.
//!
//! Prerequisites are PREBUILT, never built here (the binaries must come from the current
//! tree, `online-adapters` on, which is the default): `maos` and `maosctl` in the selected
//! `target/debug` (`cargo build -p maos-bin -p maos-cli`). A missing or stale binary fails
//! the test before it starts.
//!
//! # T0 finding and ruling: D-23-5-26 falls back to A
//!
//! D-23-5-26 is "B, falling back to A if T0 shows Researcher cannot run as a native directed
//! runner". T0 shows exactly that:
//! - `crates/maos-bin/src/main.rs:6359` — the host/topology loader refuses
//!   `LoadedSpiritKind::Butler | LoadedSpiritKind::Researcher` ("topology manifests currently
//!   accept deterministic class Spirits only"): Researcher cannot be a Host Spirit under
//!   `serve`;
//! - `crates/maos-bin/src/main.rs:4507` — Researcher's live MCP wiring exists only for
//!   `maos run --live`;
//! - `spirits/researcher/src/lib.rs:676-732` — Researcher has only `on_idle` and
//!   `on_consolidate`, no task handler (Mira's `handle_task` is Story 22-8's). B needs a new
//!   directed-task contract for Researcher; it is not a wiring job.
//!
//! A applies: one test, one home and Transparency Log, three surfaces as shipped —
//! `maos acp-server`, a `serve` Host with the A2A listener exposing Mira, and Researcher's
//! live MCP path with 23-1's OAuth fixture.
//!
//! # Claim boundary (stated, not hidden)
//!
//! The surfaces run in SEPARATE processes over one home. The A2A task reaches Mira, a native
//! Spirit with no MCP tool; the MCP leg is Researcher's own `run --live` pass. The chain
//! "peer task → one Spirit → protected MCP" is NOT claimed. The ACP leg talks to its own
//! `acp-server` process, whose resolvers know no loaded Spirit, so the lifecycle and halt
//! answers are typed refusals, and its only log evidence is that the process opened the same
//! log. The Researcher pass ends refused `Unconfigured` on a zero-provider box (JR-2).

#[path = "support/binaries.rs"]
mod binaries;
#[path = "support/a2a_peer_23_5.rs"]
mod peer;

use maos_a2a_http::{verify_card_json, CardSigner, TrustedKey};
use maos_bin::mcp_oauth::env_name;
use maos_domain::operator_door::{control_file_path, ControlFile};
use maos_domain::ports::McpServer;
use maos_journey_test::host::{workspace_root, Binaries, Host};
use maos_journey_test::{wait_until, ChallengeStyle, ConformantMcp, McpEra, OAuthFixture};
use maos_kernel_core::iac::transparency_log::FrameKind;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const CLIENT_ID: &str = "interop-client-23";
const SECRET: &str = "interop-secret-23-canary";
const TOKEN_PREFIX: &str = "interop-23-token-";
const STATIC_BEARER: &str = "interop-23-static-bearer";
const PRM_PATH: &str = "/.well-known/oauth-protected-resource/mcp";

const ADMIT_INTENT: &str = "diagnosis-handoff:read-only-evidence";
const CASSETTE: &str = "crates/maos-journey-test/cassettes/j5/always-on.json";
/// Free text: the cassette's first entry is the signal Mira's adapter makes of it.
const INCIDENT: &str = "payments-api error rate jumped to 42% right after the 14:02 deploy";

const ALIAS: &str = "interop-agent";
const PEER_NAME: &str = "interop-peer";
const OUTBOUND_OK: &str = "interop-outbound";
const OUTBOUND_FORGED: &str = "forged-outbound";
const OUTBOUND_MESSAGE: &str = "message-outbound";
const OUTBOUND_TEXT: &str = "hello from the interop Host";

/// Liveness bound for every `wait_until` (never an assertion about speed).
const BOUND: u64 = 90;

fn maos() -> PathBuf {
    PathBuf::from(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos")))
}

fn maosctl() -> PathBuf {
    PathBuf::from(binaries::resolve("maosctl", None))
}

// ------------------------------------------------------------------------------------ world

/// The one home: the shared boot helper (`maos_journey_test::host::Host`, D-23-5-29 A) owns the
/// directory, `MAOS_HOME` and the Host file, and runs `maos init` once; every process of the
/// session (`acp-server`, the three Researcher passes, `serve`, `maosctl`) is a `Command` the
/// helper builds under an EMPTY environment of its own.
struct World {
    host: Host,
    /// The session's one audit signing key (a throw-away seed, mode 0600).
    key: PathBuf,
}

impl World {
    fn new() -> Self {
        let mut host = Host::new_isolated(
            Binaries {
                maos: maos(),
                maosctl: maosctl(),
            },
            workspace_root().join(CASSETTE),
            "",
        );
        let key = host.dir.join("audit-signing.key");
        std::fs::write(&key, "23".repeat(32)).expect("audit key seed");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600))
                .expect("audit key mode");
        }
        host.set_boot_env("MAOS_AUDIT_KEY", &key.display().to_string());
        Self { host, key }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.host.dir.join(name)
    }

    /// A process of the session: the helper's world, the one audit signing key, and nothing
    /// inherited.
    fn command(&self, program: &Path) -> Command {
        let mut command = self.host.command(program);
        command.env("MAOS_AUDIT_KEY", &self.key);
        command
    }

    /// Run `command` to completion with its output in files; bounded, fails closed.
    fn finish(&self, mut command: Command, label: &str) -> Finished {
        let stdout = self.path(&format!("{label}.stdout"));
        let stderr = self.path(&format!("{label}.stderr"));
        let mut child = command
            .stdout(Stdio::from(
                std::fs::File::create(&stdout).expect("stdout file"),
            ))
            .stderr(Stdio::from(
                std::fs::File::create(&stderr).expect("stderr file"),
            ))
            .spawn()
            .unwrap_or_else(|error| panic!("{label}: spawn: {error}"));
        if !wait_until(BOUND, label, || {
            child.try_wait().expect("try_wait").is_some()
        }) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{label}: did not finish");
        }
        let status = child.wait().expect("wait");
        Finished {
            success: status.success(),
            stdout: std::fs::read_to_string(stdout).unwrap_or_default(),
            stderr: std::fs::read_to_string(stderr).unwrap_or_default(),
        }
    }

    fn journal(&self) -> Connection {
        let connection = Connection::open_with_flags(
            self.host.journal_path(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the one Transparency Log opens read-only");
        connection
            .busy_timeout(Duration::from_secs(5))
            .expect("busy timeout");
        connection
    }

    fn count(&self, sql: &str, params: impl rusqlite::Params) -> i64 {
        self.journal()
            .query_row(sql, params, |row| row.get(0))
            .expect("count query")
    }

    /// Distinct `maos` processes that have written to the log (each boot has its own nonce).
    fn boots(&self) -> i64 {
        // `maos init` creates no log: the first process to boot creates it.
        if !self.host.journal_path().exists() {
            return 0;
        }
        self.count(
            "SELECT COUNT(DISTINCT boot_nonce) FROM transparency_log",
            rusqlite::params![],
        )
    }

    fn mcp_rows(&self) -> i64 {
        self.count(
            "SELECT COUNT(*) FROM transparency_log WHERE kind = ?1",
            [FrameKind::McpInvocation as i64],
        )
    }

    /// One authenticated call on the operator door (`control.json`): `(status, JSON body)`.
    fn door(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let control = ControlFile::load(&control_file_path(&self.host.home)).expect("control.json");
        let endpoint = control.endpoint_addr().expect("door endpoint");
        let mut stream = TcpStream::connect(endpoint).expect("connect to the door");
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .expect("read bound");
        let payload = body.map(Value::to_string).unwrap_or_default();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {endpoint}\r\nAuthorization: Bearer {}\r\n\
             Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
            control.token,
            payload.len()
        )
        .expect("write to the door");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).expect("read the door answer");
        let text = String::from_utf8_lossy(&raw).into_owned();
        let status = text
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3))
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no door status line: {text:?}"));
        let body = text.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }
}

struct Finished {
    success: bool,
    stdout: String,
    stderr: String,
}

// -------------------------------------------------------------------------------- surface 1

/// ACP over NDJSON: one session, one lifecycle verb, one halt decision.
fn acp_session(world: &World) -> Vec<Value> {
    let session = "[10,5,0,0,0,0,0,0,0,0,0,0,0,0,0,0]";
    let script = [
        format!(
            r#"{{"kind":"session_start","session_id":{session},"editor_id":"interop-editor","editor_version":"23.5"}}"#
        ),
        format!(
            r#"{{"kind":"lifecycle_verb","session_id":{session},"decision_id":[172,2,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"verb":"load","spirit_id":"interop-spirit"}}"#
        ),
        format!(
            r#"{{"kind":"halt_resolve","session_id":{session},"decision_id":[172,2,0,0,0,0,0,0,0,0,0,0,0,0,0,1],"halt_id":"halt-interop-1","resolution":"approve"}}"#
        ),
        format!(r#"{{"kind":"session_end","session_id":{session}}}"#),
    ]
    .join("\n")
        + "\n";
    let input = world.path("acp.ndjson");
    std::fs::write(&input, script).expect("ACP script");
    let mut command = world.command(&maos());
    command
        .env("MAOS_ONE_SHOT", "acp-server")
        .stdin(Stdio::from(std::fs::File::open(&input).expect("ACP input")));
    let run = world.finish(command, "acp");
    assert!(run.success, "maos acp-server failed: {}", run.stderr);
    assert!(
        !run.stderr.contains("StubLifecycleResolver") && !run.stderr.contains("StubHaltResolver"),
        "the binary ACP path must run the real resolvers: {}",
        run.stderr
    );
    run.stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("each ACP answer is JSON"))
        .collect()
}

// -------------------------------------------------------------------------------- surface 2

fn origin_of(mcp: &ConformantMcp) -> &str {
    mcp.url().strip_suffix("/mcp").expect("the fixture path")
}

/// A protected resource and its authorization server, wired as the specification says: a 401
/// with `resource_metadata`, the PRM at the path-inserted well-known URI, RFC 8414 metadata.
fn protected_pair() -> (ConformantMcp, OAuthFixture) {
    let auth = OAuthFixture::start(TOKEN_PREFIX);
    let mcp = ConformantMcp::start(McpEra::Modern, None);
    mcp.require_oauth(
        TOKEN_PREFIX,
        ChallengeStyle::Metadata {
            url: format!("{}{PRM_PATH}", origin_of(&mcp)),
            scope: None,
        },
    );
    mcp.set_document(
        PRM_PATH,
        "200 OK",
        &json!({
            "resource": mcp.url(),
            "authorization_servers": [auth.issuer()],
            "scopes_supported": [],
        })
        .to_string(),
    );
    (mcp, auth)
}

/// How the Researcher's `web` server is reached.
#[derive(Clone, Copy)]
enum Credential<'a> {
    /// No credential of any kind.
    None,
    /// A static bearer (`MAOS_MCP_WEB_BEARER`) and no OAuth setting.
    StaticBearer,
    /// 23-1's OAuth client-credentials settings.
    OAuth(&'a OAuthFixture),
}

/// One `maos run spirits/researcher/manifest.toml --live --once` pass (JR-2's invocation and
/// cassette) with ONLY the `web` MCP server set: `researcher_mcp_builder` wires whichever
/// `MAOS_MCP_{WEB,ARXIV,GITHUB,CITATION_GRAPH}_URI` is set and leaves the rest `Unconfigured`
/// (`main.rs` `ResearcherLiveMcpClient`), so one protected server is all the pass needs.
fn researcher_pass(
    world: &World,
    mcp: &ConformantMcp,
    credential: Credential<'_>,
    label: &str,
) -> Finished {
    let mut command = world.command(&maos());
    command
        .args([
            "run",
            "spirits/researcher/manifest.toml",
            "--live",
            "--once",
        ])
        .env(
            "MAOS_REPLAY_CASSETTE",
            workspace_root()
                .join("crates/maos-journey-test/cassettes/j-researcher/survey-distill.json"),
        )
        // JR-2: ambient keys must not flip the router default.
        .env("MAOS_OPENAI_API_KEY", "")
        .env("MAOS_ANTHROPIC_API_KEY", "")
        .env("MAOS_MCP_WEB_URI", mcp.url())
        .env(
            "MAOS_OUTBOUND_PRIVATE",
            match &credential {
                // The OAuth exchange touches the issuer too (class `mcp`, D-35.2-01).
                Credential::OAuth(auth) => [mcp.url(), auth.issuer()]
                    .map(maos_journey_test::loopback_declaration)
                    .join(","),
                _ => maos_journey_test::loopback_declaration(mcp.url()),
            },
        );
    match credential {
        Credential::None => {}
        Credential::StaticBearer => {
            command.env("MAOS_MCP_WEB_BEARER", STATIC_BEARER);
        }
        Credential::OAuth(auth) => {
            command
                .env(env_name(McpServer::Web, "ISSUER"), auth.issuer())
                .env(env_name(McpServer::Web, "CLIENT_ID"), CLIENT_ID)
                .env(env_name(McpServer::Web, "CLIENT_SECRET"), SECRET);
        }
    }
    let run = world.finish(command, label);
    assert!(
        run.stderr.contains("researcher live MCP port wired"),
        "the Researcher's live MCP port was not wired ({label}): {}",
        run.stderr
    );
    // JR-2 / Story 18-3 CR-4: on a zero-provider box the bound pass is refused typed, never the
    // summarize fallback's exit 0. The truth of the end state is asserted, not papered over.
    assert!(
        !run.success,
        "a zero-provider bound pass must exit non-zero ({label}): {}",
        run.stderr
    );
    assert!(
        run.stderr.contains("on_idle pass refused") && run.stderr.contains("Unconfigured"),
        "the bound pass is refused typed `Unconfigured` ({label}): {}",
        run.stderr
    );
    run
}

// -------------------------------------------------------------------------------- surface 3

/// TOML inline table of a public JWK (every member a string).
fn inline_jwk(jwk: &Value) -> String {
    let members: Vec<String> = jwk
        .as_object()
        .expect("a JWK is an object")
        .iter()
        .map(|(name, value)| {
            format!(
                "{} = {}",
                serde_json::to_string(name).expect("member name"),
                serde_json::to_string(value.as_str().expect("string JWK member"))
                    .expect("member value")
            )
        })
        .collect();
    format!("{{ {} }}", members.join(", "))
}

// ------------------------------------------------------------------------------------ oracle

/// No credential in any file under `root`, or in `outputs`.
fn assert_no_canaries(root: &Path, outputs: &[&str], canaries: &[&str]) {
    for output in outputs {
        for canary in canaries {
            assert!(
                !output.contains(canary),
                "a credential reached a process output"
            );
        }
    }
    fn walk(path: &Path, canaries: &[&str]) {
        for entry in std::fs::read_dir(path).expect("scan directory") {
            let entry = entry.expect("scan entry");
            let kind = entry.file_type().expect("scan type");
            if kind.is_dir() {
                walk(&entry.path(), canaries);
            } else if kind.is_file() {
                let bytes = std::fs::read(entry.path()).expect("scan file");
                for canary in canaries {
                    assert!(
                        !bytes
                            .windows(canary.len())
                            .any(|window| window == canary.as_bytes()),
                        "a credential reached a persisted file: {}",
                        entry.path().display()
                    );
                }
            }
        }
    }
    walk(root, canaries);
}

#[test]
fn one_home_one_log_acp_oauth_mcp_and_a2a_in_one_session() {
    let mut world = World::new();
    let boots_at_start = world.boots();

    // ===== (i) the editor surface: one lifecycle verb and one halt decision over NDJSON ====
    let frames = acp_session(&world);
    assert_eq!(
        frames.len(),
        4,
        "session_ready, two receipts, session_terminated: {frames:?}"
    );
    assert_eq!(frames[0]["kind"], "session_ready");
    assert_eq!(frames[1]["kind"], "lifecycle_receipt");
    assert_eq!(
        frames[1]["decision_id"],
        json!([172, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
    );
    assert_eq!(frames[1]["verb"], "load");
    // The REAL kernel resolver refuses a Spirit it has not loaded: a stub would answer "ok"
    // with a pid. A typed refusal is the fail-closed answer, and it is the one asserted.
    assert_eq!(frames[1]["outcome"], "error", "{}", frames[1]);
    assert_eq!(frames[1]["error"]["code"], -32000, "{}", frames[1]);
    assert_eq!(frames[2]["kind"], "halt_receipt");
    assert_eq!(frames[2]["halt_id"], "halt-interop-1");
    assert_eq!(
        frames[2]["outcome"], "error",
        "an unknown halt resolves nothing: {}",
        frames[2]
    );
    assert_eq!(frames[3]["kind"], "session_terminated");
    assert_eq!(
        world.boots(),
        boots_at_start + 1,
        "the ACP process must have opened the SAME Transparency Log (one new boot)"
    );

    // ===== (ii) Researcher's live MCP path against 23-1's protected server ===================
    let (mcp, auth) = protected_pair();
    let mcp_rows_before = world.mcp_rows();

    // Proven red 1: no credential at all. The protected server refuses; the Host makes no
    // OAuth discovery and no token request, sends no Authorization header, and journals no
    // delivered invocation.
    researcher_pass(&world, &mcp, Credential::None, "researcher-bare");
    assert!(
        auth.requests().is_empty(),
        "no OAuth discovery without OAuth configured"
    );
    assert!(
        mcp.requests()
            .iter()
            .all(|request| request.header("authorization").is_none()),
        "the credential-less pass must carry no Authorization header"
    );
    assert_eq!(
        world.mcp_rows(),
        mcp_rows_before,
        "a refused call is not a delivered invocation"
    );

    // Proven red 2 (AC5): pointing the MCP leg at the static-bearer path fails (ii). The
    // static bearer is sent and refused; no token request, no issued bearer, no delivery.
    researcher_pass(&world, &mcp, Credential::StaticBearer, "researcher-static");
    assert!(
        auth.requests().is_empty(),
        "a static bearer must not start OAuth discovery"
    );
    assert!(
        mcp.requests().iter().any(|request| request
            .header("authorization")
            .is_some_and(|value| value.contains(STATIC_BEARER))),
        "the static-bearer pass must really have sent its bearer (else it proves nothing)"
    );
    assert!(
        mcp.requests().iter().all(|request| request
            .header("authorization")
            .is_none_or(|value| !value.contains(TOKEN_PREFIX))),
        "no issued OAuth bearer may appear on the static-bearer path"
    );
    assert_eq!(
        world.mcp_rows(),
        mcp_rows_before,
        "the static bearer is not a delivery"
    );

    // The OAuth path: discovery, one token request, a resource-bound bearer, a delivery.
    researcher_pass(&world, &mcp, Credential::OAuth(&auth), "researcher-oauth");
    let token_requests = auth.token_requests();
    assert_eq!(token_requests.len(), 1, "exactly one token request");
    let basic = token_requests[0]
        .header("authorization")
        .and_then(|value| value.strip_prefix("Basic "))
        .expect("client-credentials Basic authentication")
        .to_owned();
    assert!(
        mcp.requests().iter().any(|request| request
            .header("authorization")
            .is_some_and(|value| value.starts_with("Bearer ") && value.contains(TOKEN_PREFIX))),
        "the protected server never saw the issued bearer"
    );
    assert!(
        world.mcp_rows() > mcp_rows_before,
        "a delivered Researcher MCP call writes an McpInvocation row to the shared log"
    );
    assert!(
        world.boots() >= boots_at_start + 4,
        "ACP and the three Researcher passes share the log"
    );

    // ===== (iii) the A2A v1.0 surface: a real Host, both directions ==========================
    let listener = peer::Identity::new("localhost");
    let inbound = peer::Identity::new("interop-peer");
    let stranger = peer::Identity::new("stranger");
    let addr = peer::reserve_loopback();
    std::fs::write(world.path("listener.pem"), &listener.cert_pem).expect("listener cert");
    std::fs::write(world.path("listener.key"), &listener.key_pem).expect("listener key");

    let pinned = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().expect("card key"))
        .expect("card signer");
    let impostor = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().expect("card key"))
        .expect("card signer");
    let outbound_peer = peer::PeerFixture::start(&pinned, peer::Mode::Task);
    // Signs with the impostor's key while the Host pins `pinned`: the card must be refused.
    let forged_peer = peer::PeerFixture::start(&impostor, peer::Mode::Task);
    let message_signer = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().expect("card key"))
        .expect("card signer");
    let message_peer = peer::PeerFixture::start(&message_signer, peer::Mode::Message);

    // The Host file: Mira and Nash from the shared helper, then the cohort consent and the A2A
    // table. Every path in it (`listener.pem`, `listener.key`) is relative to the Host's own
    // directory, where the listener identity was written above.
    let tail = format!(
        "[[host.a2a_peers]]\nspirit = 'mira'\nsend_allowlist = ['{ADMIT_INTENT}']\n\n\
         [[host.a2a_peers]]\nspirit = 'nash'\naccept_allowlist = ['{ADMIT_INTENT}']\n\n\
         [host.a2a]\nbind = '{addr}'\npublic_url = 'https://{addr}'\n\
         tls_cert = 'listener.pem'\ntls_key = 'listener.key'\n\n\
         [[host.a2a.expose]]\nspirit = 'mira'\nalias = '{ALIAS}'\n\n\
         [[host.a2a.peer]]\nname = '{PEER_NAME}'\ncert_fingerprint = '{fingerprint}'\n\
         intents = {{ {ALIAS} = ['a2a-task:send', 'a2a-task:read'] }}\n\n\
         [[host.a2a.outbound]]\nname = '{OUTBOUND_OK}'\ncard_url = '{ok_card}'\nkey = {ok_key}\n\n\
         [[host.a2a.outbound]]\nname = '{OUTBOUND_FORGED}'\ncard_url = '{forged_card}'\nkey = {ok_key}\n\n\
         [[host.a2a.outbound]]\nname = '{OUTBOUND_MESSAGE}'\ncard_url = '{message_card}'\nkey = {message_key}\n",
        fingerprint = inbound.fingerprint(),
        ok_card = outbound_peer.card_url(),
        forged_card = forged_peer.card_url(),
        message_card = message_peer.card_url(),
        message_key = inline_jwk(&message_signer.public_jwk()),
        ok_key = inline_jwk(&pinned.public_jwk()),
    );
    world.host.write_config(&tail);
    // The fixture peers are loopback: the outbound policy reaches them only as declared `a2a`
    // endpoints (story 35.2, D-35.2-07).
    world.host.set_boot_env(
        "MAOS_OUTBOUND_PRIVATE",
        &[&outbound_peer, &forged_peer, &message_peer]
            .map(|fixture| maos_journey_test::loopback_declaration_in("a2a", &fixture.card_url()))
            .join(","),
    );
    world.host.boot();
    world.host.await_cast();
    assert!(
        world.boots() >= boots_at_start + 4,
        "the Host is a further process on the same log"
    );

    // -- inbound: the fixture peer fetches and verifies the card, sends a task, reads it back
    let client = peer::TlsClient::new(addr, &listener, Some(&inbound));
    assert!(
        wait_until(BOUND, "the A2A listener never answered", || client
            .request("GET", "/.well-known/agent-card.json", "")
            .is_ok()),
        "{}",
        world.host.stderr()
    );
    let card_bytes = client.ok("GET", "/.well-known/agent-card.json", "");
    // The card key is distributed out of band: the peer reads the Host's public JWK from its
    // home, never from the card it is verifying.
    let host_jwk: Value = serde_json::from_slice(
        &std::fs::read(world.host.home.join("a2a/card-signing-key.pub.jwk"))
            .expect("card public JWK"),
    )
    .expect("card JWK JSON");
    let host_key = TrustedKey::from_jwk(&host_jwk).expect("pinned card key");
    let (card, kid) = verify_card_json(card_bytes.as_bytes(), &[host_key]).expect("card verifies");
    assert_eq!(card["name"], ALIAS);
    assert_eq!(kid, TrustedKey::from_jwk(&host_jwk).unwrap().kid());
    assert!(
        verify_card_json(card_bytes.as_bytes(), &[impostor.trusted_key()]).is_err(),
        "a card must NOT verify against a key that is not the pinned one"
    );

    let sent: Value = serde_json::from_str(
        &client.ok(
            "POST",
            &format!("/a2a/{ALIAS}"),
            &json!({
                "jsonrpc": "2.0", "id": 1, "method": "SendMessage",
                "params": { "message": {
                    "messageId": "interop-1", "role": "ROLE_USER", "parts": [{ "text": INCIDENT }],
                }},
            })
            .to_string(),
        ),
    )
    .expect("SendMessage reply is JSON");
    let task_id = sent["result"]["task"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("SendMessage returned no task: {sent}"))
        .to_owned();
    let mut last = Value::Null;
    assert!(
        wait_until(BOUND, "the peer task never completed", || {
            last = serde_json::from_str(
                &client.ok(
                    "POST",
                    &format!("/a2a/{ALIAS}"),
                    &json!({"jsonrpc":"2.0","id":2,"method":"GetTask","params":{"id":task_id}})
                        .to_string(),
                ),
            )
            .expect("GetTask reply is JSON");
            last["result"]["status"]["state"] == "TASK_STATE_COMPLETED"
        }),
        "{last}\n{}",
        world.host.stderr()
    );
    let answer: Value = serde_json::from_str(
        last["result"]["artifacts"][0]["parts"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("no answer artifact: {last}")),
    )
    .expect("Mira's answer is JSON");
    assert_eq!(answer["subject"], "payments-api", "{answer}");

    // An identity the Host does not admit gets nothing: refused before JSON-RPC, no task row.
    let accepted_before = world.count(
        "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'task.%:accepted'",
        rusqlite::params![],
    );
    match peer::TlsClient::new(addr, &listener, Some(&stranger)).request(
        "POST",
        &format!("/a2a/{ALIAS}"),
        &json!({
            "jsonrpc": "2.0", "id": 3, "method": "SendMessage",
            "params": { "message": {
                "messageId": "interop-stranger", "role": "ROLE_USER", "parts": [{ "text": INCIDENT }],
            }},
        })
        .to_string(),
    ) {
        Ok((status, body)) => assert_eq!(status, 401, "an unadmitted certificate: {body}"),
        Err(_) => {} // refused at the TLS layer: equally closed
    }
    assert_eq!(
        world.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'task.%:accepted'",
            rusqlite::params![],
        ),
        accepted_before,
        "an unadmitted peer must mint no task"
    );

    // -- the rows of the inbound task, in the one log, in order
    let accepted = format!("task.{task_id}:accepted");
    let (accepted_row, payload): (i64, String) = world
        .journal()
        .query_row(
            "SELECT rowid, CAST(payload_redacted AS TEXT) FROM transparency_log WHERE intent = ?1",
            [&accepted],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("exactly one acceptance row for the peer task");
    let payload: Value = serde_json::from_str(&payload).expect("acceptance payload JSON");
    assert_eq!(payload["origin"], "a2a");
    assert_eq!(payload["actor"], PEER_NAME);
    // An answered task is three facts in order: its acceptance row, the reply, then its `completed` row. The
    // reply is correlated by the attempt id (story 43.5), so it is found by its place between the two.
    let completed_row: i64 = world
        .journal()
        .query_row(
            "SELECT rowid FROM transparency_log WHERE intent = ?1",
            [format!("task.{task_id}:completed")],
            |row| row.get(0),
        )
        .expect("one terminal row for the answered task");
    let replies: i64 = world
        .journal()
        .query_row(
            "SELECT COUNT(*) FROM transparency_log WHERE correlation_id LIKE 'maos.task-reply/%' \
             AND kind = ?1 AND rowid > ?2 AND rowid < ?3",
            rusqlite::params![FrameKind::TaskComplete as i64, accepted_row, completed_row],
            |row| row.get(0),
        )
        .expect("the reply rows");
    assert_eq!(
        replies, 1,
        "log before deliver: Mira's reply row lies between accepted {accepted_row} and completed {completed_row}"
    );
    assert_eq!(
        world.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE ?1",
            [format!("task.{task_id}:%")],
        ),
        2,
        "only the acceptance and terminal rows carry the task intent"
    );

    // -- outbound: the Host verifies the peer's card BEFORE it sends anything
    let (status, report) = world.door(
        "POST",
        "/v1/a2a/send",
        Some(&json!({ "peer": OUTBOUND_OK, "text": OUTBOUND_TEXT })),
    );
    assert_eq!(status, 200, "{report}\n{}", world.host.stderr());
    assert_eq!(report["task_id"], peer::PEER_TASK_ID, "{report}");
    assert_eq!(
        report["kid"],
        pinned.kid(),
        "the pinned key verified the card: {report}"
    );
    let seen = outbound_peer.seen();
    assert_eq!(
        seen.len(),
        2,
        "one card fetch then one send, nothing else: {seen:?}"
    );
    assert_eq!(
        (seen[0].method.as_str(), seen[0].path.as_str()),
        ("GET", peer::CARD_PATH)
    );
    assert_eq!(
        (seen[1].method.as_str(), seen[1].path.as_str()),
        ("POST", peer::INTERFACE_PATH),
        "the card fetch must precede the send"
    );
    let call = seen[1].json();
    assert_eq!(call["method"], "SendMessage");
    assert_eq!(call["params"]["message"]["parts"][0]["text"], OUTBOUND_TEXT);
    assert_eq!(call["params"]["message"]["role"], "ROLE_USER");
    assert_eq!(seen[1].header("a2a-version"), Some("1.0"));
    assert!(
        seen[1].header("authorization").is_none(),
        "no bearer was configured"
    );

    // -- outbound poll through the real door: the card is verified AGAIN, then one GetTask
    let (status, polled) = world.door(
        "GET",
        &format!("/v1/a2a/send/{OUTBOUND_OK}/{}", peer::PEER_TASK_ID),
        None,
    );
    assert_eq!(status, 200, "{polled}\n{}", world.host.stderr());
    assert_eq!(polled["task_id"], peer::PEER_TASK_ID, "{polled}");
    assert_eq!(polled["state"], "TASK_STATE_COMPLETED", "{polled}");
    assert_eq!(polled["text"], peer::PEER_ANSWER, "{polled}");
    assert_eq!(polled["kid"], pinned.kid(), "{polled}");
    let seen = outbound_peer.seen();
    assert_eq!(
        seen.len(),
        4,
        "send, then re-verified card and one GetTask: {seen:?}"
    );
    assert_eq!(
        (seen[2].method.as_str(), seen[2].path.as_str()),
        ("GET", peer::CARD_PATH)
    );
    assert_eq!(
        (seen[3].method.as_str(), seen[3].path.as_str()),
        ("POST", peer::INTERFACE_PATH)
    );
    let get_task = seen[3].json();
    assert_eq!(get_task["method"], "GetTask", "{get_task}");
    assert_eq!(get_task["params"]["id"], peer::PEER_TASK_ID);

    // -- a peer that answers `SendMessage` with an agent `message`: the report is the reply
    let (status, answered) = world.door(
        "POST",
        "/v1/a2a/send",
        Some(&json!({ "peer": OUTBOUND_MESSAGE, "text": OUTBOUND_TEXT })),
    );
    assert_eq!(status, 200, "{answered}\n{}", world.host.stderr());
    assert_eq!(answered["peer"], OUTBOUND_MESSAGE);
    assert_eq!(answered["text"], peer::PEER_ANSWER, "{answered}");
    assert_eq!(answered["kid"], message_signer.kid(), "{answered}");
    assert!(
        answered.get("task_id").is_none(),
        "a message reply names no task: {answered}"
    );
    let message_seen = message_peer.seen();
    assert_eq!(
        message_seen.len(),
        2,
        "one card fetch then one send: {message_seen:?}"
    );
    assert_eq!(message_seen[1].json()["method"], "SendMessage");

    // Proven red: a card signed by a key the Host does not pin is refused and NOTHING follows.
    let (status, refusal) = world.door(
        "POST",
        "/v1/a2a/send",
        Some(&json!({ "peer": OUTBOUND_FORGED, "text": OUTBOUND_TEXT })),
    );
    assert_eq!(status, 409, "{refusal}");
    assert!(
        refusal.to_string().contains("a2a_card_"),
        "a typed card refusal, not a transport failure: {refusal}"
    );
    let forged_seen = forged_peer.seen();
    assert!(
        forged_seen
            .iter()
            .all(|request| request.method == "GET" && request.path == peer::CARD_PATH),
        "an unverified card must be followed by no SendMessage: {forged_seen:?}"
    );
    assert!(forged_peer.calls().is_empty());

    // -- the verdict rows of both outbound cards, in the same log
    assert_eq!(
        world.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
            [format!("a2a.card.{OUTBOUND_OK}:verified")],
        ),
        2,
        "the card is verified again for the send and for the poll"
    );
    assert_eq!(
        world.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
            [format!("a2a.card.{OUTBOUND_MESSAGE}:verified")],
        ),
        1
    );
    assert_eq!(
        world.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE ?1",
            [format!("a2a.card.{OUTBOUND_FORGED}:card_%")],
        ),
        1
    );
    assert_eq!(
        world.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
            [format!("a2a.card.{OUTBOUND_FORGED}:verified")],
        ),
        0,
        "a forged card must never be journaled as verified"
    );

    // ===== the whole session, one home, one log =============================================
    world.host.stop();
    assert!(
        world.mcp_rows() > mcp_rows_before,
        "the MCP rows are still in the one log"
    );
    assert_eq!(
        world.count(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'task.%:accepted'",
            rusqlite::params![],
        ),
        1,
        "exactly one accepted peer task in the whole session"
    );
    assert!(world.boots() >= boots_at_start + 5);
    let outputs: Vec<String> = [
        "serve.stderr",
        "researcher-bare.stderr",
        "researcher-static.stderr",
        "researcher-oauth.stderr",
        "researcher-oauth.stdout",
        "acp.stderr",
        "acp.stdout",
    ]
    .iter()
    .map(|name| std::fs::read_to_string(world.path(name)).unwrap_or_default())
    .collect();
    let outputs: Vec<&str> = outputs.iter().map(String::as_str).collect();
    assert_no_canaries(
        world.host.dir.as_path(),
        &outputs,
        &[SECRET, TOKEN_PREFIX, STATIC_BEARER, basic.as_str()],
    );
}
