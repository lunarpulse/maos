//! Story 23.9 (S4, journey layer) — the production daemon proves the Butler MCP execution
//! redesign: AC6g (a held OAuth token endpoint does not stop the Slack read; the pass
//! completes on both sources), AC-N6a (Denied), AC-N6c (revoke before return) and the door-pick
//! legs of AC-N7 (one write, never resent) against fixture servers that count requests and
//! handler executions.
//!
//! Everything runs the real `maos` and `maosctl` binaries against loopback fixtures. Waits are
//! bounded waits on observed state (a fixture counter, a journal row, a process exit); nothing
//! here asserts elapsed time. Credentials are synthetic canary strings.
//!
//! AC-N8 is the unchanged rerun of `mcp_oauth_23_1` (this file edits none of it): the named
//! controls are `a_legacy_initialize_403_is_insufficient_scope_only_for_a_real_bearer_challenge`
//! and `a_prior_responses_challenge_never_types_a_later_initialize_403` (E231-P10, E231-P11), and
//! the session-id, 401 well-known and typed-403 controls beside them.

#[path = "support/binaries.rs"]
mod binaries;

use std::path::Path;
use std::time::Duration;

use maos_journey_test::{
    wait_until, BoundedRun, ChallengeStyle, ConformantMcp, Daemon, DaemonHome, McpEra,
    McpRequestCapture, MockMcp, OAuthFixture, ToolFault,
};
use maos_kernel_core::iac::transparency_log::FrameKind;
use rusqlite::OpenFlags;
use serde_json::{json, Value};

const PRM_PATH: &str = "/.well-known/oauth-protected-resource/mcp";
const TOKEN_PREFIX: &str = "CALENDAR-TOKEN-CANARY-23-9-";
const OAUTH_CLIENT_ID: &str = "maos-butler-23-9";
const OAUTH_SECRET: &str = "oauth-client-secret-canary-23-9";
const CALENDAR_BEARER: &str = "calendar-bearer-canary-23-9";
const SLACK_BEARER: &str = "slack-bearer-canary-23-9";
const LINEAR_BEARER: &str = "linear-bearer-canary-23-9";
const PRINCIPAL: &str = "director-ada";

/// The model's proposal the fake Ollama answers (the options the picks index).
const PROPOSAL: &str = r#"{"pattern":"calendar-conflict","confidence":0.86,"evidence":"Board review overlaps Investor call; both are confirmed","options":["linear_note: Create a Linear issue to track the conflict resolution","reminder: Send a Slack reminder to reschedule","snooze: Snooze and revisit later"],"user_preference_drift":0.92}"#;

// ------------------------------------------------------------------------------------ binaries

fn maos() -> String {
    binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"))
}

fn maosctl() -> String {
    binaries::resolve("maosctl", option_env!("CARGO_BIN_EXE_maosctl"))
}

// ------------------------------------------------------------------------------------- fixtures

fn events() -> Value {
    json!([
        {"id": "evt-a", "title": "Board review", "start_min": 540, "end_min": 600, "status": "confirmed"},
        {"id": "evt-b", "title": "Investor call", "start_min": 570, "end_min": 630, "status": "confirmed"},
    ])
}

fn messages() -> Value {
    json!([{"id": "msg-1", "from": "colleague", "urgency": 1, "awaiting_reply": false}])
}

/// A static-bearer Streamable-HTTP server answering `tool` with `result`.
fn static_server(tool: &str, result: Value, bearer: &str) -> ConformantMcp {
    let server = ConformantMcp::start(McpEra::Modern, Some(bearer));
    server.set_tool_result(tool, result);
    server
}

/// A server behind OAuth: a 401 with `resource_metadata`, the protected-resource metadata at its
/// path-inserted well-known URI, and the authorization server `auth` (tokens `prefix<n>`).
fn protect(mcp: &ConformantMcp, auth: &OAuthFixture, prefix: &str) {
    let origin = mcp.url().strip_suffix("/mcp").expect("the fixture path");
    mcp.require_oauth(
        prefix,
        ChallengeStyle::Metadata {
            url: format!("{origin}{PRM_PATH}"),
            scope: None,
        },
    );
    mcp.set_document(
        PRM_PATH,
        "200 OK",
        &json!({"resource": mcp.url(), "authorization_servers": [auth.issuer()], "scopes_supported": []})
            .to_string(),
    );
}

fn oauth_calendar(auth: &OAuthFixture) -> ConformantMcp {
    let mcp = ConformantMcp::start(McpEra::Modern, None);
    protect(&mcp, auth, TOKEN_PREFIX);
    mcp.set_tool_result("list_events", events());
    mcp
}

/// The exact prompt the daemon's model call carries for these two fetched sources.
fn prompt(events: &Value, messages: &Value) -> String {
    let scenario = butler::ScenarioInput {
        calendar: serde_json::from_value(events.clone()).expect("calendar events"),
        comms: serde_json::from_value(messages.clone()).expect("comms messages"),
        preference_alignment: None,
    };
    let assessment = butler::Butler::new().assess(&scenario);
    butler::proposal_prompt(&scenario, &assessment).expect("the proposal prompt")
}

/// The model behind a pass. The daemon's `--live` pass binds the Inference Port and the
/// production Butler pins `anthropic`, whose endpoint no fixture can stand in for; this model is
/// a fake Ollama (`MAOS_OLLAMA_URL`) and a Butler manifest that differs from the repository's
/// in the ONE `provider.complete` line. Its request log is the proof of what the model was
/// asked: the whole prompt, built from what the servers answered.
struct Model {
    ollama: MockMcp,
    manifest: String,
    _dir: tempfile::TempDir,
}

/// `text` without the `[[capabilities.required.mcp.servers]]` blocks of `names`.
fn strip_servers(text: &str, names: &[&str]) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut kept = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        if lines[at].trim() != "[[capabilities.required.mcp.servers]]" {
            kept.push(lines[at]);
            at += 1;
            continue;
        }
        let end = (at + 1..lines.len())
            .find(|&i| lines[i].starts_with('['))
            .unwrap_or(lines.len());
        let named = lines.get(at + 1).is_some_and(|line| {
            names
                .iter()
                .any(|name| line.trim() == format!("name = \"{name}\""))
        });
        if !named {
            kept.extend(&lines[at..end]);
        }
        at = end;
    }
    kept.join("\n")
}

impl Model {
    fn new() -> Self {
        Self::undeclaring(&[])
    }

    /// As [`Self::new`], with the MCP servers `names` left undeclared by the manifest.
    fn undeclaring(names: &[&str]) -> Self {
        let body = json!({
            "model": "llama3.1:8b",
            "message": {"role": "assistant", "content": PROPOSAL},
            "done_reason": "stop",
            "prompt_eval_count": 50,
            "eval_count": 20,
        })
        .to_string();
        let dir = tempfile::tempdir().unwrap();
        let official = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../spirits/butler/manifest.toml"
        ))
        .expect("the Butler manifest");
        let pinned = strip_servers(&official, names).replace(
            r#"provider.complete = ["anthropic.claude-haiku-5-5"]"#,
            r#"provider.complete = ["ollama.llama3.1:8b"]"#,
        );
        assert!(
            pinned.contains(r#"provider.complete = ["ollama.llama3.1:8b"]"#),
            "the provider pin was not found"
        );
        let manifest = dir.path().join("butler-ollama.toml");
        std::fs::write(&manifest, pinned).unwrap();
        Self {
            ollama: MockMcp::from_handler(move |_| body.clone()),
            manifest: manifest.to_string_lossy().into_owned(),
            _dir: dir,
        }
    }

    /// Every prompt the model was asked since the last call.
    fn prompts(&self) -> Vec<String> {
        self.ollama
            .writes()
            .iter()
            .filter_map(|request| {
                request.json()["messages"][0]["content"]
                    .as_str()
                    .map(str::to_owned)
            })
            .collect()
    }
}

