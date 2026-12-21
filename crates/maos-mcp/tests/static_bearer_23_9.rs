//! Story 23.9 fix round — the static-bearer write path, in EVERY build (no `oauth` gate):
//! a response that reflects the bearer (even JSON-escaped) is withheld, and a write's
//! definitive answer must be a well-formed MCP `tools/call` result.
//!
//! LABELLED CONTROL: the port is a scripted fake that models only the scoped contract
//! (`check_write`, `begin_write`, then the request is recorded).
//!
//! Plant map (each is one mutation at one anchor):
//! (k) `refuse_reflection`'s `reflects_credential(&exchange.body, id, &hit)` -> `false`
//!     turns `a_unicode_escaped_bearer_is_withheld_...` red.
//! (l) `parse_definitive`'s `!blocks_ok` / `isError` conjuncts dropped turns
//!     `a_malformed_tool_result_after_the_marker_is_unknown` red.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::mcp::{CallId, CallScope, Channel, McpError, McpResponse, McpTransportId};
use maos_mcp::transport::streamable_http::StreamableHttpTransport;
use maos_mcp::transport::McpTransport;
use maos_mcp::{McpClientImpl, McpServerEntry, ScopedIo};
use serde_json::{json, Value};

const BEARER: &str = "static-bearer";
/// The bearer with a Unicode escape: it decodes to the credential, its raw bytes do not.
const ESCAPED: &str = r"static-\u0062earer";

struct Port {
    scope: CallScope,
    call: String,
    calls: Arc<Mutex<usize>>,
}

impl IoSubsystemPort for Port {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("unused".into()))
    }

    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("unused".into()))
    }

    fn http_post_exchange(
        &self,
        _: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.scope
            .check_write(Channel::Resource)
            .map_err(|_| IoError::Transport("cancelled".into()))?;
        self.scope
            .begin_write(Channel::Resource)
            .map_err(|_| IoError::Transport("cancelled".into()))?;
        let request: Value = serde_json::from_slice(body).unwrap();
        let text = match request["method"].as_str() {
            Some("tools/list") => r#"{"jsonrpc":"2.0","id":2,"result":{}}"#.to_owned(),
            Some("tools/call") => {
                *self.calls.lock().unwrap() += 1;
                self.call.clone()
            }
            other => panic!("unexpected method {other:?}"),
        };
        Ok(HttpExchange {
            status: 200,
            body: text.into_bytes(),
            header: None,
        })
    }

    fn never_follows_redirects(&self) -> bool {
        true
    }
}

struct Env {
    client: McpClientImpl,
    calls: Arc<Mutex<usize>>,
    call: String,
}

impl Env {
    fn new(call: &str) -> Env {
        let dead = maos_domain::outbound::fixture::policed(Port {
            scope: scope(false),
            call: String::new(),
            calls: Arc::default(),
        });
        let http =
            StreamableHttpTransport::new(dead, "https://mcp.test/mcp".into(), Some(BEARER.into()));
        let mut transports: BTreeMap<McpTransportId, Arc<dyn McpTransport>> = BTreeMap::new();
        transports.insert(McpTransportId::StreamableHttp, Arc::new(http));
        let servers = BTreeMap::from([(
            "linear".to_owned(),
            McpServerEntry {
                name: "linear".into(),
                transport: McpTransportId::StreamableHttp,
                fallback_transport: None,
            },
        )]);
        Env {
            client: McpClientImpl::new(transports, McpTransportId::StreamableHttp, servers)
                .unwrap(),
            calls: Arc::default(),
            call: call.to_owned(),
        }
    }

    fn view(&self, scope: &CallScope) -> ScopedIo {
        ScopedIo {
            scope: scope.clone(),
            resource: maos_domain::outbound::fixture::policed(Port {
                scope: scope.clone(),
                call: self.call.clone(),
                calls: Arc::clone(&self.calls),
            }),
            oauth: None,
        }
    }