// ------------------------------------------------------------------------------- the daemon env

#[derive(Default)]
struct Env(Vec<(String, String)>);

impl Env {
    fn set(mut self, name: &str, value: &str) -> Self {
        self.0.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Declares the loopback fixture at `url` in class `mcp` (`MAOS_OUTBOUND_PRIVATE`, Story
    /// 35.2): the static policy is `strict()`, and a loopback endpoint answers only when declared
    /// or when `MAOS_MCP_<S>_ALLOW_PRIVATE` is set.
    fn declare(self, url: &str) -> Self {
        self.declare_element(maos_journey_test::loopback_declaration(url))
    }

    fn declare_element(mut self, element: String) -> Self {
        match self
            .0
            .iter_mut()
            .find(|(name, _)| name == "MAOS_OUTBOUND_PRIVATE")
        {
            Some((_, value)) => {
                value.push(',');
                value.push_str(&element);
            }
            None => self.0.push(("MAOS_OUTBOUND_PRIVATE".to_owned(), element)),
        }
        self
    }

    /// A static-bearer server: its URI and bearer (the loopback fixture is declared).
    fn static_server(self, stem: &str, url: &str, bearer: &str) -> Self {
        self.declare(url)
            .set(&format!("MAOS_MCP_{stem}_URI"), url)
            .set(&format!("MAOS_MCP_{stem}_BEARER"), bearer)
    }

    /// An OAuth server of 23.1 (`MAOS_MCP_<S>_OAUTH_*`).
    fn oauth_server(self, stem: &str, url: &str, issuer: &str) -> Self {
        self.declare(url)
            .declare(issuer)
            .set(&format!("MAOS_MCP_{stem}_URI"), url)
            .set(&format!("MAOS_MCP_{stem}_OAUTH_ISSUER"), issuer)
            .set(&format!("MAOS_MCP_{stem}_OAUTH_CLIENT_ID"), OAUTH_CLIENT_ID)
            .set(
                &format!("MAOS_MCP_{stem}_OAUTH_CLIENT_SECRET"),
                OAUTH_SECRET,
            )
    }

    /// The fake Ollama of `model`.
    fn model(self, model: &Model) -> Self {
        self.declare_element(maos_journey_test::loopback_declaration_in(
            "provider",
            model.ollama.url(),
        ))
        .set("MAOS_OLLAMA_URL", model.ollama.url())
    }
}

fn init(home: &DaemonHome) {
    let init = home.run(&maos(), &["init"], &[], 60, "maos init");
    assert_eq!(init.code, Some(0), "maos init: {}", init.stderr);
}

fn run_once(home: &DaemonHome, manifest: &str, env: &Env) -> Daemon {
    home.spawn(&maos(), &["run", manifest, "--live", "--once"], &env.0)
}

// -------------------------------------------------------------------------- the daemon's journal

const HALT: i64 = FrameKind::EpistemicHalt as i64;
const MCP: i64 = FrameKind::McpInvocation as i64;
const CAPABILITY: i64 = FrameKind::CapabilityInvocation as i64;
const GOVERNANCE: i64 = FrameKind::GovernanceEvent as i64;

#[derive(Debug, Clone)]
struct Row {
    kind: i64,
    intent: String,
    correlation: Option<String>,
    payload: Vec<u8>,
    token: Option<Vec<u8>>,
}

impl Row {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.payload).into_owned()
    }

    /// The token id the row names, as `maosctl revoke-token` takes it (32 lowercase hex).
    fn token_id(&self) -> Option<String> {
        let token = self.token.as_ref()?;
        Some(token.iter().take(16).map(|b| format!("{b:02x}")).collect())
    }

    fn is_mint_for(&self, server: &str, tool: &str) -> bool {
        self.kind == CAPABILITY
            && self.intent.starts_with("cap.issue.")
            && self.text().contains("McpCall")
            && self.text().contains(&format!("\"server\":\"{server}\""))
            && self.text().contains(&format!("\"tool\":\"{tool}\""))
    }
}

/// The journal's rows in insertion order. A read-only handle: usable while the daemon runs.
fn rows(home: &DaemonHome) -> Result<Vec<Row>, String> {
    let path = home.journal_path();
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let conn = rusqlite::Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    conn.busy_timeout(Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    let mut statement = conn
        .prepare(
            "SELECT kind, intent, correlation_id, payload_redacted, capability_token \
             FROM transparency_log ORDER BY rowid",
        )
        .map_err(|e| e.to_string())?;
    let mapped = statement
        .query_map([], |row| {
            Ok(Row {
                kind: row.get(0)?,
                intent: row.get(1)?,
                correlation: row.get(2)?,
                payload: row.get(3)?,
                token: row.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    mapped
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

/// The final journal of an exited daemon (reopened; an error is a failure).
fn journal(home: &DaemonHome) -> Vec<Row> {
    rows(home).expect("reopen the daemon journal")
}

fn mcp_rows<'a>(rows: &'a [Row], prefix: &str) -> Vec<&'a Row> {
    rows.iter()
        .filter(|row| row.kind == MCP && row.intent.starts_with(prefix))
        .collect()
}

fn mints_of(rows: &[Row], server: &str, tool: &str) -> usize {
    rows.iter()
        .filter(|row| row.is_mint_for(server, tool))
        .count()
}

fn events_of(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

// ------------------------------------------------------------------------------ canary scanning

/// No canary in the daemon's stdout, stderr, any file under its home or any journal row.
fn assert_no_credential(home: &DaemonHome, daemon: &Daemon, rows: &[Row], canaries: &[String]) {
    fn walk(path: &Path, canaries: &[String]) {
        for entry in std::fs::read_dir(path).expect("read the home") {
            let entry = entry.expect("home entry");
            let kind = entry.file_type().expect("file type");
            if kind.is_dir() {
                walk(&entry.path(), canaries);
            } else if kind.is_file() {
                let bytes = std::fs::read(entry.path()).expect("read a persisted file");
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
    for canary in canaries {
        assert!(
            !daemon.stdout().contains(canary.as_str()),
            "a credential reached stdout"
        );
        assert!(
            !daemon.stderr().contains(canary.as_str()),
            "a credential reached stderr"
        );
        for row in rows {
            assert!(
                !format!("{row:?}").contains(canary.as_str())
                    && !row.text().contains(canary.as_str()),
                "a credential reached a journal row: {}",
                row.intent
            );
        }
    }
    walk(home.path(), canaries);
}

/// The synthetic credentials of a run: every bearer, the secret, the token prefix and the
/// `Authorization: Basic` value the daemon sent to the token endpoint, if it sent one.
fn canaries(auth: Option<&OAuthFixture>) -> Vec<String> {
    let mut all: Vec<String> = [
        TOKEN_PREFIX,
        LINEAR_TOKEN_PREFIX,
        OAUTH_SECRET,
        CALENDAR_BEARER,
        SLACK_BEARER,
        LINEAR_BEARER,
    ]
    .map(str::to_owned)
    .into();
    if let Some(auth) = auth {
        for request in auth.token_requests() {
            if let Some(basic) = request
                .header("authorization")
                .and_then(|value| value.strip_prefix("Basic "))
            {
                all.push(basic.to_owned());
            }
        }
    }
    all
}

fn tool_calls<'a>(requests: &'a [McpRequestCapture], tool: &str) -> Vec<&'a McpRequestCapture> {
    requests
        .iter()
        .filter(|request| {
            let body = request.json();
            body["method"] == "tools/call" && body["params"]["name"] == tool
        })
        .collect()
}

fn methods(requests: &[McpRequestCapture]) -> Vec<String> {
    requests
        .iter()
        .filter(|request| request.method == "POST")
        .map(|request| {
            request.json()["method"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn notification(stdout: &str) -> Option<Value> {
    events_of(stdout)
        .into_iter()
        .find(|event| event["event"] == "butler_notification")
        .map(|event| event["notification"].clone())
}

// ======================================================================================== AC6g

/// What a finished AC6g pass left behind.
struct Ac6g {
    daemon: Daemon,
    status: std::process::ExitStatus,
    home: DaemonHome,
    auth: OAuthFixture,
}

/// AC6g with an OAuth Calendar and a static-bearer Slack. (1) the Calendar side records the
/// daemon's token request and holds it; (2) while it is held, Slack's governed `tools/call` is
/// answered; (3) the token is released only after the test observed that answer; the pass then
/// ends (the caller says how, by its model); (5) the reopened journal holds one args-only row
/// per call and no credential canary appears on any surface. `model: None` runs the
/// repository's own manifest.
fn held_oauth_pass(model: Option<&Model>) -> (Ac6g, ConformantMcp, ConformantMcp) {
    let auth = OAuthFixture::start(TOKEN_PREFIX);
    let calendar = oauth_calendar(&auth);
    let slack = static_server("list_messages", messages(), SLACK_BEARER);
    let mut env = Env::default()
        .oauth_server("CALENDAR", calendar.url(), auth.issuer())
        .static_server("SLACK", slack.url(), SLACK_BEARER);
    let manifest = match model {
        Some(model) => {
            env = env.model(model);
            model.manifest.as_str()
        }
        None => "spirits/butler/manifest.toml",
    };
    let home = DaemonHome::new();

    // The fixtures listen before the daemon starts: Slack is ready before the held exchange's
    // 5 s cap can begin.
    auth.hold_token_endpoint();
    let mut daemon = run_once(&home, manifest, &env);

    // (1) the Calendar side records the daemon's token request and holds it.
    auth.wait_token_requests(1);
    assert_eq!(
        calendar.tool_counts("list_events").handled,
        0,
        "the Calendar tool was served before its token was released"
    );

    // (2) while the token is held, Slack's governed tools/call is answered.
    assert!(
        slack.wait_tool_counts("list_messages", 3, |c| c.answered >= 1),
        "Slack did not answer while the Calendar token request was held; stderr:\n{}",
        daemon.stderr()
    );
    assert_eq!(calendar.tool_counts("list_events").handled, 0);
    assert_eq!(auth.token_requests().len(), 1, "one held token request");

    // (3) the release is causal: after Slack's answered tools/call.
    auth.release_token_endpoint();
    let status = daemon.wait_exit(90, "ac6g oauth pass");

    // The pass used both: each server's handler ran once, Slack was served BEFORE Calendar's
    // authorized call (the reads overlapped), and one token request was ever made.
    assert_eq!(calendar.tool_counts("list_events").handled, 1);
    assert_eq!(slack.tool_counts("list_messages").handled, 1);
    let slack_requests = slack.requests();
    let slack_call = tool_calls(&slack_requests, "list_messages")[0].sequence;
    let calendar_requests = calendar.requests();
    let authorized = tool_calls(&calendar_requests, "list_events")
        .into_iter()
        .find(|request| {
            request
                .header("authorization")
                .is_some_and(|value| value.starts_with(&format!("Bearer {TOKEN_PREFIX}")))
        })
        .expect("an authorized Calendar tools/call");
    assert!(
        slack_call < authorized.sequence,
        "Slack was served after Calendar: the reads did not overlap"
    );
    assert_eq!(auth.token_requests().len(), 1);

    // (5) the reopened journal: one args-only row per call, and no credential anywhere.
    let rows = journal(&home);
    let delivered: Vec<&Row> = rows.iter().filter(|row| row.kind == MCP).collect();
    assert_eq!(delivered.len(), 2, "one row per call: {delivered:?}");
    for (intent, source) in [
        ("mcp:calendar/list_events", "Board review"),
        ("mcp:slack/list_messages", "colleague"),
    ] {
        let row = mcp_rows(&rows, intent);
        assert_eq!(row.len(), 1, "{intent}");
        assert_eq!(row[0].payload, b"{}", "{intent}: args only");
        assert!(
            !row[0].text().contains(source),
            "{intent}: a response entered the row"
        );
    }
    assert_eq!(mints_of(&rows, "calendar", "list_events"), 1);
    assert_eq!(mints_of(&rows, "slack", "list_messages"), 1);
    assert_no_credential(&home, &daemon, &rows, &canaries(Some(&auth)));
    (
        Ac6g {
            daemon,
            status,
            home,
            auth,
        },
        calendar,
        slack,
    )
}

/// AC6g, the pass COMPLETES on both sources. The model's one request carries exactly the
/// prompt built from what Calendar (behind OAuth) and Slack (static bearer) answered, and its
/// proposal is the notification the pass publishes.
#[test]
fn ac6g_held_oauth_calendar_does_not_stop_the_static_slack_read_and_the_pass_uses_both() {
    let model = Model::new();
    let (run, _calendar, _slack) = held_oauth_pass(Some(&model));
    let stderr = run.daemon.stderr();
    assert!(run.status.success(), "the pass failed: {stderr}");
    assert_eq!(
        model.prompts(),
        [prompt(&events(), &messages())],
        "the model was not asked over both sources"
    );
    let stdout = run.daemon.stdout();
    let note = notification(&stdout)
        .unwrap_or_else(|| panic!("no butler_notification; stdout:\n{stdout}\nstderr:\n{stderr}"));
    assert_eq!(note["pattern"], "calendar-conflict");
    let summary = note["conflict_summary"].as_str().unwrap_or_default();
    assert!(
        summary.contains("evt-a") && summary.contains("evt-b"),
        "{summary}"
    );
    drop(run.auth);
    drop(run.home);
}

/// AC6g with the repository's own `spirits/butler/manifest.toml` (the plan's literal command).
/// The held-token overlap, the two delivered args-only rows and the canary scan are the same;
/// the pass ends at the model, which no fixture can stand in for (the manifest pins
/// `anthropic`): the typed refusal AFTER both reads, never an MCP failure.
#[test]
fn ac6g_the_repository_manifest_overlaps_the_reads_and_reaches_the_model_after_both() {
    let (run, _calendar, _slack) = held_oauth_pass(None);
    let stderr = run.daemon.stderr();
    assert!(!run.status.success(), "{stderr}");
    assert!(
        stderr.contains("inference failed: provider unconfigured"),
        "the pass did not reach the model: {stderr}"
    );
    assert!(
        !stderr.contains("MCP fetch failed"),
        "a read failed: {stderr}"
    );
}

/// AC6g, both transports static. Calendar's `tools/call` is held AFTER its handler ran; Slack's
/// answered `tools/call` is observed while it is held; only then is Calendar released; the pass
/// completes on both sources.
#[test]
fn ac6g_static_calendar_held_after_its_handler_still_overlaps_the_static_slack_read() {
    let calendar = static_server("list_events", events(), CALENDAR_BEARER);
    let slack = static_server("list_messages", messages(), SLACK_BEARER);
    calendar.hold_tool_response("list_events");
    let model = Model::new();
    // The static allowance (`MAOS_MCP_<S>_ALLOW_PRIVATE=1`) is an accepted setting.
    let env = Env::default()
        .static_server("CALENDAR", calendar.url(), CALENDAR_BEARER)
        .static_server("SLACK", slack.url(), SLACK_BEARER)
        .set("MAOS_MCP_CALENDAR_ALLOW_PRIVATE", "1")
        .set("MAOS_MCP_SLACK_ALLOW_PRIVATE", "1")
        .model(&model);
    let home = DaemonHome::new();
    let mut daemon = run_once(&home, &model.manifest, &env);

    assert!(
        calendar.wait_tool_counts("list_events", 30, |c| c.handled >= 1),
        "the Calendar call never arrived; stderr:\n{}",
        daemon.stderr()
    );
    assert!(
        slack.wait_tool_counts("list_messages", 3, |c| c.answered >= 1),
        "Slack did not answer while the Calendar answer was held; stderr:\n{}",
        daemon.stderr()
    );
    assert_eq!(
        calendar.tool_counts("list_events").answered,
        0,
        "the Calendar answer was not held"
    );
    calendar.release_tool_response();
    let status = daemon.wait_exit(90, "ac6g static pass");
    let stderr = daemon.stderr();
    assert!(status.success(), "the pass failed: {stderr}");

    assert_eq!(calendar.tool_counts("list_events").answered, 1);
    assert_eq!(model.prompts(), [prompt(&events(), &messages())]);
    let stdout = daemon.stdout();
    assert!(
        notification(&stdout).is_some_and(|note| note["pattern"] == "calendar-conflict"),
        "the pass did not complete on both sources; stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let rows = journal(&home);
    assert_eq!(rows.iter().filter(|row| row.kind == MCP).count(), 2);
    for intent in ["mcp:calendar/list_events", "mcp:slack/list_messages"] {
        let row = mcp_rows(&rows, intent);
        assert_eq!(row.len(), 1, "{intent}");
        assert_eq!(row[0].payload, b"{}", "{intent}: args only");
    }
    assert_no_credential(&home, &daemon, &rows, &canaries(None));
}

// ======================================================================= static server policy

/// D-23-9-22 A: a refused static configuration fails the BOOT naming the setting (never a
/// value), before any request and with no credential on any surface.
fn refused_boot(slack_env: &[(&str, &str)], url: Option<&str>) -> (String, ConformantMcp) {
    let slack = static_server("list_messages", messages(), SLACK_BEARER);
    // An explicit `url` is the refused one: it is set, never declared (a declaration of a
    // non-loopback `http` endpoint is itself refused).
    let mut env = match url {
        Some(url) => Env::default()
            .set("MAOS_MCP_SLACK_URI", url)
            .set("MAOS_MCP_SLACK_BEARER", SLACK_BEARER),
        None => Env::default().static_server("SLACK", slack.url(), SLACK_BEARER),
    };
    for (name, value) in slack_env {
        env = env.set(name, value);
    }
    let home = DaemonHome::new();
    let model = Model::new();
    let mut daemon = run_once(&home, &model.manifest, &env.model(&model));
    let status = daemon.wait_exit(60, "refused static boot");
    let stderr = daemon.stderr();
    assert!(
        !status.success(),
        "the boot accepted a refused policy: {stderr}"
    );
    assert!(
        !stderr.contains(SLACK_BEARER) && !daemon.stdout().contains(SLACK_BEARER),
        "a credential reached the boot refusal"
    );
    (stderr, slack)
}

#[test]
fn an_invalid_static_allowance_fails_the_boot_naming_the_setting() {
    let (stderr, slack) = refused_boot(&[("MAOS_MCP_SLACK_ALLOW_PRIVATE", "maybe")], None);
    assert!(
        stderr.contains("mcp_static_allow_private_invalid")
            && stderr.contains("MAOS_MCP_SLACK_ALLOW_PRIVATE"),
        "{stderr}"
    );
    assert!(!stderr.contains("maybe"), "the value was echoed: {stderr}");
    assert!(slack.requests().is_empty());
}

#[test]
fn a_non_loopback_cleartext_static_uri_fails_the_boot_naming_the_setting() {
    // A private literal is admitted by the allowance; plain `http` to it never is.
    let (stderr, slack) = refused_boot(
        &[("MAOS_MCP_SLACK_ALLOW_PRIVATE", "1")],
        Some("http://10.0.0.7:9/mcp"),
    );
    assert!(
        stderr.contains("mcp_static_uri_refused") && stderr.contains("MAOS_MCP_SLACK_URI"),
        "{stderr}"
    );
    assert!(!stderr.contains("10.0.0.7"), "the URI was echoed: {stderr}");
    assert!(slack.requests().is_empty());
}

// ======================================================================================= AC-N6a

/// AC-N6a Denied: a manifest that declares no MCP scope. The capability is refused before any
/// request: zero requests at either fixture and zero capability-mint rows, with the typed
/// refusal journaled. An existing capability control, not tied to the liveness plant.
#[test]
fn n6a_a_denied_capability_sends_zero_requests_and_mints_zero_rows() {
    let calendar = static_server("list_events", events(), CALENDAR_BEARER);
    let slack = static_server("list_messages", messages(), SLACK_BEARER);
    let work = tempfile::tempdir().unwrap();
    let original = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spirits/butler/manifest.toml"
    ))
    .expect("the Butler manifest");
    // Drop every `[[capabilities.required.mcp.servers]]` declaration (as `jb6` does).
    let stripped = strip_servers(&original, &["calendar", "slack", "linear", "figma"]);
    assert!(!stripped.contains("capabilities.required.mcp.servers"));
    let manifest = work.path().join("butler-denied.toml");
    std::fs::write(&manifest, stripped).unwrap();
    let env = Env::default()
        .static_server("CALENDAR", calendar.url(), CALENDAR_BEARER)
        .static_server("SLACK", slack.url(), SLACK_BEARER);
    let home = DaemonHome::new();
    let mut daemon = home.spawn(
        &maos(),
        &["run", manifest.to_str().unwrap(), "--live", "--once"],
        &env.0,
    );
    daemon.wait_exit(90, "denied pass");
    let stderr = daemon.stderr();

    assert!(
        calendar.requests().is_empty() && slack.requests().is_empty(),
        "a denied capability still reached a server"
    );
    let rows = journal(&home);
    assert_eq!(
        rows.iter()
            .filter(|row| row.is_mint_for("calendar", "list_events")
                || row.is_mint_for("slack", "list_messages"))
            .count(),
        0,
        "a denied capability minted: {rows:?}"
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.kind == CAPABILITY
                && row.intent.starts_with("cap.issue.")
                && row.text().contains("McpCall"))
            .count(),
        0,
        "no MCP mint row exists at all"
    );
    assert_eq!(
        rows.iter().filter(|row| row.kind == MCP).count(),
        0,
        "no MCP delivery row exists"
    );
    assert!(
        rows.iter().any(|row| row.kind == GOVERNANCE
            && row.text().contains("capability-denied")
            && row.text().contains("\"op\":\"mcp.call\"")),
        "the typed refusal receipt is missing; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("token issuance failed for MCP call"),
        "{stderr}"
    );
}

// ======================================================================================= AC-N6c

/// The `maosctl revoke-token` of the token the daemon minted for `(server, tool)`: found in the
/// journal by its mint row (the audit writer drains it asynchronously, so a bounded wait).
fn revoke_minted(home: &DaemonHome, server: &str, tool: &str) {
    let mut found: Option<String> = None;
    assert!(
        wait_until(30, "the mint row of the held call", || {
            found = rows(home).ok().and_then(|rows| {
                rows.iter()
                    .find(|row| row.is_mint_for(server, tool))
                    .and_then(Row::token_id)
            });
            found.is_some()
        }),
        "no mint row for {server}/{tool}"
    );
    let token = found.unwrap();
    let revoked = home.run(
        &maosctl(),
        &["revoke-token", &token],
        &[],
        60,
        "maosctl revoke-token",
    );
    assert_eq!(
        revoked.code,
        Some(0),
        "revoke-token: {} {}",
        revoked.stdout,
        revoked.stderr
    );
}

/// AC-N6c, read class. Calendar's response is held after its handler ran; the token minted
/// for the read is revoked; the response is released. The read is Unauthorized (the post-return
/// recheck), not delivered to the pass: no conflict, so no notification.
#[test]
fn n6c_a_read_revoked_before_it_returns_is_unauthorized_and_undelivered() {
    let calendar = static_server("list_events", events(), CALENDAR_BEARER);
    let slack = static_server("list_messages", messages(), SLACK_BEARER);
    calendar.hold_tool_response("list_events");
    let model = Model::new();
    let env = Env::default()
        .static_server("CALENDAR", calendar.url(), CALENDAR_BEARER)
        .static_server("SLACK", slack.url(), SLACK_BEARER)
        .model(&model);
    let home = DaemonHome::new();
    init(&home);
    let mut daemon = run_once(&home, &model.manifest, &env);

    assert!(
        calendar.wait_tool_counts("list_events", 30, |c| c.handled >= 1),
        "the Calendar call never arrived; stderr:\n{}",
        daemon.stderr()
    );
    revoke_minted(&home, "calendar", "list_events");
    calendar.release_tool_response();
    let status = daemon.wait_exit(90, "n6c read pass");
    let stderr = daemon.stderr();
    assert!(status.success(), "the pass failed: {stderr}");

    assert!(
        stderr.contains("calendar MCP fetch failed: unauthorized MCP call"),
        "the revoked read is not Unauthorized: {stderr}"
    );
    assert!(
        !stderr.contains("token issuance failed"),
        "this is a recheck failure, not a mint refusal: {stderr}"
    );
    assert!(
        notification(&daemon.stdout()).is_none(),
        "the revoked read's events were delivered to the pass"
    );
    // Without the Calendar's events the model is asked over Slack alone.
    assert_eq!(model.prompts(), [prompt(&json!([]), &messages())]);
    let rows = journal(&home);
    assert_eq!(mints_of(&rows, "calendar", "list_events"), 1, "one mint");
    // Slack was not revoked: its read is delivered.
    assert_eq!(mcp_rows(&rows, "mcp:slack/list_messages").len(), 1);
    assert_no_credential(&home, &daemon, &rows, &canaries(None));
}

/// How a pick world's Linear server is configured.
#[derive(Clone, Copy)]
struct Spec {
    era: McpEra,
    /// Linear behind OAuth (the cold modern sequence) instead of a static bearer.
    oauth: bool,
    /// The manifest does not declare Linear: its capability is Denied.
    undeclared: bool,
}

impl Spec {
    fn era(era: McpEra) -> Self {
        Self {
            era,
            oauth: false,
            undeclared: false,
        }
    }
}

/// A daemon with a pending notification: Calendar, Slack and Linear servers, a bound principal,
/// the fake model, a door. The idle pass has published when its halt row is journaled (the
/// notification is stored in the same publication, before the scalar write).
struct PickWorld {
    home: DaemonHome,
    daemon: Daemon,
    calendar: ConformantMcp,
    slack: ConformantMcp,
    linear: ConformantMcp,
    auth: Option<OAuthFixture>,
    _model: Model,
}

const LINEAR_TOKEN_PREFIX: &str = "LINEAR-TOKEN-CANARY-23-9-";

fn pick_world(era: McpEra, configure: impl FnOnce(&ConformantMcp)) -> PickWorld {
    pick_world_with(Spec::era(era), configure)
}

fn pick_world_with(spec: Spec, configure: impl FnOnce(&ConformantMcp)) -> PickWorld {
    let calendar = static_server("list_events", events(), CALENDAR_BEARER);
    let slack = static_server("list_messages", messages(), SLACK_BEARER);
    let auth = spec.oauth.then(|| OAuthFixture::start(LINEAR_TOKEN_PREFIX));
    let linear = ConformantMcp::start(spec.era, (!spec.oauth).then_some(LINEAR_BEARER));
    if let Some(auth) = &auth {
        protect(&linear, auth, LINEAR_TOKEN_PREFIX);
    }
    linear.set_tool_result(
        "create_issue",
        json!({"identifier": "LIN-239", "content": [{"type": "text", "text": "created"}]}),
    );
    configure(&linear);
    let model = Model::undeclaring(if spec.undeclared { &["linear"] } else { &[] });
    let mut env = Env::default()
        .static_server("CALENDAR", calendar.url(), CALENDAR_BEARER)
        .static_server("SLACK", slack.url(), SLACK_BEARER)
        .set("MAOS_BUTLER_PRINCIPAL", PRINCIPAL)
        .set("MAOS_IDLE_FAST", "1")
        .set("MAOS_NOTIFY_DISABLE", "1")
        .model(&model);
    env = match &auth {
        Some(auth) => env.oauth_server("LINEAR", linear.url(), auth.issuer()),
        None => env.static_server("LINEAR", linear.url(), LINEAR_BEARER),
    };
    let home = DaemonHome::new();
    init(&home);
    let mut daemon = home.spawn(&maos(), &["run", &model.manifest, "--live"], &env.0);
    let published = wait_until(60, "the idle pass publishes", || {
        assert!(
            !daemon.has_exited(),
            "the daemon exited before its pass published; stderr:\n{}",
            daemon.stderr()
        );
        rows(&home).is_ok_and(|rows| rows.iter().any(|row| row.kind == HALT))
    });
    assert!(
        published,
        "the pass never published; stderr:\n{}",
        daemon.stderr()
    );
    assert_eq!(
        model.prompts(),
        [prompt(&events(), &messages())],
        "the pending notification is not the one over both sources"
    );
    PickWorld {
        home,
        daemon,
        calendar,
        slack,
        linear,
        auth,
        _model: model,
    }
}

impl PickWorld {
    /// `maosctl spirit pick butler <n>`: the Director's pick through the daemon's door.
    fn pick(&self, n: u32) -> BoundedRun {
        self.home.run(
            &maosctl(),
            &[
                "spirit",
                "pick",
                "butler",
                &n.to_string(),
                "--work-mode",
                "focus",
            ],
            &[],
            90,
            "maosctl spirit pick",
        )
    }

    /// Stops the daemon (a drained exit) and returns its final journal.
    fn finish(&mut self) -> Vec<Row> {
        self.daemon.terminate(60, "terminate the pick daemon");
        journal(&self.home)
    }
}

/// AC-N6c, write class. Linear's `create_issue` response is held after its handler ran; the
/// token minted for the write is revoked; the response is released. The write class is
/// unknown, not written: the reply is `pick_outcome_unknown`, the intent row exists (and was
/// journaled BEFORE the held response, observed while it was held), and the handler ran once.
#[test]
fn n6c_a_write_revoked_before_it_returns_is_unknown_with_its_intent_row() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.hold_tool_response("create_issue")
    });
    let pick = std::thread::scope(|scope| {
        let waiter = scope.spawn(|| world.pick(1));
        assert!(
            world
                .linear
                .wait_tool_counts("create_issue", 30, |c| c.handled >= 1),
            "the Linear write never arrived"
        );
        // Held after the handler ran: the intent row is already durable, no outcome row yet.
        let held = rows(&world.home).expect("journal while held");
        let during = mcp_rows(&held, "mcp:linear/create_issue");
        assert_eq!(
            during
                .iter()
                .map(|row| row.intent.as_str())
                .collect::<Vec<_>>(),
            ["mcp:linear/create_issue#intent"],
            "the intent row must precede the send and nothing may close it yet"
        );
        revoke_minted(&world.home, "linear", "create_issue");
        world.linear.release_tool_response();
        waiter.join().expect("the pick returns")
    });
    assert_eq!(pick.code, Some(1), "{}{}", pick.stdout, pick.stderr);
    assert!(
        pick.stderr.contains("pick_outcome_unknown")
            && pick.stderr.contains("remote_outcome_unknown"),
        "{}",
        pick.stderr
    );
    assert!(
        !pick.stdout.contains("written"),
        "a revoked write was reported written"
    );
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!((counts.complete, counts.handled), (1, 1), "{counts:?}");
    let rows = world.finish();
    let linear = mcp_rows(&rows, "mcp:linear/create_issue");
    assert_eq!(
        linear
            .iter()
            .map(|row| row.intent.as_str())
            .collect::<Vec<_>>(),
        [
            "mcp:linear/create_issue#intent",
            "mcp:linear/create_issue#unknown"
        ]
    );
    assert_eq!(linear[0].correlation, linear[1].correlation);
    assert_eq!(linear[0].correlation.as_deref().map(str::len), Some(26));
}

// ======================================================================================= AC-N7

fn linear_intents(rows: &[Row]) -> Vec<String> {
    mcp_rows(rows, "mcp:linear/create_issue")
        .iter()
        .map(|row| row.intent.clone())
        .collect()
}

/// The shape every unresolved write shares: a `pick_outcome_unknown` reply, the intent row then
/// its `#unknown` row under one `call_id`, a decision that is consumed (a second pick finds
/// nothing and sends nothing), and no Linear request beyond the one.
fn assert_unknown_once(world: &mut PickWorld, pick: &BoundedRun) {
    assert_eq!(pick.code, Some(1), "{}{}", pick.stdout, pick.stderr);
    assert!(
        pick.stderr.contains("pick_outcome_unknown")
            && pick.stderr.contains("remote_outcome_unknown:recorded"),
        "{}",
        pick.stderr
    );
    assert!(
        !pick.stdout.contains("\"effect\":\"written\""),
        "{}",
        pick.stdout
    );
    let again = world.pick(1);
    assert_eq!(again.code, Some(1), "{}{}", again.stdout, again.stderr);
    assert!(
        again.stderr.contains("no_pending_notification"),
        "the decision was not consumed: {}",
        again.stderr
    );
    let rows = world.finish();
    let linear = mcp_rows(&rows, "mcp:linear/create_issue");
    assert_eq!(
        linear_intents(&rows),
        [
            "mcp:linear/create_issue#intent",
            "mcp:linear/create_issue#unknown"
        ]
    );
    assert_eq!(linear[0].correlation, linear[1].correlation);
    assert_eq!(linear[0].correlation.as_deref().map(str::len), Some(26));
    let args: Value = serde_json::from_slice(&linear[0].payload).expect("args-only payload");
    assert!(
        args["title"]
            .as_str()
            .is_some_and(|title| title.contains("evt-a") && title.contains("evt-b")),
        "{args}"
    );
    assert_eq!(
        linear[0].payload, linear[1].payload,
        "both rows are the one call's args"
    );
    for canary in canaries(world.auth.as_ref()) {
        assert!(
            !pick.stdout.contains(&canary) && !pick.stderr.contains(&canary),
            "a credential reached the door reply"
        );
    }
    assert_no_credential(
        &world.home,
        &world.daemon,
        &rows,
        &canaries(world.auth.as_ref()),
    );
}

/// The answered write: one `create_issue`-bodied request, one handler execution, the intent row
/// before its success row under one `call_id`, the probe before the write, no credential.
#[test]
fn n7_an_answered_write_is_sent_once_and_recorded_intent_then_success() {
    let mut world = pick_world(McpEra::Modern, |_| {});
    let pick = world.pick(1);
    assert_eq!(pick.code, Some(0), "{}{}", pick.stdout, pick.stderr);
    let reply: Value = serde_json::from_str(pick.stdout.trim()).expect("the door's JSON body");
    assert_eq!(reply["action"], "linear_note");
    assert_eq!(reply["effect"], "written");
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!(
        (
            counts.started,
            counts.complete,
            counts.handled,
            counts.answered
        ),
        (1, 1, 1, 1)
    );
    let requests = world.linear.requests();
    let write = tool_calls(&requests, "create_issue")[0].sequence;
    assert!(
        requests
            .iter()
            .any(|request| request.json()["method"] == "tools/list" && request.sequence < write),
        "the probe did not precede the write"
    );
    assert_eq!(
        methods(&requests).last().map(String::as_str),
        Some("tools/call")
    );
    // The second pick finds the consumed notification.
    let again = world.pick(1);
    assert!(
        again.stderr.contains("no_pending_notification"),
        "{}",
        again.stderr
    );
    let rows = world.finish();
    let linear = mcp_rows(&rows, "mcp:linear/create_issue");
    assert_eq!(
        linear_intents(&rows),
        ["mcp:linear/create_issue#intent", "mcp:linear/create_issue"]
    );
    assert_eq!(linear[0].correlation, linear[1].correlation);
    assert_eq!(linear[0].payload, linear[1].payload);
    assert_eq!(
        mints_of(&rows, "linear", "create_issue"),
        1,
        "one mint for the one write"
    );
    assert_no_credential(&world.home, &world.daemon, &rows, &canaries(None));
}

/// A cold LEGACY server: probe, handshake, then the one mutating POST. Nothing follows it.
#[test]
fn n7_a_cold_legacy_write_handshakes_then_sends_exactly_once() {
    let mut world = pick_world(McpEra::Legacy, |_| {});
    let pick = world.pick(1);
    assert_eq!(pick.code, Some(0), "{}{}", pick.stdout, pick.stderr);
    let requests = world.linear.requests();
    assert_eq!(
        methods(&requests),
        [
            "tools/list",
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call"
        ]
    );
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!((counts.complete, counts.handled), (1, 1));
    let rows = world.finish();
    assert_eq!(
        linear_intents(&rows),
        ["mcp:linear/create_issue#intent", "mcp:linear/create_issue"]
    );
}

/// R1, on an era-mixed server: the probe is served modern, then the call is answered a
/// non-reserved 400. The old client would `initialize` and resend the body; the write is never
/// resent: one request, no handshake, the answer is unknown (post-marker 4xx).
#[test]
fn n7_a_400_after_a_served_probe_neither_handshakes_nor_resends() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_fault(
            "create_issue",
            Some(ToolFault::Status(
                "400 Bad Request",
                r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Bad Request"}}"#
                    .to_owned(),
            )),
        )
    });
    let pick = world.pick(1);
    let requests = world.linear.requests();
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!(
        (counts.started, counts.complete, counts.handled),
        (1, 1, 0),
        "one create_issue-bodied request, no handler execution"
    );
    assert!(
        methods(&requests)
            .iter()
            .any(|method| method == "tools/list"),
        "the probe must have been served (R1 reached): {:?}",
        methods(&requests)
    );
    assert!(
        methods(&requests)
            .iter()
            .all(|method| method != "initialize"),
        "the 400 started a handshake and a resend: {:?}",
        methods(&requests)
    );
    assert_eq!(
        methods(&requests).last().map(String::as_str),
        Some("tools/call")
    );
    assert_unknown_once(&mut world, &pick);
}

/// R3, on a legacy server whose session expires between the handshake and the call: the 404 is
/// unknown; no second `initialize`, no resend.
#[test]
fn n7_an_expired_session_at_the_write_neither_reinitializes_nor_resends() {
    let mut world = pick_world(McpEra::Legacy, |linear| linear.set_sessions_expire(true));
    let pick = world.pick(1);
    let requests = world.linear.requests();
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!((counts.complete, counts.handled), (1, 0), "{counts:?}");
    assert_eq!(
        methods(&requests)
            .iter()
            .filter(|method| *method == "initialize")
            .count(),
        1,
        "a second handshake followed the 404: {:?}",
        methods(&requests)
    );
    assert_eq!(
        methods(&requests).last().map(String::as_str),
        Some("tools/call")
    );
    assert_unknown_once(&mut world, &pick);
}

/// Header failure: the server reads the call's headers and drops the connection before the body.
/// The marker was set, no complete request exists: at most one body (here none), no handler
/// execution, never resent, unknown.
#[test]
fn n7_a_header_failure_leaves_no_handler_execution_and_no_second_request() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_fault("create_issue", Some(ToolFault::HeaderFailure))
    });
    let pick = world.pick(1);
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!(
        (counts.started, counts.complete, counts.handled),
        (1, 0, 0),
        "{counts:?}"
    );
    assert_unknown_once(&mut world, &pick);
    assert_eq!(
        world.linear.tool_counts("create_issue").started,
        1,
        "resent"
    );
}