    fn write(&self, scope: &CallScope) -> Result<McpResponse, McpError> {
        let prepared = self.client.scoped(self.view(scope)).prepare_write(
            "linear",
            "create_issue",
            json!({"title": "t"}),
        )?;
        scope.begin_intent().unwrap();
        scope.intent_committed();
        prepared.send(scope.arm_write().unwrap())
    }

    fn read(&self) -> Result<McpResponse, McpError> {
        self.client
            .scoped(self.view(&scope(false)))
            .call("linear", "list_issues", json!({}))
    }
}

fn scope(mutating: bool) -> CallScope {
    CallScope::new(
        Instant::now() + Duration::from_secs(30),
        mutating,
        CallId::generate(),
    )
}

/// The write ends unknown after the marker with exactly one body sent and no diagnostic
/// naming the bearer.
fn assert_unknown_write(name: &str, call: &str) {
    let env = Env::new(call);
    let scope = scope(true);
    let result = env.write(&scope);
    assert!(
        matches!(result, Err(McpError::RemoteOutcomeUnknown(_))),
        "{name}: {result:?}"
    );
    assert!(scope.may_have_sent(), "{name}: the marker was set");
    assert_eq!(*env.calls.lock().unwrap(), 1, "{name}: one body sent");
    let error = result.unwrap_err();
    assert!(
        !format!("{error:?} {error}").contains(BEARER),
        "{name}: a diagnostic names the bearer"
    );
}

fn rpc_error(message: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":1,"error":{{"code":-32602,"message":"{message}"}}}}"#)
}

fn success(text: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"content":[{{"type":"text","text":"{text}"}}]}}}}"#
    )
}

// (plant k) Catches: a reflection check that is raw-substring only, or absent without `oauth`.
#[test]
fn a_unicode_escaped_bearer_is_withheld_after_the_marker_and_at_a_read() {
    for (name, body) in [
        ("error message", rpc_error(&format!("rejected {ESCAPED}"))),
        ("success content", success(ESCAPED)),
        ("event data", format!("data: {}\n\n", rpc_error(ESCAPED))),
        ("raw bearer", rpc_error(BEARER)),
    ] {
        assert_unknown_write(name, &body);
        let env = Env::new(&body);
        let result = env.read();
        assert!(
            matches!(result, Err(McpError::CredentialReflected)),
            "{name}: {result:?}"
        );
        assert!(!format!("{result:?}").contains(BEARER), "{name}");
    }
}