/// Partial body: half the body arrives, then the connection drops. No complete request, no
/// handler execution, never resent, unknown.
#[test]
fn n7_a_partial_body_leaves_no_handler_execution_and_no_second_request() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_fault("create_issue", Some(ToolFault::TruncatedBody))
    });
    let pick = world.pick(1);
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!(
        (counts.started, counts.complete, counts.handled),
        (1, 0, 0),
        "{counts:?}"
    );
    assert_unknown_once(&mut world, &pick);
    assert_eq!(
        world.linear.tool_counts("create_issue").started,
        1,
        "resent"
    );
}

/// The handler ran and the connection dropped unanswered: exactly one execution, exactly one
/// request (the old client's ureq prelude retry and the era fallbacks cannot repeat it).
#[test]
fn n7_a_connection_lost_after_the_handler_ran_executes_once_and_is_unknown() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_fault("create_issue", Some(ToolFault::NoAnswerAfterHandler))
    });
    let pick = world.pick(1);
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!(
        (
            counts.started,
            counts.complete,
            counts.handled,
            counts.answered
        ),
        (1, 1, 1, 0),
        "{counts:?}"
    );
    assert_unknown_once(&mut world, &pick);
    assert_eq!(
        world.linear.tool_counts("create_issue").handled,
        1,
        "re-executed"
    );
}