// Control: an unrelated error and a well-formed success and tool error stay definitive.
#[test]
fn well_formed_answers_stay_definitive() {
    let env = Env::new(&rpc_error("nope"));
    let result = env.write(&scope(true));
    assert!(
        matches!(result, Err(McpError::ServerError { code: -32602, .. })),
        "{result:?}"
    );
    let env = Env::new(&success("created"));
    assert!(!env.write(&scope(true)).unwrap().is_error);
    let env = Env::new(r#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[]}}"#);
    assert!(env.write(&scope(true)).unwrap().is_error);
    let env = Env::new(r#"{"jsonrpc":"2.0","id":1,"result":{"structuredContent":{"a":1}}}"#);
    assert!(env.write(&scope(true)).is_ok());
}

fn result_of(blocks: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":1,"result":{{"content":{blocks}}}}}"#)
}

const VARIANTS: [&str; 6] = [
    r#"{"type":"text","text":"x"}"#,
    r#"{"type":"image","data":"AA","mimeType":"image/png"}"#,
    r#"{"type":"audio","data":"AA","mimeType":"audio/wav"}"#,
    r#"{"type":"resource_link","uri":"file:///a","name":"a"}"#,
    r#"{"type":"resource","resource":{"uri":"file:///a","text":"t"}}"#,
    r#"{"type":"resource","resource":{"uri":"file:///a","blob":"AA"}}"#,
];

// Control: every MCP content variant, notifications beside the answer, and one matching event.
#[test]
fn every_mcp_block_variant_and_a_notification_stay_definitive() {
    for block in VARIANTS {
        let env = Env::new(&result_of(&format!("[{block}]")));
        assert!(env.write(&scope(true)).is_ok(), "{block}");
    }
    let note = r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#;
    let other = r#"{"jsonrpc":"2.0","id":9,"result":{}}"#;
    let body = format!(
        "data: {note}\n\ndata: {other}\n\ndata: {}\n\n",
        success("created")
    );
    let env = Env::new(&body);
    assert!(env.write(&scope(true)).is_ok());
}

// (plant m) Catches: duplicate members, ambiguous event streams or loose block shapes
// accepted as a definitive write answer.
#[test]
fn an_ambiguous_or_malformed_write_answer_after_the_marker_is_unknown() {
    let ok = success("created");
    let fail = rpc_error("nope");
    let event = |data: &str| format!("data: {data}\n\n");
    let mut cases: Vec<(&str, String)> = vec![
        (
            "malformed image",
            result_of(r#"[{"type":"image","data":"AA"}]"#),
        ),
        (
            "malformed audio",
            result_of(r#"[{"type":"audio","mimeType":"audio/wav"}]"#),
        ),
        (
            "malformed resource_link",
            result_of(r#"[{"type":"resource_link","uri":"file:///a"}]"#),
        ),
        (
            "resource without text or blob",
            result_of(r#"[{"type":"resource","resource":{"uri":"file:///a"}}]"#),
        ),
        (
            "resource not an object",
            result_of(r#"[{"type":"resource","resource":"x"}]"#),
        ),
        ("unknown type", result_of(r#"[{"type":"video"}]"#)),
        (
            "malformed block beside valid text",
            result_of(r#"[{"type":"text","text":"x"},{"type":"image"}]"#),
        ),
        (
            "structured plus malformed block",
            r#"{"jsonrpc":"2.0","id":1,"result":{"structuredContent":{"a":1},"content":[{"type":"text"}]}}"#
                .to_owned(),
        ),
        (
            "duplicate result",
            r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]},"result":{"isError":true,"content":[]}}"#
                .to_owned(),
        ),
        (
            "duplicate isError",
            r#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"isError":false,"content":[]}}"#
                .to_owned(),
        ),
        (
            "duplicate id",
            r#"{"jsonrpc":"2.0","id":2,"id":1,"result":{"content":[]}}"#.to_owned(),
        ),
        (
            "duplicate block text",
            result_of(r#"[{"type":"text","text":"a","text":"b"}]"#),
        ),
        (
            "duplicate error code",
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"code":-2,"message":"m"}}"#.to_owned(),
        ),
        ("success then error", event(&ok) + &event(&fail)),
        ("error then success", event(&fail) + &event(&ok)),
        ("two successes", event(&ok) + &event(&ok)),
        ("malformed data then answer", event("not json") + &event(&ok)),
    ];
    cases.push((
        "duplicate member in an event",
        event(r#"{"jsonrpc":"2.0","id":1,"id":1,"result":{"content":[]}}"#),
    ));
    for (name, body) in &cases {
        assert_unknown_write(name, body);
    }
}

// (plant l) Catches: a malformed tool result accepted as a definitive write answer.
#[test]
fn a_malformed_tool_result_after_the_marker_is_unknown() {
    for (name, result) in [
        ("isError string", r#"{"isError":"true","content":[]}"#),
        ("isError null", r#"{"isError":null,"content":[]}"#),
        ("isError object", r#"{"isError":{},"content":[]}"#),
        ("absent content", r#"{"name":"create_issue"}"#),
        ("empty result", r#"{}"#),
        ("content string", r#"{"content":"x"}"#),
        ("content block not an object", r#"{"content":[1]}"#),
        (
            "content block without a type",
            r#"{"content":[{"text":"x"}]}"#,
        ),
        (
            "content block type not a string",
            r#"{"content":[{"type":1}]}"#,
        ),
        (
            "structuredContent not an object",
            r#"{"structuredContent":[]}"#,
        ),
        (
            "wrong content with structuredContent",
            r#"{"content":"x","structuredContent":{}}"#,
        ),
    ] {
        assert_unknown_write(
            name,
            &format!(r#"{{"jsonrpc":"2.0","id":1,"result":{result}}}"#),
        );
    }
}