/// A tool error (`isError: true`) is an answer whose content the write's extraction refuses:
/// the handler ran once and the outcome is unknown (recorded), never `written`.
#[test]
fn n7_a_tool_error_answer_is_never_reported_written() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_result(
            "create_issue",
            json!({"isError": true, "content": [{"type": "text", "text": "quota exceeded"}]}),
        )
    });
    let pick = world.pick(1);
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!(
        (counts.complete, counts.handled, counts.answered),
        (1, 1, 1),
        "{counts:?}"
    );
    assert_unknown_once(&mut world, &pick);
}

/// A JSON-RPC error answer is definitive (`#server_error` closes the intent), the reply is the
/// typed `pick_write_failed`, the pick is not reported written, the decision is consumed and nothing is resent.
#[test]
fn n7_a_json_rpc_error_answer_closes_the_intent_and_is_never_resent() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_fault(
            "create_issue",
            Some(ToolFault::RpcError {
                code: -32000,
                message: "rejected".to_owned(),
            }),
        )
    });
    let pick = world.pick(1);
    assert_eq!(pick.code, Some(1), "{}{}", pick.stdout, pick.stderr);
    assert!(pick.stderr.contains("pick_write_failed"), "{}", pick.stderr);
    assert!(
        !pick.stdout.contains("\"effect\":\"written\""),
        "{}",
        pick.stdout
    );
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!((counts.complete, counts.handled), (1, 1), "{counts:?}");
    let again = world.pick(1);
    assert!(
        again.stderr.contains("no_pending_notification"),
        "{}",
        again.stderr
    );
    let rows = world.finish();
    assert_eq!(
        linear_intents(&rows),
        [
            "mcp:linear/create_issue#intent",
            "mcp:linear/create_issue#server_error"
        ]
    );
    let linear = mcp_rows(&rows, "mcp:linear/create_issue");
    assert_eq!(linear[0].correlation, linear[1].correlation);
}

/// A Reminder pick is a local effect: it sends nothing to Linear.
#[test]
fn n7_a_reminder_pick_sends_no_linear_request() {
    let mut world = pick_world(McpEra::Modern, |_| {});
    let pick = world.pick(2);
    assert_eq!(pick.code, Some(0), "{}{}", pick.stdout, pick.stderr);
    let reply: Value = serde_json::from_str(pick.stdout.trim()).expect("the door's JSON body");
    assert_eq!(reply["action"], "reminder");
    assert!(
        world.linear.requests().is_empty(),
        "a reminder reached Linear"
    );
    let rows = world.finish();
    assert!(linear_intents(&rows).is_empty());
    assert_eq!(mints_of(&rows, "linear", "create_issue"), 0);
    // Keep the unused-field accessors honest: the other two servers answered the pass once.
    assert_eq!(world.calendar.tool_counts("list_events").handled, 1);
    assert_eq!(world.slack.tool_counts("list_messages").handled, 1);
}

/// AC-N6a and the N7 `CapabilityUnavailable` row, write class: a manifest that does not declare
/// Linear. The Director's pick consumed its decision, the worker's P0 mint was refused: no
/// request, no intent row, no mint row, the typed refusal journaled, the reply
/// `pick_not_dispatched` naming `capability_unavailable`.
#[test]
fn n6a_a_denied_write_capability_consumes_the_decision_and_sends_nothing() {
    let mut world = pick_world_with(
        Spec {
            undeclared: true,
            ..Spec::era(McpEra::Modern)
        },
        |_| {},
    );
    let pick = world.pick(1);
    assert_eq!(pick.code, Some(1), "{}{}", pick.stdout, pick.stderr);
    assert!(
        pick.stderr.contains("pick_not_dispatched")
            && pick
                .stderr
                .contains("not_dispatched:capability_unavailable"),
        "{}",
        pick.stderr
    );
    let again = world.pick(1);
    assert!(
        again.stderr.contains("no_pending_notification"),
        "the decision was not consumed: {}",
        again.stderr
    );
    assert!(
        world.linear.requests().is_empty(),
        "a denied write reached the server"
    );
    let rows = world.finish();
    assert!(linear_intents(&rows).is_empty(), "{rows:?}");
    assert_eq!(mints_of(&rows, "linear", "create_issue"), 0);
    assert!(
        rows.iter().any(|row| row.kind == GOVERNANCE
            && row.text().contains("capability-denied")
            && row.text().contains("\"server\":\"linear\"")),
        "the typed refusal receipt is missing"
    );
}

/// The cold modern OAuth sequence of a write at the daemon: a probe with no token (401 and the
/// challenge), the discovery, ONE token request, the probe with the token, then the one
/// mutating POST with the same token. Nothing follows it.
#[test]
fn n7_a_cold_oauth_write_probes_acquires_one_token_and_sends_once() {
    let mut world = pick_world_with(
        Spec {
            oauth: true,
            ..Spec::era(McpEra::Modern)
        },
        |_| {},
    );
    let pick = world.pick(1);
    assert_eq!(pick.code, Some(0), "{}{}", pick.stdout, pick.stderr);
    let auth = world.auth.as_ref().expect("an OAuth world");
    assert_eq!(auth.token_requests().len(), 1, "one acquisition");
    let requests = world.linear.requests();
    assert_eq!(
        methods(&requests),
        ["tools/list", "tools/list", "tools/call"]
    );
    let posts: Vec<&McpRequestCapture> = requests.iter().filter(|r| r.method == "POST").collect();
    assert!(
        posts[0].header("authorization").is_none(),
        "a cold probe has no token"
    );
    for post in &posts[1..] {
        assert!(
            post.header("authorization")
                .is_some_and(|value| value.starts_with(&format!("Bearer {LINEAR_TOKEN_PREFIX}"))),
            "the probe and the write carry the token"
        );
    }
    assert_eq!(
        posts[1].header("authorization"),
        posts[2].header("authorization"),
        "the write uses the probe's token, never a second one"
    );
    assert_eq!(requests.last().map(|r| r.method.as_str()), Some("POST"));
    let rows = world.finish();
    assert_eq!(
        linear_intents(&rows),
        ["mcp:linear/create_issue#intent", "mcp:linear/create_issue"]
    );
    assert_no_credential(
        &world.home,
        &world.daemon,
        &rows,
        &canaries(world.auth.as_ref()),
    );
}

/// R4: the token the probe just used is rejected AT the write (a 401 with the challenge). The
/// write is not retried with a fresh token: one acquisition, one `create_issue`-bodied request,
/// nothing after it, the outcome unknown.
#[test]
fn n7_a_401_at_the_write_is_unknown_with_no_second_token_and_no_resend() {
    let mut world = pick_world_with(
        Spec {
            oauth: true,
            ..Spec::era(McpEra::Modern)
        },
        |linear| linear.set_tool_fault("create_issue", Some(ToolFault::Unauthorized)),
    );
    let pick = world.pick(1);
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!(
        (counts.started, counts.complete, counts.handled),
        (1, 1, 0),
        "{counts:?}"
    );
    let requests = world.linear.requests();
    assert_eq!(
        methods(&requests),
        ["tools/list", "tools/list", "tools/call"]
    );
    assert_eq!(
        requests.last().map(|r| r.json()["method"].clone()),
        Some(json!("tools/call")),
        "a request followed the rejected write"
    );
    assert_eq!(
        world
            .auth
            .as_ref()
            .expect("an OAuth world")
            .token_requests()
            .len(),
        1,
        "the 401 at the write acquired a second token"
    );
    assert_unknown_once(&mut world, &pick);
}

/// A matching JSON-RPC error whose message reflects the static bearer: not a definitive answer
/// (never `pick_write_failed`), unknown after the marker, the canary on no surface.
#[test]
fn n7_a_json_rpc_error_reflecting_the_bearer_is_unknown_and_leaks_nothing() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_fault(
            "create_issue",
            Some(ToolFault::RpcError {
                code: -32000,
                message: format!("rejected {LINEAR_BEARER}"),
            }),
        )
    });
    let pick = world.pick(1);
    assert!(
        !pick.stderr.contains("pick_write_failed"),
        "{}",
        pick.stderr
    );
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!((counts.complete, counts.handled), (1, 1), "{counts:?}");
    assert_unknown_once(&mut world, &pick);
}

/// The bearer inside a successful tool result's content: unknown, never `written`, no leak.
#[test]
fn n7_a_result_reflecting_the_bearer_is_unknown_and_leaks_nothing() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_result(
            "create_issue",
            json!({"identifier": "LIN-239", "content": [{"type": "text", "text": LINEAR_BEARER}]}),
        )
    });
    let pick = world.pick(1);
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!((counts.complete, counts.handled), (1, 1), "{counts:?}");
    assert_unknown_once(&mut world, &pick);
}

/// An answer without `"jsonrpc":"2.0"` (id matching, result shaped) is not a JSON-RPC answer:
/// unknown, one request, never `written`.
#[test]
fn n7_an_answer_without_the_jsonrpc_version_is_unknown_and_sent_once() {
    let mut world = pick_world(McpEra::Modern, |linear| {
        linear.set_tool_fault(
            "create_issue",
            Some(ToolFault::Status(
                "200 OK",
                r#"{"id":1,"result":{"identifier":"LIN-239","content":[{"type":"text","text":"created"}]}}"#
                    .to_owned(),
            )),
        )
    });
    let pick = world.pick(1);
    let counts = world.linear.tool_counts("create_issue");
    assert_eq!((counts.started, counts.complete), (1, 1), "{counts:?}");
    assert_unknown_once(&mut world, &pick);
}
