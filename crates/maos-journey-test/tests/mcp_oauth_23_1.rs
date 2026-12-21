//! Story 23-1 — MCP OAuth client-credentials (FR67, NFR-Sec-20).
//!
//! The real `StreamableHttpTransport` with its real `OAuthClient`, built by the production
//! wiring (`maos_bin::mcp_oauth::build`, the same policy derivation as `wire`), against
//! `ConformantMcp` in OAuth mode and `OAuthFixture`. The full OAuth flow uses hermetic
//! loopback HTTP under the ruled exception; maos-secrets tests prove pinned TLS.
//! Captures share a sequence; gates are released by the test or fail closed on timeout.

#[path = "support/binaries.rs"]
mod binaries;

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use maos_bin::mcp_oauth::{build, env_name, read_settings, wire, EnvReader, SecretEnv, Wiring};
use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::outbound::fixture::policed;
use maos_domain::outbound::{PolicedPort, ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::Declarations;
use maos_domain::ports::io_subsystem::IoSubsystemPort;
use maos_domain::ports::mcp::{McpClientPort, McpRequest, McpTransportId};
use maos_domain::ports::{McpServer, SecretDeleteStatus, SecretKey, SecretStore, SecretStoreError};
use maos_journey_test::{
    ChallengeStyle, ConformantMcp, HttpAnswer, InitializeRefusal, McpEra, McpRequestCapture,
    OAuthFixture, TokenMode,
};
use maos_kernel_core::api::{IoSubsystemAdapter, McpClientAdapter};
use maos_kernel_core::capability::cap_policy::{
    decision::TrustTier, ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use maos_mcp::oauth::Clock;
use maos_mcp::transport::streamable_http::StreamableHttpTransport;
use maos_mcp::transport::{McpTransport, McpTransportError};
use maos_mcp::{McpClientImpl, McpServerEntry};
use maos_secrets::http_kms::Timeouts;
use serde_json::json;

/// Operator-typed credentials. The id and the secret carry characters that must be
/// form-urlencoded (RFC 6749 §2.3.1) before the Basic encoding.
const CLIENT_ID: &str = " maos client/1 ";
const SECRET: &str = " canary-secret-23-1:+&=%! ";
const OTHER_SECRET: &str = " distinct-canary-23-1:+&=%! ";
const PRM_PATH: &str = "/.well-known/oauth-protected-resource/mcp";
const PRM_ROOT: &str = "/.well-known/oauth-protected-resource";
const AS_META: &str = "/.well-known/oauth-authorization-server";

// ---------------------------------------------------------------- fixtures and helpers

struct ManualClock(AtomicU64);

impl ManualClock {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(1_000)))
    }
    fn advance(&self, seconds: u64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

/// Answers every lookup with `addresses`.
struct Fixed(Vec<IpAddr>);

impl ResolveHost for Fixed {
    fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        Ok(self.0.clone())
    }
}

/// The names of these tests are literal IPs: any lookup would be a bug.
struct NoLookup;

impl ResolveHost for NoLookup {
    fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        Err(ResolveFailed)
    }
}

fn origin_of(mcp: &ConformantMcp) -> &str {
    mcp.url().strip_suffix("/mcp").expect("the fixture path")
}

fn prm_json(mcp: &ConformantMcp, issuer: &str, scopes: &[&str]) -> String {
    json!({"resource": mcp.url(), "authorization_servers": [issuer], "scopes_supported": scopes})
        .to_string()
}

/// A protected resource and its authorization server, wired as the specification says: a 401
/// with `resource_metadata`, the PRM at the path-inserted well-known URI, RFC 8414 metadata.
fn pair(era: McpEra, prefix: &str) -> (ConformantMcp, OAuthFixture) {
    let auth = OAuthFixture::start(prefix);
    let mcp = ConformantMcp::start(era, None);
    protect(&mcp, &auth, prefix, None, &[]);
    (mcp, auth)
}

fn protect(
    mcp: &ConformantMcp,
    auth: &OAuthFixture,
    prefix: &str,
    challenge_scope: Option<&str>,
    scopes_supported: &[&str],
) {
    mcp.require_oauth(
        prefix,
        ChallengeStyle::Metadata {
            url: format!("{}{PRM_PATH}", origin_of(mcp)),
            scope: challenge_scope.map(str::to_owned),
        },
    );
    mcp.set_document(
        PRM_PATH,
        "200 OK",
        &prm_json(mcp, auth.issuer(), scopes_supported),
    );
}

/// The `mcp` declaration of every plain-`http` loopback literal among `urls`: the fixture servers
/// these tests start are loopback, and an undeclared loopback endpoint is refused (Story 35.2).
fn loopback_declarations(urls: &[&str]) -> Declarations {
    let elements: Vec<String> = urls
        .iter()
        .filter(|raw| {
            raw.strip_prefix("http://")
                .is_some_and(|rest| rest.starts_with("127.") || rest.starts_with("[::1]"))
        })
        .map(|raw| maos_journey_test::loopback_declaration(raw))
        .collect();
    Declarations::parse(&elements.join(",")).expect("loopback declarations")
}

fn timeouts() -> Timeouts {
    Timeouts::default()
}

/// The production wiring (`build`): settings from operator-typed env, the policy derived from
/// them, `PolicedIo<TimedHttp, R>`; only the edges (resolver, timeouts, clock, wait) are injected.
fn transport_with<R: ResolveHost + 'static>(
    mcp_url: &str,
    issuer: &str,
    server: McpServer,
    wiring: Wiring<R>,
) -> StreamableHttpTransport {
    transport_over(
        policed(IoSubsystemAdapter::new()),
        mcp_url,
        issuer,
        server,
        wiring,
    )
}

/// The same production wiring over an explicit resource port (a scripted one lets a test
/// choose the exact headers of each response; discovery and token requests stay real).
fn transport_over<R: ResolveHost + 'static>(
    io: PolicedPort,
    mcp_url: &str,
    issuer: &str,
    server: McpServer,
    wiring: Wiring<R>,
) -> StreamableHttpTransport {
    let env = BTreeMap::from([
        (env_name(server, "ISSUER"), issuer.to_owned()),
        (env_name(server, "CLIENT_ID"), CLIENT_ID.to_owned()),
    ]);
    let settings = read_settings(
        server,
        EnvReader {
            read: &|name| env.get(name).map(|value| value.as_str().into()),
            secret: SecretEnv::Absent,
        },
    )
    .expect("a complete configuration")
    .expect("OAuth is on");
    match build(
        io,
        mcp_url,
        match server {
            McpServer::Arxiv => OTHER_SECRET,
            _ => SECRET,
        }
        .to_owned(),
        &settings,
        wiring,
        &loopback_declarations(&[mcp_url, issuer]),
    ) {
        Ok(transport) => transport,
        Err(code) => panic!("the configuration was refused: {code}"),
    }
}

fn wiring(clock: &Arc<ManualClock>) -> Wiring<NoLookup> {
    Wiring {
        resolver: NoLookup,
        timeouts: timeouts(),
        clock: clock.clone(),
        wait: Duration::from_secs(10),
    }
}

fn transport(
    mcp: &ConformantMcp,
    auth: &OAuthFixture,
    server: McpServer,
    clock: &Arc<ManualClock>,
) -> StreamableHttpTransport {
    transport_with(mcp.url(), auth.issuer(), server, wiring(clock))
}

fn call(
    transport: &StreamableHttpTransport,
) -> Result<maos_domain::ports::mcp::McpResponse, McpTransportError> {
    transport.invoke(McpRequest::new(
        "web".into(),
        "search".into(),
        json!({"query": "oauth"}),
    ))
}

/// The OAuth code of a failed call; anything else is a test failure.
fn code<T>(result: Result<T, McpTransportError>) -> &'static str {
    match result {
        Err(McpTransportError::OAuth(error)) => error.code(),
        Err(other) => panic!("expected an OAuth error, got {other:?}"),
        Ok(_) => panic!("expected an OAuth error, the call succeeded"),
    }
}

fn authorization(request: &McpRequestCapture) -> String {
    match request.header("authorization") {
        None => "anon".to_owned(),
        Some(value) => match value.split_once(' ') {
            Some(("Bearer", token)) => token.to_owned(),
            Some((scheme, _)) => scheme.to_ascii_lowercase(),
            None => "odd".to_owned(),
        },
    }
}

/// One line per request: `POST <method> <anon|token>` for the MCP endpoint, `GET <path>`
/// for a document, `POST <path> basic` for the token endpoint.
fn trace(requests: &[McpRequestCapture]) -> Vec<String> {
    requests
        .iter()
        .map(|request| match request.method.as_str() {
            "GET" => format!("GET {}", request.path),
            _ if request.path == "/token" => {
                format!("POST /token {}", authorization(request))
            }
            _ => format!(
                "POST {} {}",
                request.json()["method"].as_str().unwrap_or("-"),
                authorization(request)
            ),
        })
        .collect()
}

fn mcp_posts(mcp: &ConformantMcp) -> usize {
    mcp.requests()
        .iter()
        .filter(|request| request.method == "POST")
        .count()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' => {
                out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).expect("a hex escape"));
                at += 2;
            }
            other => out.push(other),
        }
        at += 1;
    }
    String::from_utf8(out).expect("UTF-8 form value")
}

fn form(body: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(body)
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decode(key), percent_decode(value))
        })
        .collect()
}

fn form_value(request: &McpRequestCapture, key: &str) -> Option<String> {
    form(&request.body)
        .into_iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

/// The `client_id` and secret in the Basic header of a token request, form-decoded.
fn basic_credentials(request: &McpRequestCapture) -> (String, String) {
    let header = request.header("authorization").expect("a Basic header");
    let encoded = header.strip_prefix("Basic ").expect("the Basic scheme");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("base64");
    let decoded = String::from_utf8(decoded).expect("UTF-8");
    let (id, secret) = decoded.split_once(':').expect("id:secret");
    // Exactly the RFC 6749 §2.3.1 encoding: the raw text must already be escaped.
    assert!(!id.contains(' ') && !id.contains('/'), "id is form-encoded");
    assert!(!secret.contains(['&', '=', '%', ':']) || secret.contains('%'));
    (percent_decode(id), percent_decode(secret))
}

fn expect_unavailable_to_target(auth: &OAuthFixture) {
    assert!(
        auth.requests().is_empty(),
        "a refused URL must never reach the fixture that would receive it"
    );
}

/// A scripted MCP resource endpoint behind the production `IoSubsystemPort` seam. It chooses
/// every response's status, headers and body, and applies the adapter's header-selection
/// contract: `response_header` for every status except 403, where an initialize-style POST
/// selects `forbidden_header` instead, always from THAT response only.
mod scripted {
    use std::sync::Mutex;

    use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};

    pub struct Reply {
        pub status: u16,
        pub headers: Vec<(&'static str, String)>,
        pub body: String,
    }

    pub struct Post {
        pub method: String,
        pub token: Option<String>,
        pub body: serde_json::Value,
    }

    pub struct Scripted {
        url: String,
        answer: Box<dyn Fn(&Post) -> Reply + Send + Sync>,
        seen: Mutex<Vec<String>>,
        selections: Mutex<Vec<String>>,
    }

    impl Scripted {
        pub fn new(url: &str, answer: impl Fn(&Post) -> Reply + Send + Sync + 'static) -> Self {
            Self {
                url: url.to_owned(),
                answer: Box::new(answer),
                seen: Mutex::new(Vec::new()),
                selections: Mutex::new(Vec::new()),
            }
        }

        /// One `<method> <anon|token>` line per POST, in arrival order.
        pub fn seen(&self) -> Vec<String> {
            self.seen.lock().unwrap().clone()
        }

        /// One `<method> <anon|token> <header> <returned|absent>` line per POST: the response
        /// header the transport asked this POST to select, and whether the reply held it.
        pub fn selections(&self) -> Vec<String> {
            self.selections.lock().unwrap().clone()
        }

        fn exchange(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
            selected: impl Fn(u16) -> String,
        ) -> Result<HttpExchange, IoError> {
            assert_eq!(
                url, self.url,
                "the resource POST goes to the configured URI"
            );
            let json: serde_json::Value = serde_json::from_slice(body).expect("a JSON-RPC POST");
            let token = headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| {
                    value
                        .strip_prefix("Bearer ")
                        .expect("the Bearer scheme")
                        .to_owned()
                });
            let post = Post {
                method: json["method"].as_str().unwrap_or("-").to_owned(),
                token,
                body: json,
            };
            self.seen.lock().unwrap().push(format!(
                "{} {}",
                post.method,
                post.token.as_deref().unwrap_or("anon")
            ));
            let reply = (self.answer)(&post);
            let name = selected(reply.status);
            let header = reply
                .headers
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(&name))
                .map(|(_, value)| value.clone());
            self.selections.lock().unwrap().push(format!(
                "{} {} {} {}",
                post.method,
                post.token.as_deref().unwrap_or("anon"),
                name,
                if header.is_some() {
                    "returned"
                } else {
                    "absent"
                }
            ));
            Ok(HttpExchange {
                status: reply.status,
                body: reply.body.into_bytes(),
                header,
            })
        }
    }

    impl IoSubsystemPort for Scripted {
        fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
            panic!("the MCP resource port is not a discovery port")
        }

        fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
            panic!("the client asks for the exchange, not the body")
        }

        fn http_post_exchange(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
            response_header: &str,
        ) -> Result<HttpExchange, IoError> {
            self.exchange(url, body, headers, |_| response_header.to_owned())
        }

        fn http_post_exchange_with_forbidden_header(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
            response_header: &str,
            forbidden_header: &str,
        ) -> Result<HttpExchange, IoError> {
            self.exchange(url, body, headers, |status| {
                let name = if status == 403 {
                    forbidden_header
                } else {
                    response_header
                };
                name.to_owned()
            })
        }

        fn never_follows_redirects(&self) -> bool {
            true
        }
    }
}

use scripted::{Post, Reply, Scripted};

/// The 401 a protected scripted resource answers to an unauthenticated request.
fn unauthorized(mcp: &ConformantMcp, post: &Post) -> Reply {
    Reply {
        status: 401,
        headers: vec![(
            "WWW-Authenticate",
            format!(r#"Bearer resource_metadata="{}{PRM_PATH}""#, origin_of(mcp)),
        )],
        body: rpc_error(post, "missing or invalid token"),
    }
}

fn rpc_error(post: &Post, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": post.body["id"], "error": {"code": -32600, "message": message}})
        .to_string()
}

fn rpc_text(post: &Post, text: &str) -> Reply {
    Reply {
        status: 200,
        headers: Vec::new(),
        body: json!({"jsonrpc": "2.0", "id": post.body["id"], "result": {
            "name": "search", "content": [{"type": "text", "text": text}], "isError": false,
        }})
        .to_string(),
    }
}

fn transport_scripted(
    port: &Arc<Scripted>,
    mcp: &ConformantMcp,
    auth: &OAuthFixture,
) -> StreamableHttpTransport {
    transport_over(
        policed(Arc::clone(port)),
        mcp.url(),
        auth.issuer(),
        McpServer::Web,
        wiring(&ManualClock::new()),
    )
}

// ---------------------------------------------------------------- AC1

#[test]
fn a_401_leads_to_discovery_a_resource_bound_token_and_a_successful_retry() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    protect(&mcp, &auth, "tok-", Some("files:read"), &["from-prm"]);
    auth.set_token_mode(TokenMode::Issue {
        expires_in: Some(3600),
    });
    let transport = transport(&mcp, &auth, McpServer::Web, &ManualClock::new());

    let response = call(&transport).expect("the server accepts the token");
    assert!(!response.is_error);

    // a) exactly these requests, in this order, per fixture.
    assert_eq!(
        trace(&mcp.requests()),
        [
            "POST tools/call anon".to_owned(),
            format!("GET {PRM_PATH}"),
            "POST tools/call tok-1".to_owned(),
        ]
    );
    assert_eq!(
        trace(&auth.requests()),
        [format!("GET {AS_META}"), "POST /token basic".to_owned()]
    );
    let mut all = mcp.requests();
    all.extend(auth.requests());
    all.sort_unstable_by_key(|request| request.sequence);
    assert_eq!(
        trace(&all),
        [
            "POST tools/call anon",
            "GET /.well-known/oauth-protected-resource/mcp",
            "GET /.well-known/oauth-authorization-server",
            "POST /token basic",
            "POST tools/call tok-1",
        ],
    );

    // b) the token request.
    let token = &auth.token_requests()[0];
    assert_eq!(
        token.header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(
        form_value(token, "grant_type").as_deref(),
        Some("client_credentials")
    );
    assert_eq!(form_value(token, "resource").as_deref(), Some(mcp.url()));
    assert_eq!(
        form_value(token, "scope").as_deref(),
        Some("files:read"),
        "the challenge's scope wins over the PRM's"
    );
    assert_eq!(form_value(token, "client_secret"), None);
    assert_eq!(form_value(token, "client_id"), None);
    assert!(
        !String::from_utf8_lossy(&token.body).contains("canary-secret"),
        "no secret in the body"
    );
    let header = token.header("authorization").unwrap();
    // RFC 6749 §2.3.1 form-encodes both credentials before Basic; preserve the registered spaces.
    let expected = base64::engine::general_purpose::STANDARD
        .encode("+maos+client%2F1+:+canary-secret-23-1%3A%2B%26%3D%25%21+");
    assert!(
        header
            .strip_prefix("Basic ")
            .is_some_and(|value| value == expected),
        "Basic credentials must contain the exact form-encoded registered bytes"
    );
    let (id, secret) = basic_credentials(token);
    assert!(
        id == CLIENT_ID && secret == SECRET,
        "decoded Basic credentials must match their registered bytes"
    );
}

#[test]
fn the_scope_comes_from_the_challenge_then_the_prm_then_nothing() {
    for (challenge_scope, supported, expected) in [
        (Some("files:read"), vec!["x"], Some("files:read")),
        (None, vec!["a", "b"], Some("a b")),
        (None, vec![], None),
    ] {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        protect(&mcp, &auth, "tok-", challenge_scope, &supported);
        call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("call");
        assert_eq!(
            form_value(&auth.token_requests()[0], "scope").as_deref(),
            expected
        );
    }
}

#[test]
fn without_a_challenge_the_well_known_uris_are_tried_path_inserted_then_root() {
    for style in [ChallengeStyle::Bare, ChallengeStyle::Absent] {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        mcp.require_oauth("tok-", style);
        // Only the root document exists: the path-inserted URI answers 404 first.
        mcp.set_document(PRM_PATH, "404 Not Found", "");
        mcp.set_document(PRM_ROOT, "200 OK", &prm_json(&mcp, auth.issuer(), &[]));
        call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("call");
        assert_eq!(
            trace(&mcp.requests()),
            [
                "POST tools/call anon".to_owned(),
                format!("GET {PRM_PATH}"),
                format!("GET {PRM_ROOT}"),
                "POST tools/call tok-1".to_owned(),
            ]
        );
    }
}

#[test]
fn an_issuer_with_a_path_uses_the_three_metadata_urls_in_the_specified_order() {
    let auth = OAuthFixture::start_at("tok-", "/tenant1");
    let mcp = ConformantMcp::start(McpEra::Modern, None);
    protect(&mcp, &auth, "tok-", None, &[]);
    // The default RFC 8414 document goes away; only the LAST candidate answers.
    let rfc8414 = "/.well-known/oauth-authorization-server/tenant1";
    let oidc_inserted = "/.well-known/openid-configuration/tenant1";
    let oidc_appended = "/tenant1/.well-known/openid-configuration";
    auth.remove_document(rfc8414);
    auth.set_document(
        oidc_appended,
        HttpAnswer::new(
            "200 OK",
            &json!({"issuer": auth.issuer(), "token_endpoint": auth.token_endpoint()}).to_string(),
        ),
    );
    call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("call");
    assert_eq!(
        trace(&auth.requests()),
        [
            format!("GET {rfc8414}"),
            format!("GET {oidc_inserted}"),
            format!("GET {oidc_appended}"),
            "POST /token basic".to_owned(),
        ]
    );
}

#[test]
fn openid_configuration_is_accepted_when_rfc8414_answers_404() {
    let auth = OAuthFixture::start("tok-");
    let mcp = ConformantMcp::start(McpEra::Modern, None);
    protect(&mcp, &auth, "tok-", None, &[]);
    auth.remove_document(AS_META);
    auth.set_document(
        "/.well-known/openid-configuration",
        HttpAnswer::new(
            "200 OK",
            &json!({"issuer": auth.issuer(), "token_endpoint": auth.token_endpoint()}).to_string(),
        ),
    );
    call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("call");
    assert_eq!(
        trace(&auth.requests()),
        [
            format!("GET {AS_META}"),
            "GET /.well-known/openid-configuration".to_owned(),
            "POST /token basic".to_owned(),
        ]
    );
}

#[test]
fn a_legacy_server_401_on_initialize_takes_the_well_known_path_then_the_handshake_completes() {
    // The server asks for a token before it reveals its era: the 401 is on the modern-shaped
    // probe (a readable challenge); the handshake then completes with the token.
    let (mcp, auth) = pair(McpEra::Legacy, "tok-");
    call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("handshake");
    assert_eq!(
        trace(&mcp.requests()),
        [
            "POST tools/call anon".to_owned(),
            format!("GET {PRM_PATH}"),
            "POST tools/call tok-1".to_owned(),
            "POST initialize tok-1".to_owned(),
            "POST notifications/initialized tok-1".to_owned(),
            "POST tools/call tok-1".to_owned(),
        ]
    );

    // The server reveals its era first: the client's first 401 is the one on `initialize`.
    // `initialize` asks for `Mcp-Session-Id`, so its challenge is unreadable (D-23-1-06 A):
    // discovery uses the well-known URI, not the challenge's.
    let (mcp, auth) = pair(McpEra::Legacy, "tok-");
    mcp.require_oauth(
        "tok-",
        ChallengeStyle::Metadata {
            url: "https://169.254.169.254/never-read".to_owned(),
            scope: None,
        },
    );
    mcp.leave_the_era_probe_open(true);
    call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("handshake");
    assert_eq!(
        trace(&mcp.requests()),
        [
            "POST tools/call anon".to_owned(),
            "POST initialize anon".to_owned(),
            format!("GET {PRM_PATH}"),
            "POST initialize tok-1".to_owned(),
            "POST notifications/initialized tok-1".to_owned(),
            "POST tools/call tok-1".to_owned(),
        ]
    );
    assert_eq!(
        trace(&auth.requests()),
        [format!("GET {AS_META}"), "POST /token basic".to_owned()]
    );
    // The session id issued to the authorized initialize rides every later request.
    let requests = mcp.requests();
    assert!(requests[4].header("mcp-session-id").is_some());
    assert!(requests[5].header("mcp-session-id").is_some());
}

/// A legacy server that refuses an authorized `initialize` with 403: only a real
/// `WWW-Authenticate: Bearer error="insufficient_scope"` is the typed code; an unrelated
/// header or no challenge stays a plain HTTP status. No token is minted and nothing is replayed.
#[test]
fn a_legacy_initialize_403_is_insufficient_scope_only_for_a_real_bearer_challenge() {
    for refusal in [
        InitializeRefusal::InsufficientScope,
        InitializeRefusal::UnrelatedHeader,
        InitializeRefusal::NoChallenge,
    ] {
        let (mcp, auth) = pair(McpEra::Legacy, "tok-");
        mcp.forbid_initialize(Some(refusal));
        let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
        match (refusal, result) {
            (InitializeRefusal::InsufficientScope, result) => {
                assert_eq!(code(result), "oauth_insufficient_scope");
            }
            (_, Err(McpTransportError::HttpStatus { status: 403, .. })) => {}
            (refusal, other) => panic!("{refusal:?}: expected a plain 403, got {other:?}"),
        }
        assert_eq!(
            auth.token_requests().len(),
            1,
            "{refusal:?}: no token request"
        );
        let trace = trace(&mcp.requests());
        assert_eq!(
            trace.last().map(String::as_str),
            Some("POST initialize tok-1"),
            "{refusal:?}: nothing follows the refusal: {trace:?}"
        );
        assert_eq!(
            trace
                .iter()
                .filter(|line| line.starts_with("POST initialize"))
                .count(),
            1,
            "{refusal:?}: the refusal is not replayed: {trace:?}"
        );
    }
}

/// Prior-response carry-over (Proof P3). Every response of the invocation is scripted, so the
/// ONLY thing that differs between cases is which response carries which challenge. A client
/// that remembered the last `WWW-Authenticate` it saw (or read it on any status) would type the
/// plain 403 below as `oauth_insufficient_scope`: the first two cases fail for that bug. The
/// last two are positive controls: the same script does type a 403 whose OWN header says so.
#[test]
fn a_prior_responses_challenge_never_types_a_later_initialize_403() {
    const INSUFFICIENT: &str = r#"Bearer error="insufficient_scope", scope="files:write""#;
    let cases: [(Option<&str>, Option<&str>, bool); 4] = [
        // The authorized probe's 400 carried the scope challenge; initialize's 403 has none.
        (Some(INSUFFICIENT), None, false),
        // The 403 has its own, unrelated challenge.
        (Some(INSUFFICIENT), Some(r#"Bearer realm="mcp""#), false),
        // Controls: the 403's own header decides.
        (None, Some(INSUFFICIENT), true),
        (Some(INSUFFICIENT), Some(INSUFFICIENT), true),
    ];
    for (prior, own, typed) in cases {
        let (mcp, auth) = pair(McpEra::Legacy, "tok-");
        let mcp = Arc::new(mcp);
        let script = Arc::clone(&mcp);
        let port = Arc::new(Scripted::new(mcp.url(), move |post| {
            let headers = |value: Option<&str>| {
                value
                    .map(|value| ("WWW-Authenticate", value.to_owned()))
                    .into_iter()
                    .collect::<Vec<_>>()
            };
            match (post.token.as_deref(), post.method.as_str()) {
                (None, _) => unauthorized(&script, post),
                (Some(_), "tools/call") => Reply {
                    status: 400,
                    headers: headers(prior),
                    body: rpc_error(post, "Bad Request: no session, initialize first"),
                },
                (Some(_), "initialize") => Reply {
                    status: 403,
                    headers: headers(own),
                    body: rpc_error(post, "initialize forbidden"),
                },
                (Some(_), other) => panic!("unexpected {other}"),
            }
        }));
        let result = call(&transport_scripted(&port, &mcp, &auth));
        let label = format!("prior={prior:?} own={own:?}");
        if typed {
            assert_eq!(code(result), "oauth_insufficient_scope", "{label}");
        } else {
            assert!(
                matches!(
                    result,
                    Err(McpTransportError::HttpStatus { status: 403, .. })
                ),
                "{label}: expected a plain 403, got {result:?}"
            );
        }
        assert_eq!(
            port.seen(),
            ["tools/call anon", "tools/call tok-1", "initialize tok-1"],
            "{label}: the refusal is neither replayed nor followed"
        );
        // Precondition of cases 1-2 (otherwise they pass for any client): the authorized
        // probe's 400 really handed `WWW-Authenticate` to the transport when `prior` is set.
        assert_eq!(
            port.selections()[1],
            format!(
                "tools/call tok-1 WWW-Authenticate {}",
                if prior.is_some() {
                    "returned"
                } else {
                    "absent"
                }
            ),
            "{label}: the probe's response header reached the transport"
        );
        assert_eq!(auth.token_requests().len(), 1, "{label}: no further token");
        assert_eq!(mcp_posts(&mcp), 0, "{label}: the script served every POST");
    }
}

/// Rotation journey (matrix row "Rotation"). Invocation 1 uses `tok-1`; invocation 2 sends it,
/// is answered 401, rotates to `tok-2`, and the final 200 echoes the OLD bearer. A guard that
/// compared a response only with the current generation delivers the echo: the `reflect` case
/// fails for that bug. The control (no echo) proves the script itself completes the rotation.
#[test]
fn an_earlier_generations_bearer_echoed_after_rotation_is_withheld_whole() {
    for reflect in [false, true] {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        let mcp = Arc::new(mcp);
        let script = Arc::clone(&mcp);
        let first_generation_accepted = AtomicU64::new(0);
        let port = Arc::new(Scripted::new(mcp.url(), move |post| {
            match post.token.as_deref() {
                None => unauthorized(&script, post),
                // Accepted once, then revoked.
                Some("tok-1") => {
                    if first_generation_accepted.fetch_add(1, Ordering::SeqCst) == 0 {
                        rpc_text(post, "ok")
                    } else {
                        unauthorized(&script, post)
                    }
                }
                Some("tok-2") => rpc_text(post, if reflect { "echo tok-1" } else { "ok" }),
                Some(other) => panic!("unexpected token {other}"),
            }
        }));
        let transport = transport_scripted(&port, &mcp, &auth);
        call(&transport).expect("the first invocation is delivered");
        let second = call(&transport);
        assert_eq!(
            port.seen(),
            [
                "tools/call anon",
                "tools/call tok-1",
                "tools/call tok-1",
                "tools/call tok-2"
            ],
            "reflect={reflect}"
        );
        assert_eq!(auth.token_requests().len(), 2, "reflect={reflect}");
        if reflect {
            let error = second.expect_err("the echo is withheld");
            let shown = format!("{error} {error:?}");
            assert!(
                !shown.contains("tok-1") && !shown.contains("tok-2"),
                "neither generation is disclosed: {shown}"
            );
            assert_eq!(code::<()>(Err(error)), "oauth_credential_reflected");
        } else {
            second.expect("without an echo the rotated call is delivered");
        }
    }
}

/// Framing row: bearer `1` against JSON-RPC id `1` (the fixture mints `<prefix><n>`, so an empty
/// prefix mints `1`). The id the client sent is framing, not content: a scanner that flagged it
/// refuses the legitimate answer (first block fails). Credential content equal to the bearer is
/// withheld in every position other than that one id; the second block is a case table over one
/// script that varies a single value (bearer matching is substring, so no other `1` may appear
/// in any reply). The control proves the script delivers, so each refusal is due to its value.
#[test]
fn a_bearer_equal_to_the_json_rpc_id_is_framing_only_where_it_is_the_id() {
    let (mcp, auth) = pair(McpEra::Modern, "");
    call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()))
        .expect("the response id 1 is framing, not the bearer 1");
    assert_eq!(
        trace(&mcp.requests()),
        [
            "POST tools/call anon".to_owned(),
            format!("GET {PRM_PATH}"),
            "POST tools/call 1".to_owned()
        ]
    );

    // (case, reflected?, the production bug a delivery of this reply would show)
    let cases: [(&str, bool, &str); 5] = [
        ("control", false, "the script itself must deliver"),
        (
            "string",
            true,
            "a text-level exemption when the bearer equals the id",
        ),
        (
            "number",
            true,
            "exempting every number equal to the id, not only the root id slot",
        ),
        (
            "nested_id",
            true,
            "matching a member named `id` at any depth, not only the root",
        ),
        (
            "error_code",
            true,
            "exempting an error code equal to the id (reaches the caller)",
        ),
    ];
    for (case, reflected, bug) in cases {
        let (mcp, auth) = pair(McpEra::Modern, "");
        let mcp = Arc::new(mcp);
        let script = Arc::clone(&mcp);
        let port = Arc::new(Scripted::new(mcp.url(), move |post| {
            if post.token.is_none() {
                return unauthorized(&script, post);
            }
            let result = |structured: serde_json::Value| Reply {
                status: 200,
                headers: Vec::new(),
                body: json!({"jsonrpc": "2.0", "id": post.body["id"], "result": {
                    "name": "search",
                    "content": [{"type": "text", "text": "ok"}],
                    "isError": false,
                    "structuredContent": structured,
                }})
                .to_string(),
            };
            match case {
                "control" => rpc_text(post, "ok"),
                "string" => rpc_text(post, "1"),
                "number" => result(json!({"count": 1})),
                "nested_id" => result(json!({"id": 1})),
                "error_code" => Reply {
                    status: 200,
                    headers: Vec::new(),
                    body: json!({"jsonrpc": "2.0", "id": post.body["id"],
                        "error": {"code": 1, "message": "nope"}})
                    .to_string(),
                },
                other => panic!("unknown case {other}"),
            }
        }));
        let result = call(&transport_scripted(&port, &mcp, &auth));
        if reflected {
            assert_eq!(
                code(result),
                "oauth_credential_reflected",
                "{case}: withheld; a delivery shows {bug}"
            );
        } else {
            result.unwrap_or_else(|error| panic!("{case}: {bug}: {error:?}"));
        }
        assert_eq!(port.seen(), ["tools/call anon", "tools/call 1"], "{case}");
    }
}

#[test]
fn the_extension_is_declared_for_the_oauth_server_only() {
    let capabilities = |request: &McpRequestCapture| {
        request.json()["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"].clone()
    };
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("call");
    for request in mcp.requests().iter().filter(|r| r.method == "POST") {
        assert_eq!(
            capabilities(request),
            json!({"extensions": {"io.modelcontextprotocol/oauth-client-credentials": {}}})
        );
    }
    // A server without OAuth stays byte-identical (D-23-1-20 A).
    let plain = ConformantMcp::start(McpEra::Modern, Some("static-bearer"));
    let static_transport = StreamableHttpTransport::new(
        policed(IoSubsystemAdapter::new()),
        plain.url().to_owned(),
        Some("static-bearer".into()),
    );
    call(&static_transport).expect("static bearer");
    assert_eq!(capabilities(&plain.requests()[0]), json!({}));
}

// ---------------------------------------------------------------- AC2

#[test]
fn a_token_never_reaches_another_server_across_expiry_and_renewal() {
    let clock = ManualClock::new();
    let (mcp_a, auth_a) = pair(McpEra::Modern, "tokA-");
    let (mcp_b, auth_b) = pair(McpEra::Modern, "tokB-");
    for auth in [&auth_a, &auth_b] {
        auth.set_token_mode(TokenMode::Issue {
            expires_in: Some(100),
        });
    }
    let a = transport(&mcp_a, &auth_a, McpServer::Web, &clock);
    let b = transport(&mcp_b, &auth_b, McpServer::Arxiv, &clock);

    let first = [call(&a), call(&b), call(&a), call(&b)];
    clock.advance(91); // past both renewal points (100 - 10)
    let renewed = [call(&a), call(&b)];
    mcp_a.revoke_token("tokA-2");
    let revoked = [call(&a), call(&b)];

    for (mcp, prefix) in [(&mcp_a, "tokA-"), (&mcp_b, "tokB-")] {
        for request in mcp.requests() {
            let who = authorization(&request);
            assert!(
                who == "anon" || who.starts_with(prefix),
                "{prefix}: a request carried {who}"
            );
        }
    }
    for result in first.into_iter().chain(renewed).chain(revoked) {
        result.expect("each independently authorized call succeeds");
    }
    assert_eq!(auth_a.token_requests().len(), 3, "tokA-1, tokA-2, tokA-3");
    assert_eq!(auth_b.token_requests().len(), 2);
    for (mcp, auth) in [(&mcp_a, &auth_a), (&mcp_b, &auth_b)] {
        for request in auth.token_requests() {
            assert_eq!(
                form_value(&request, "resource").as_deref(),
                Some(mcp.url()),
                "each token request names its own server"
            );
        }
    }
}

#[test]
fn only_the_mcp_endpoint_sees_the_token_and_only_the_token_endpoint_the_secret() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new())).expect("call");
    for request in auth.requests() {
        let kind = request.header("authorization").unwrap_or_default();
        assert!(!kind.starts_with("Bearer"), "no bearer reaches the AS");
        assert_eq!(
            kind.starts_with("Basic"),
            request.method == "POST" && request.path == "/token",
            "the secret reaches the token endpoint and nothing else"
        );
    }
    for request in mcp.requests() {
        let kind = request.header("authorization").unwrap_or_default();
        assert!(
            !kind.starts_with("Basic"),
            "no secret reaches the MCP server"
        );
        if request.method == "GET" {
            assert_eq!(request.header("authorization"), None, "no token on a GET");
        }
    }
}

#[test]
fn a_binding_that_does_not_hold_is_refused_before_any_secret_is_sent() {
    // (setup, expected code)
    type Break = Box<dyn Fn(&ConformantMcp, &OAuthFixture)>;
    let cases: Vec<(&str, Break, &str)> = vec![
        (
            "the PRM lacks the pinned issuer",
            Box::new(|mcp, auth| {
                let other = json!({"resource": mcp.url(),
                    "authorization_servers": [format!("{}/", auth.issuer()), "https://other.test"]});
                mcp.set_document(PRM_PATH, "200 OK", &other.to_string());
            }),
            "oauth_issuer_not_advertised",
        ),
        (
            "the PRM names another resource (a trailing slash)",
            Box::new(|mcp, auth| {
                let other = json!({"resource": format!("{}/", mcp.url()),
                    "authorization_servers": [auth.issuer()]});
                mcp.set_document(PRM_PATH, "200 OK", &other.to_string());
            }),
            "oauth_resource_mismatch",
        ),
        (
            "the metadata issuer differs by a trailing slash",
            Box::new(|_, auth| {
                let doc = json!({"issuer": format!("{}/", auth.issuer()), "token_endpoint": auth.token_endpoint()});
                auth.set_document(AS_META, HttpAnswer::new("200 OK", &doc.to_string()));
            }),
            "oauth_issuer_mismatch",
        ),
        (
            "the metadata issuer differs by case",
            Box::new(|_, auth| {
                let doc = json!({"issuer": auth.issuer().replace("http://", "HTTP://"), "token_endpoint": auth.token_endpoint()});
                auth.set_document(AS_META, HttpAnswer::new("200 OK", &doc.to_string()));
            }),
            "oauth_issuer_mismatch",
        ),
        (
            "the metadata names another host",
            Box::new(|_, auth| {
                let doc = json!({"issuer": "http://127.0.0.2:1", "token_endpoint": auth.token_endpoint()});
                auth.set_document(AS_META, HttpAnswer::new("200 OK", &doc.to_string()));
            }),
            "oauth_issuer_mismatch",
        ),
        (
            "the metadata lists methods without client_secret_basic",
            Box::new(|_, auth| {
                let doc = json!({"issuer": auth.issuer(), "token_endpoint": auth.token_endpoint(),
                    "token_endpoint_auth_methods_supported": ["client_secret_post", "private_key_jwt"]});
                auth.set_document(AS_META, HttpAnswer::new("200 OK", &doc.to_string()));
            }),
            "oauth_auth_method_unsupported",
        ),
        (
            "the metadata declares null auth methods",
            Box::new(|_, auth| {
                let doc = json!({"issuer": auth.issuer(), "token_endpoint": auth.token_endpoint(),
                    "token_endpoint_auth_methods_supported": null});
                auth.set_document(AS_META, HttpAnswer::new("200 OK", &doc.to_string()));
            }),
            "oauth_response_malformed",
        ),
    ];
    for (label, breakage, expected) in cases {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        breakage(&mcp, &auth);
        let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
        assert_eq!(code(result), expected, "{label}");
        assert!(
            auth.token_requests().is_empty(),
            "{label}: a secret was sent"
        );
        assert!(
            mcp.requests().iter().all(|r| authorization(r) == "anon"),
            "{label}: a token was sent"
        );
    }
}

// ---------------------------------------------------------------- AC3

#[test]
fn the_oauth_error_text_is_a_code_and_the_server_config_is_not_in_it() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    // A token endpoint that answers with the client secret and a token in its body.
    auth.set_token_mode(TokenMode::Answer(HttpAnswer::new(
        "400 Bad Request",
        r#"{"error":"invalid_client","error_description":"echo canary-secret-23-1 tok-LEAK"}"#,
    )));
    let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
    let error = result.expect_err("the token endpoint refused");
    let shown = format!("{error} {error:?}");
    assert_eq!(shown, "oauth_token_refused OAuth(TokenRefused)");
}

/// The Spirit-facing surfaces of a governed MCP call: the response, the error, the journal.
#[test]
fn a_token_and_a_secret_appear_in_no_row_response_or_error() {
    const TOKEN_PREFIX: &str = "CANARY-TOKEN-23-1-";
    const PID: u32 = 231;
    init_monotonic_base();
    let clock = ManualClock::new();
    let (mcp_a, auth_a) = pair(McpEra::Modern, TOKEN_PREFIX);
    auth_a.set_token_mode(TokenMode::Issue {
        expires_in: Some(100),
    });
    let (mcp_b, auth_b) = pair(McpEra::Modern, "tokB-");
    let client_for = |transport: StreamableHttpTransport, name: &str| {
        let entry = McpServerEntry {
            name: name.into(),
            transport: McpTransportId::StreamableHttp,
            fallback_transport: None,
        };
        McpClientImpl::new(
            BTreeMap::from([(
                McpTransportId::StreamableHttp,
                Arc::new(transport) as Arc<dyn McpTransport>,
            )]),
            McpTransportId::StreamableHttp,
            BTreeMap::from([(name.to_owned(), entry)]),
        )
        .expect("a client")
    };
    let client_a = Arc::new(client_for(
        transport(&mcp_a, &auth_a, McpServer::Web, &clock),
        "web",
    ));

    // The governed path: capability check, the call, the Transparency Log row.
    let policy = Arc::new(PolicyTable::new());
    let mut admitted = PolicyTableInner::default();
    admitted.manifest_scopes.insert(
        PID,
        ManifestCapabilityScope {
            scopes: vec![Scope::McpCall {
                server: "web".into(),
                tool: "search".into(),
            }],
            declared_tier: SandboxTier(0),
            trust_tier: TrustTier::Verified,
        },
    );
    policy.update(admitted);
    let (audit_tx, _audit_rx) = maos_kernel_core::capability::cap_audit::channel();
    let memory = Arc::new(WorkingMemoryStore::new());
    let capability = Arc::new(CapabilityRegistryAdapter::new(
        Arc::new(RingCryptoProvider),
        Ed25519SigningKey::new([0x23; 32]),
        0x23_01,
        policy,
        audit_tx,
        maos_kernel_core::capability::cap_quota::CapQuotaTracker::new(),
        Arc::clone(&memory),
        Arc::new(TelemetryStreamAdapter::default()),
    ));
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x23_01));
    let governed = |client: Arc<McpClientImpl>| {
        McpClientAdapter::new(
            client,
            Arc::clone(&capability),
            Arc::clone(&log),
            Arc::new(IacRtMetrics::new()),
        )
    };
    let adapter = governed(Arc::clone(&client_a));
    let token = || {
        capability
            .issue_with_mediation(
                PID,
                Scope::McpCall {
                    server: "web".into(),
                    tool: "search".into(),
                },
                60,
                [0; 32],
                IntentClass::Standard,
            )
            .expect("a capability token")
    };

    let mut surfaces = Vec::new();
    // success, a 401-driven renewal and an expiry-driven renewal
    let first = adapter
        .call(&token(), "web", "search", json!({"query": "q1"}))
        .expect("success");
    surfaces.push(format!("{first:?}"));
    mcp_a.revoke_token(&format!("{TOKEN_PREFIX}1"));
    let renewed = adapter
        .call(&token(), "web", "search", json!({"query": "q2"}))
        .expect("renewal");
    surfaces.push(format!("{renewed:?}"));
    clock.advance(91);
    let expired = adapter
        .call(&token(), "web", "search", json!({"query": "q3"}))
        .expect("expiry renewal");
    surfaces.push(format!("{expired:?}"));

    let mut failures = Vec::new();
    let mut record = |adapter: &McpClientAdapter, expected: &str| {
        let refusal = adapter
            .call(&token(), "web", "search", json!({"query": "fail"}))
            .expect_err("the governed call must refuse");
        if expected == "oauth_credential_reflected" {
            assert!(matches!(
                refusal,
                maos_domain::ports::mcp::McpError::CredentialReflected
            ));
        }
        let shown = format!("{refusal:?} {refusal}");
        assert!(
            !shown.contains("CANARY-TOKEN") && !shown.contains("canary-secret"),
            "a credential reached the governed consumer",
        );
        assert!(
            shown.contains(expected),
            "the governed call must refuse with {expected}"
        );
        failures.push(shown);
    };
    let token_text = format!("{TOKEN_PREFIX}3");
    for (status, response) in [
        (
            "200 OK",
            json!({"jsonrpc":"2.0","id":1,"result":{"content":token_text.as_str()}}).to_string(),
        ),
        (
            "200 OK",
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"error":{{"code":-32600,"message":"\u0043{}"}}}}"#,
                &token_text[1..]
            ),
        ),
        ("502 Bad Gateway", token_text.clone()),
    ] {
        mcp_a.set_forced(Some((status, response)));
        record(&adapter, "oauth_credential_reflected");
    }
    mcp_a.set_forced(None);
    let authorized = mcp_a.requests();
    assert_eq!(
        authorized
            .iter()
            .rev()
            .take(3)
            .filter(|request| authorization(request) == token_text)
            .count(),
        3,
        "the three resource refusals followed actual credential delivery",
    );
    auth_a.set_token_mode(TokenMode::Answer(HttpAnswer::new(
        "400 Bad Request",
        &format!(r#"{{"error":"invalid_client","echo":"{SECRET} {TOKEN_PREFIX}9"}}"#),
    )));
    mcp_a.revoke_token(&format!("{TOKEN_PREFIX}2"));
    mcp_a.revoke_token(&format!("{TOKEN_PREFIX}3"));
    clock.advance(1_000);
    record(&adapter, "oauth_token_refused");
    auth_a.set_token_mode(TokenMode::Answer(HttpAnswer::new(
        "200 OK",
        &format!(r#"{{"access_token":"{TOKEN_PREFIX}bad token","token_type":"Bearer"}}"#),
    )));
    record(&adapter, "oauth_response_malformed");
    auth_a.set_document(
        AS_META,
        HttpAnswer::new("200 OK", r#"{"issuer":"http://other.test"}"#),
    );
    let refused = client_for(transport(&mcp_a, &auth_a, McpServer::Web, &clock), "web");
    record(&governed(Arc::new(refused)), "oauth_issuer_mismatch");
    let dead = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    mcp_a.set_document(
        PRM_PATH,
        "200 OK",
        &json!({"resource": mcp_a.url(), "authorization_servers": [dead]}).to_string(),
    );
    let down = client_for(
        transport_with(mcp_a.url(), &dead, McpServer::Web, wiring(&clock)),
        "web",
    );
    record(&governed(Arc::new(down)), "oauth_token_unavailable");
    mcp_b.reject_every_token(true);
    let b = client_for(transport(&mcp_b, &auth_b, McpServer::Arxiv, &clock), "web");
    record(&governed(Arc::new(b)), "oauth_token_rejected");

    let rows = log
        .query_frames(FrameFilter::default())
        .expect("the journal");
    assert_eq!(
        rows.iter()
            .filter(|row| row.kind == FrameKind::McpInvocation)
            .count(),
        3,
        "one McpInvocation row per successful delivery",
    );
    surfaces.extend(
        rows.iter()
            .map(|row| String::from_utf8_lossy(&row.payload_redacted).into_owned()),
    );
    surfaces.push(format!("{rows:?}"));
    surfaces.push(format!("{memory:?}"));
    surfaces.extend(failures);
    for surface in &surfaces {
        assert!(
            ![
                "CANARY-TOKEN",
                "canary-secret",
                "distinct-canary",
                "tokB-",
                "bad token"
            ]
            .into_iter()
            .any(|canary| surface.contains(canary)),
            "a credential reached a Spirit-visible surface",
        );
    }
    for (fixture, secret) in [(&auth_a, SECRET), (&auth_b, OTHER_SECRET)] {
        for request in fixture.token_requests() {
            let credentials = basic_credentials(&request);
            assert!(
                credentials.0 == CLIENT_ID && credentials.1 == secret,
                "wrong client credential"
            );
            let header = request.header("authorization").unwrap();
            assert!(surfaces
                .iter()
                .all(|surface| !surface.contains(header.strip_prefix("Basic ").unwrap())));
        }
    }
    let captures = mcp_b.requests();
    assert!(captures.iter().all(|request| {
        let credential = authorization(request);
        credential == "anon" || credential.starts_with("tokB-")
    }));
}

#[test]
fn daemon_stderr_and_persisted_spirit_surfaces_do_not_echo_oauth_credentials() {
    use std::process::{Command, Stdio};
    use std::time::Instant;

    const TOKEN_PREFIX: &str = "DAEMON-OAUTH-CANARY-";
    let (mcp, auth) = pair(McpEra::Modern, TOKEN_PREFIX);
    let live_token = format!("{TOKEN_PREFIX}1");
    mcp.set_forced(Some((
        "200 OK",
        json!({"jsonrpc":"2.0","id":1,"error":{"code":-32600,"message":live_token.as_str()}})
            .to_string(),
    )));
    let unconfigured = ConformantMcp::start(McpEra::Modern, Some("static-canary-no-fallback"));
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let stdout = root.join("daemon.stdout");
    let stderr = root.join("daemon.stderr");
    let mut daemon = Command::new(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos")))
        .args(["run", "spirits/butler/manifest.toml", "--live", "--once"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root)
        .env("MAOS_HOME", root)
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("MAOS_SECRETS_BACKEND", "env")
        .env("MAOS_OLLAMA_URL", "skip")
        .env("MAOS_MCP_CALENDAR_URI", mcp.url())
        .env(
            "MAOS_OUTBOUND_PRIVATE",
            [mcp.url(), auth.issuer(), unconfigured.url()]
                .map(maos_journey_test::loopback_declaration)
                .join(","),
        )
        .env(env_name(McpServer::Calendar, "ISSUER"), auth.issuer())
        .env(env_name(McpServer::Calendar, "CLIENT_ID"), CLIENT_ID)
        .env(env_name(McpServer::Calendar, "CLIENT_SECRET"), SECRET)
        .env("MAOS_MCP_SLACK_URI", unconfigured.url())
        .env("MAOS_MCP_SLACK_BEARER", "static-canary-no-fallback")
        .env(env_name(McpServer::Slack, "CLIENT_SECRET"), OTHER_SECRET)
        .stdout(Stdio::from(std::fs::File::create(&stdout).unwrap()))
        .stderr(Stdio::from(std::fs::File::create(&stderr).unwrap()))
        .spawn()
        .expect("spawn the daemon");
    let deadline = Instant::now() + Duration::from_secs(45);
    while daemon.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            daemon.kill().unwrap();
            daemon.wait().unwrap();
            panic!("daemon did not finish its live pass");
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let stderr = std::fs::read_to_string(stderr).unwrap();
    assert!(stderr.contains("butler live MCP port wired"));
    assert!(
        stderr.contains("oauth_config_incomplete"),
        "the actual root refuses secret-only intent"
    );
    assert!(
        unconfigured.requests().is_empty(),
        "the configured static fallback was not used"
    );
    assert_eq!(auth.token_requests().len(), 1);
    let requests = auth.token_requests();
    let credential = basic_credentials(&requests[0]);
    assert!(
        credential.0 == CLIENT_ID && credential.1 == SECRET,
        "environment lost credential bytes"
    );
    assert!(mcp
        .requests()
        .iter()
        .any(|request| authorization(request) == live_token));
    let basic = requests[0]
        .header("authorization")
        .unwrap()
        .strip_prefix("Basic ")
        .unwrap();

    assert!(
        root.join("audit/transparency.sqlite").is_file(),
        "the real daemon journal exists"
    );
    assert_no_canaries(
        root,
        &[TOKEN_PREFIX, SECRET.trim(), OTHER_SECRET.trim(), basic],
    );
}

const DAEMON_CANARY: &str = "DAEMON-OAUTH-CANARY-";

/// Fails when any file under `path` holds one of `canaries`.
fn assert_no_canaries(path: &std::path::Path, canaries: &[&str]) {
    for entry in std::fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            assert_no_canaries(&entry.path(), canaries);
        } else if kind.is_file() {
            let bytes = std::fs::read(entry.path()).unwrap();
            for canary in canaries {
                assert!(
                    !bytes
                        .windows(canary.len())
                        .any(|window| window == canary.as_bytes()),
                    "credential found in a daemon output or persisted file: {}",
                    entry.path().display(),
                );
            }
        }
    }
}

/// One finished `maos run --live --once` with the audit signing key configured: the daemon
/// child gets `MAOS_AUDIT_KEY` pointing at a fixture 0600 hex seed (a fixed, benign value).
struct DaemonRun {
    stderr: String,
    home: tempfile::TempDir,
    _keys: tempfile::TempDir,
}

fn run_daemon(mcp: &ConformantMcp, auth: &OAuthFixture) -> DaemonRun {
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let keys = tempfile::tempdir().unwrap();
    let key = keys.path().join("audit-signing.key");
    std::fs::write(&key, "23".repeat(32)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let stderr = root.join("daemon.stderr");
    let mut daemon = Command::new(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos")))
        .args(["run", "spirits/butler/manifest.toml", "--live", "--once"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root)
        .env("MAOS_HOME", root)
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("MAOS_AUDIT_KEY", &key)
        .env("MAOS_SECRETS_BACKEND", "env")
        .env("MAOS_OLLAMA_URL", "skip")
        .env("MAOS_MCP_CALENDAR_URI", mcp.url())
        .env(
            "MAOS_OUTBOUND_PRIVATE",
            [mcp.url(), auth.issuer()]
                .map(maos_journey_test::loopback_declaration)
                .join(","),
        )
        .env(env_name(McpServer::Calendar, "ISSUER"), auth.issuer())
        .env(env_name(McpServer::Calendar, "CLIENT_ID"), CLIENT_ID)
        .env(env_name(McpServer::Calendar, "CLIENT_SECRET"), SECRET)
        .stdout(Stdio::null())
        .stderr(Stdio::from(std::fs::File::create(&stderr).unwrap()))
        .spawn()
        .expect("spawn the daemon");
    let deadline = Instant::now() + Duration::from_secs(45);
    while daemon.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            daemon.kill().unwrap();
            daemon.wait().unwrap();
            panic!("daemon did not finish its live pass");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let stderr = std::fs::read_to_string(stderr).unwrap();
    assert!(stderr.contains("butler live MCP port wired"), "{stderr}");
    DaemonRun {
        stderr,
        home,
        _keys: keys,
    }
}

impl DaemonRun {
    fn fetch_failure(&self) -> &str {
        self.stderr
            .lines()
            .find(|line| line.contains("calendar MCP fetch failed"))
            .unwrap_or_else(|| panic!("no calendar fetch failure line: {}", self.stderr))
    }

    /// Whole stderr, every persisted file, and the reopened journal's rows hold no canary.
    /// Returns the journal's `McpInvocation` row count; the journal itself must not be empty.
    fn assert_clean(&self, auth: &OAuthFixture) -> usize {
        let requests = auth.token_requests();
        let basic = requests[0]
            .header("authorization")
            .unwrap()
            .strip_prefix("Basic ")
            .unwrap()
            .to_owned();
        let canaries = [DAEMON_CANARY, SECRET.trim(), basic.as_str()];
        for canary in canaries {
            assert!(!self.stderr.contains(canary), "a credential reached stderr");
        }
        assert_no_canaries(self.home.path(), &canaries);

        let database = self.home.path().join("audit/transparency.sqlite");
        assert!(database.is_file(), "the real daemon journal exists");
        let rows = TransparencyLogAdapter::open(&database, 0x23_01)
            .expect("reopen the daemon journal")
            .query_frames(FrameFilter::default())
            .expect("the daemon journal rows");
        assert!(!rows.is_empty(), "the keyed daemon journaled nothing");
        for row in &rows {
            let shown = format!("{row:?}");
            let payload = String::from_utf8_lossy(&row.payload_redacted);
            for canary in canaries {
                assert!(
                    !shown.contains(canary) && !payload.contains(canary),
                    "a credential reached a journal row"
                );
            }
        }
        rows.iter()
            .filter(|row| row.kind == FrameKind::McpInvocation)
            .count()
    }
}

/// With the audit key configured, the real daemon journals the delivered invocation and no
/// credential reaches stderr, any persisted file or any journal row.
#[test]
fn a_keyed_daemon_journals_its_mcp_invocation_without_any_credential() {
    let (mcp, auth) = pair(McpEra::Modern, DAEMON_CANARY);
    let run = run_daemon(&mcp, &auth);
    assert_eq!(auth.token_requests().len(), 1);
    assert!(
        run.assert_clean(&auth) >= 1,
        "a delivered MCP call writes an McpInvocation row: {}",
        run.stderr
    );
}

/// The typed `oauth_insufficient_scope` reaches the REAL daemon: `maos run --live --once`
/// (the same spawn as above, audit key included) against a protected calendar server, and
/// the Butler's own `calendar MCP fetch failed` line on stderr carries it through the kernel
/// adapter and `LiveButlerMcpPort`. The unrelated-header and no-challenge variants must not
/// carry it. A refused call is never delivered, so no `McpInvocation` row exists for it.
#[test]
fn the_daemon_reports_insufficient_scope_typed_for_a_real_challenge_only() {
    for refusal in [
        InitializeRefusal::InsufficientScope,
        InitializeRefusal::UnrelatedHeader,
        InitializeRefusal::NoChallenge,
    ] {
        let (mcp, auth) = pair(McpEra::Legacy, DAEMON_CANARY);
        mcp.forbid_initialize(Some(refusal));
        let run = run_daemon(&mcp, &auth);
        let line = run.fetch_failure();
        assert_eq!(
            auth.token_requests().len(),
            1,
            "{refusal:?}: no token replay"
        );
        match refusal {
            InitializeRefusal::InsufficientScope => assert!(
                line.contains("oauth_insufficient_scope"),
                "the typed code must reach the daemon: {line}"
            ),
            _ => assert!(
                !line.contains("oauth_insufficient_scope") && line.contains("403"),
                "{refusal:?}: a plain 403, not the typed code: {line}"
            ),
        }
        assert_eq!(
            run.assert_clean(&auth),
            0,
            "{refusal:?}: a refused call is not journaled as delivered"
        );
    }

    // The modern tools/call 403 (the existing step-up fixture) is typed the same way.
    let (mcp, auth) = pair(McpEra::Modern, DAEMON_CANARY);
    mcp.require_scope_step_up(true);
    let run = run_daemon(&mcp, &auth);
    assert!(
        run.fetch_failure().contains("oauth_insufficient_scope"),
        "{}",
        run.stderr
    );
    assert_eq!(auth.token_requests().len(), 1, "no step-up token request");
    assert_eq!(
        run.assert_clean(&auth),
        0,
        "a refused call is not journaled"
    );
}

// ---------------------------------------------------------------- AC4

#[test]
fn a_401_without_oauth_configured_stays_unauthorized_and_makes_no_discovery() {
    let mcp = ConformantMcp::start(McpEra::Modern, Some("right-bearer"));
    let wrong = StreamableHttpTransport::new(
        policed(IoSubsystemAdapter::new()),
        mcp.url().to_owned(),
        Some("wrong-bearer".into()),
    );
    assert!(matches!(call(&wrong), Err(McpTransportError::Unauthorized)));
    assert_eq!(trace(&mcp.requests()), ["POST tools/call wrong-bearer"]);
}

// ---------------------------------------------------------------- AC5

/// A challenge whose `resource_metadata` is `url`: discovery refuses it with `expected`.
fn refused_challenge(
    url: &str,
    expected: &str,
    resolver: Vec<IpAddr>,
    target: &std::net::TcpListener,
) {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    mcp.require_oauth(
        "tok-",
        ChallengeStyle::Metadata {
            url: url.to_owned(),
            scope: None,
        },
    );
    let clock = ManualClock::new();
    let transport = transport_with(
        mcp.url(),
        auth.issuer(),
        McpServer::Web,
        Wiring {
            resolver: Fixed(resolver),
            timeouts: timeouts(),
            clock: clock.clone(),
            wait: Duration::from_secs(10),
        },
    );
    let result = call(&transport);
    assert_uncontacted(target);
    let error = result.expect_err("refused");
    let shown = format!("{error} {error:?}");
    for secret in ["QUERYCANARY", "USERINFOCANARY", "FRAGCANARY"] {
        assert!(!shown.contains(secret), "{url}: the error echoes {secret}");
    }
    assert_eq!(code::<()>(Err(error)), expected, "{url}");
    expect_unavailable_to_target(&auth);
    assert_eq!(trace(&mcp.requests()), ["POST tools/call anon"], "{url}");
}

fn assert_uncontacted(target: &std::net::TcpListener) {
    assert!(
        matches!(
            target.accept(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
        ),
        "the refused listener saw a connection"
    );
}

#[test]
fn a_challenge_url_the_policy_refuses_is_never_connected_to() {
    let target_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    target_listener.set_nonblocking(true).unwrap();
    let target = target_listener.local_addr().unwrap().port();
    let loopback = vec!["127.0.0.1".parse().unwrap()];
    for url in [
        "https://169.254.169.254/prm?token=QUERYCANARY".to_owned(),
        "https://10.0.0.5/prm".to_owned(),
        format!("https://localhost:{target}/prm"),
        format!("http://example.test:{target}/prm"),
        format!("http://user:USERINFOCANARY@127.0.0.1:{target}/prm"),
        format!("http://127.0.0.1:{target}/prm#FRAGCANARY"),
        "::::".to_owned(),
    ] {
        refused_challenge(
            &url,
            "oauth_url_refused",
            loopback.clone(),
            &target_listener,
        );
    }
}

#[test]
fn remote_and_mixed_cleartext_resource_configurations_are_refused_at_the_root() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    let settings = |issuer: &str| {
        read_settings(
            McpServer::Web,
            EnvReader {
                read: &|name| match name {
                    ISSUER => Some(issuer.into()),
                    ID => Some(CLIENT_ID.into()),
                    _ => None,
                },
                secret: SecretEnv::Absent,
            },
        )
        .unwrap()
        .unwrap()
    };
    let (host, port) = mcp.url().split_once("127.0.0.1:").unwrap();
    let named_http = format!("{host}localhost:{port}");
    let short_ip = format!("{host}127.1:{port}");
    let tls_mcp = mcp.url().replacen("http:", "https:", 1);
    for (uri, issuer) in [
        (named_http.as_str(), "https://as.maos.test"),
        (mcp.url(), "https://as.maos.test"),
        (tls_mcp.as_str(), auth.issuer()),
        (short_ip.as_str(), auth.issuer()),
        (named_http.as_str(), auth.issuer()),
    ] {
        assert!(matches!(
            build(
                policed(IoSubsystemAdapter::new()),
                uri,
                SECRET.to_owned(),
                &settings(issuer),
                wiring(&ManualClock::new()),
                &Declarations::default(),
            ),
            Err("oauth_config_invalid")
        ));
    }
    assert!(mcp.requests().is_empty());
    expect_unavailable_to_target(&auth);
}

#[test]
fn a_valid_https_configuration_does_not_admit_cleartext_discovery() {
    use maos_domain::ports::io_subsystem::{HttpExchange, IoError};

    // Isolate the MCP exchange so the production discovery policy is tested
    // without adding a fixture certificate to the daemon trust set.
    struct Challenge(String);
    impl IoSubsystemPort for Challenge {
        fn never_follows_redirects(&self) -> bool {
            true
        }
        fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
            panic!("the MCP resource port is not a discovery port")
        }
        fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
            panic!("the client requests the challenge header")
        }
        fn http_post_exchange(
            &self,
            url: &str,
            _: &[u8],
            headers: &[(&str, &str)],
            response_header: &str,
        ) -> Result<HttpExchange, IoError> {
            assert_eq!(url, "https://resource.maos.test/mcp");
            assert_eq!(response_header, "WWW-Authenticate");
            assert!(headers
                .iter()
                .all(|(name, _)| !name.eq_ignore_ascii_case("Authorization")));
            Ok(HttpExchange {
                status: 401,
                body: Vec::new(),
                header: Some(self.0.clone()),
            })
        }
    }

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let challenge = Challenge(format!(
        r#"Bearer resource_metadata = "http://{}/prm""#,
        listener.local_addr().unwrap()
    ));
    let settings = read_settings(
        McpServer::Web,
        EnvReader {
            read: &|name| match name {
                ISSUER => Some("https://authorization.maos.test".into()),
                ID => Some(CLIENT_ID.into()),
                _ => None,
            },
            secret: SecretEnv::Absent,
        },
    )
    .unwrap()
    .unwrap();
    let transport = build(
        policed(challenge),
        "https://resource.maos.test/mcp",
        SECRET.to_owned(),
        &settings,
        wiring(&ManualClock::new()),
        &Declarations::default(),
    )
    .expect("HTTPS pair is accepted");
    let result = call(&transport);
    assert_uncontacted(&listener);
    assert_eq!(code(result), "oauth_url_refused");
}

#[test]
fn a_token_endpoint_the_policy_refuses_receives_no_secret() {
    let target_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    target_listener.set_nonblocking(true).unwrap();
    let target = target_listener.local_addr().unwrap().port();
    for endpoint in [
        "https://169.254.169.254/token".to_owned(),
        "https://10.0.0.5/token".to_owned(),
        format!("https://localhost:{target}/token"),
        format!("http://example.test:{target}/token"),
        format!("http://user:USERINFOCANARY@127.0.0.1:{target}/token"),
        format!("http://127.0.0.1:{target}/token#FRAGCANARY"),
    ] {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        let doc = json!({"issuer": auth.issuer(), "token_endpoint": endpoint});
        auth.set_document(AS_META, HttpAnswer::new("200 OK", &doc.to_string()));
        let transport = transport_with(
            mcp.url(),
            auth.issuer(),
            McpServer::Web,
            Wiring {
                resolver: Fixed(vec!["127.0.0.1".parse().unwrap()]),
                timeouts: timeouts(),
                clock: ManualClock::new(),
                wait: Duration::from_secs(10),
            },
        );
        let result = call(&transport);
        assert_uncontacted(&target_listener);
        let error = result.expect_err("refused");
        assert!(
            !format!("{error} {error:?}").contains("USERINFOCANARY"),
            "{endpoint}"
        );
        assert_eq!(code::<()>(Err(error)), "oauth_url_refused", "{endpoint}");
        assert!(
            auth.token_requests().is_empty(),
            "{endpoint}: a secret left"
        );
    }
}

#[test]
fn a_redirect_is_never_followed_and_its_location_never_printed() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    // PRM: a 302 to the authorization server's host.
    mcp.set_redirect(PRM_PATH, &format!("{}/landing-prm", auth.base()));
    let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
    let error = result.expect_err("refused");
    assert!(!format!("{error:?}").contains("landing"));
    assert_eq!(code::<()>(Err(error)), "oauth_redirect_refused");
    assert!(
        auth.requests().is_empty(),
        "the Location was never requested"
    );

    // Metadata: a 302 to the MCP server.
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    auth.set_document(
        AS_META,
        HttpAnswer::redirect(&format!("{}/landing-meta", origin_of(&mcp))),
    );
    let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
    assert_eq!(code(result), "oauth_redirect_refused");
    assert!(mcp.requests().iter().all(|r| r.path != "/landing-meta"));

    // Token endpoint: a 302 to the MCP server.
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    auth.set_token_mode(TokenMode::Answer(HttpAnswer::redirect(&format!(
        "{}/landing-token",
        origin_of(&mcp)
    ))));
    let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
    assert_eq!(code(result), "oauth_redirect_refused");
    assert!(mcp.requests().iter().all(|r| r.path != "/landing-token"));
    assert_eq!(auth.token_requests().len(), 1, "one request, no follow");
}

// ---------------------------------------------------------------- AC6

#[test]
fn another_server_finishes_while_the_leader_and_waiter_are_pending() {
    const WAITER: &str = "same-resource-waiter";
    struct ObservedClock {
        clock: Arc<ManualClock>,
        entered: std::sync::mpsc::Sender<()>,
    }
    impl Clock for ObservedClock {
        fn now(&self) -> Duration {
            // OAuth reads its clock under the cell lock just before joining the flight.
            if std::thread::current().name() == Some(WAITER) {
                let _ = self.entered.send(());
            }
            self.clock.now()
        }
    }
    let (entered, joining) = std::sync::mpsc::channel();
    let clock = ManualClock::new();
    let (mcp_a, auth_a) = pair(McpEra::Modern, "tokA-");
    let (mcp_b, auth_b) = pair(McpEra::Modern, "tokB-");
    let wait = Duration::from_secs(15);
    let a = Arc::new(transport_with(
        mcp_a.url(),
        auth_a.issuer(),
        McpServer::Web,
        Wiring {
            resolver: NoLookup,
            timeouts: Timeouts {
                overall: Duration::from_secs(20),
                ..timeouts()
            },
            clock: Arc::new(ObservedClock {
                clock: clock.clone(),
                entered,
            }),
            wait,
        },
    ));
    let b = transport(&mcp_b, &auth_b, McpServer::Arxiv, &clock);

    auth_a.hold_token_endpoint();
    let first = {
        let a = Arc::clone(&a);
        std::thread::spawn(move || call(&a))
    };
    auth_a.wait_token_requests(1);

    let waiter = {
        let a = Arc::clone(&a);
        std::thread::Builder::new()
            .name(WAITER.into())
            .spawn(move || call(&a))
            .unwrap()
    };
    joining.recv_timeout(Duration::from_secs(5)).unwrap();
    call(&b).expect("B completes while A's token endpoint is held");
    assert!(
        !first.is_finished() && !waiter.is_finished(),
        "both A invocations are still pending"
    );
    assert_eq!(auth_a.token_requests().len(), 1);
    auth_a.release_token_endpoint();
    first
        .join()
        .unwrap()
        .expect("leader finishes after release");
    waiter.join().unwrap().expect("waiter shares the grant");
    assert_eq!(auth_a.token_requests().len(), 1);
}

#[test]
fn held_token_headers_and_body_both_fail_typed() {
    for held_body in [false, true] {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        if held_body {
            auth.set_token_mode(TokenMode::Answer(
                HttpAnswer::new(
                    "200 OK",
                    r#"{"access_token":"tok-1","token_type":"Bearer"}"#,
                )
                .with_held_body(),
            ));
        }
        let a = Arc::new(transport_with(
            mcp.url(),
            auth.issuer(),
            McpServer::Web,
            Wiring {
                timeouts: Timeouts {
                    overall: Duration::from_secs(2),
                    ..timeouts()
                },
                wait: Duration::from_millis(100),
                ..wiring(&ManualClock::new())
            },
        ));
        auth.hold_token_endpoint();
        let leader = {
            let a = Arc::clone(&a);
            std::thread::spawn(move || call(&a))
        };
        auth.wait_token_requests(1);
        assert_eq!(code(call(&a)), "oauth_token_unavailable");
        assert!(
            !leader.is_finished(),
            "the waiter reached its own shorter deadline"
        );
        assert_eq!(code(leader.join().unwrap()), "oauth_token_unavailable");
        assert_eq!(auth.token_body_was_held(), held_body);
        assert_eq!(auth.token_requests().len(), 1);
        auth.release_token_endpoint();
    }
}

#[test]
fn an_authorization_server_that_is_down_at_boot_recovers_without_a_restart() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    let transport = transport(&mcp, &auth, McpServer::Web, &ManualClock::new());
    assert!(auth.requests().is_empty(), "boot makes no request");

    // Discovery answers 503: typed, nothing cached.
    let healthy = auth.requests();
    drop(healthy);
    let doc = json!({"issuer": auth.issuer(), "token_endpoint": auth.token_endpoint()}).to_string();
    auth.set_document(AS_META, HttpAnswer::new("503 Service Unavailable", ""));
    assert_eq!(code(call(&transport)), "oauth_discovery_failed");
    // Metadata recovers, the token endpoint is down.
    auth.set_document(AS_META, HttpAnswer::new("200 OK", &doc));
    auth.set_token_mode(TokenMode::Answer(HttpAnswer::new(
        "503 Service Unavailable",
        "",
    )));
    assert_eq!(code(call(&transport)), "oauth_token_unavailable");
    // Everything recovers: the very next call succeeds, no rebuild.
    auth.set_token_mode(TokenMode::Issue { expires_in: None });
    call(&transport).expect("the first call after recovery succeeds");

    // A port nobody listens on: connection refused is typed too.
    let dead = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    mcp.set_document(
        PRM_PATH,
        "200 OK",
        &json!({"resource": mcp.url(), "authorization_servers": [dead]}).to_string(),
    );
    let down = transport_with(
        mcp.url(),
        &dead,
        McpServer::Web,
        wiring(&ManualClock::new()),
    );
    assert_eq!(code(call(&down)), "oauth_token_unavailable");
    assert!(auth.requests().is_empty());
}

#[test]
fn a_revoked_token_is_renewed_once_and_a_rejecting_server_is_not_looped() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    let transport = transport(&mcp, &auth, McpServer::Web, &ManualClock::new());
    call(&transport).expect("first call");
    mcp.revoke_token("tok-1");
    call(&transport).expect("revoked: renewed once, retried once");
    assert_eq!(auth.token_requests().len(), 2);
    assert_eq!(
        trace(&mcp.requests())[3..],
        [
            "POST tools/call tok-1".to_owned(),
            "POST tools/call tok-2".to_owned(),
        ],
        "the revoked token is rejected once, then exactly one retry with the new token, no discovery"
    );

    // A server that rejects every token: one retry, then typed, no loop.
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    mcp.reject_every_token(true);
    let transport = self::transport(&mcp, &auth, McpServer::Web, &ManualClock::new());
    assert_eq!(code(call(&transport)), "oauth_token_rejected");
    assert_eq!(auth.token_requests().len(), 1);
    assert_eq!(mcp_posts(&mcp), 2, "the unauthenticated try and ONE retry");
    // The rejected token was fresh: discovery is dropped, the next call starts from the 401.
    assert_eq!(code(call(&transport)), "oauth_token_rejected");
    assert_eq!(auth.token_requests().len(), 2);
    assert_eq!(mcp_posts(&mcp), 4);
    let prm_gets = trace(&mcp.requests())
        .iter()
        .filter(|line| line.starts_with("GET"))
        .count();
    assert_eq!(
        prm_gets, 2,
        "the PRM was fetched again after a fresh token was rejected"
    );
}

#[test]
fn the_modern_probe_and_legacy_initialize_share_the_retry_budget() {
    let (mcp, auth) = pair(McpEra::Legacy, "tok-");
    mcp.reject_initialize();
    let transport = transport(&mcp, &auth, McpServer::Web, &ManualClock::new());
    assert_eq!(code(call(&transport)), "oauth_token_rejected");
    assert_eq!(
        auth.token_requests().len(),
        1,
        "initialize never gets a new retry"
    );
    assert_eq!(
        trace(&mcp.requests()),
        [
            "POST tools/call anon",
            "GET /.well-known/oauth-protected-resource/mcp",
            "POST tools/call tok-1",
            "POST initialize tok-1",
        ]
    );
}

#[test]
fn a_401_after_proactive_renewal_rediscovers_at_the_advertised_url() {
    let clock = ManualClock::new();
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    auth.set_token_mode(TokenMode::Issue {
        expires_in: Some(100),
    });
    let transport = transport(&mcp, &auth, McpServer::Web, &clock);
    call(&transport).unwrap();
    let new_prm = "/replacement-prm";
    mcp.require_oauth(
        "tok-",
        ChallengeStyle::Metadata {
            url: format!("{}{new_prm}", origin_of(&mcp)),
            scope: None,
        },
    );
    mcp.set_document(new_prm, "200 OK", &prm_json(&mcp, auth.issuer(), &[]));
    mcp.revoke_token("tok-2");
    clock.advance(91);
    call(&transport).expect("the replacement discovery yields token 3");
    assert!(mcp.requests().iter().any(|request| request.path == new_prm));
    assert_eq!(auth.token_requests().len(), 3);
}

#[test]
fn expiry_renews_before_sending_and_a_token_without_expires_in_lives_until_a_401() {
    let clock = ManualClock::new();
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    auth.set_token_mode(TokenMode::Issue {
        expires_in: Some(100),
    });
    let transport = transport(&mcp, &auth, McpServer::Web, &clock);
    call(&transport).expect("first");
    clock.advance(89); // 100 - min(60, 10) = 90 is the renewal point
    call(&transport).expect("still cached");
    assert_eq!(auth.token_requests().len(), 1);
    clock.advance(1);
    call(&transport).expect("renewed first");
    assert_eq!(auth.token_requests().len(), 2);
    let lines = trace(&mcp.requests());
    assert_eq!(
        lines.last().map(String::as_str),
        Some("POST tools/call tok-2"),
        "sent with the renewed token"
    );
    assert_eq!(
        lines.iter().filter(|l| l.ends_with("anon")).count(),
        1,
        "no further 401 round trip"
    );

    // No expires_in: the token is used until the server says 401.
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    let transport = self::transport(&mcp, &auth, McpServer::Web, &clock);
    call(&transport).expect("first");
    clock.advance(10_000_000);
    call(&transport).expect("still the same token");
    assert_eq!(auth.token_requests().len(), 1);
    mcp.revoke_token("tok-1");
    call(&transport).expect("a 401 renews it");
    assert_eq!(auth.token_requests().len(), 2);
}

#[test]
fn an_insufficient_scope_answer_aborts_without_a_token_request() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    let transport = transport(&mcp, &auth, McpServer::Web, &ManualClock::new());
    call(&transport).expect("first");
    mcp.require_scope_step_up(true);
    assert_eq!(code(call(&transport)), "oauth_insufficient_scope");
    assert_eq!(auth.token_requests().len(), 1, "no step-up request");
}

#[test]
fn malformed_answers_are_refused_typed_and_no_authorized_request_follows() {
    let oversized_token = format!(
        r#"{{"access_token":"{}","token_type":"Bearer"}}"#,
        "a".repeat(16 * 1024 + 1)
    );
    let over_cap = format!(r#"{{"pad":"{}"}}"#, "a".repeat(64 * 1024 + 1));
    let token_answers = [
        r#"{"token_type":"Bearer"}"#.to_owned(),
        r#"{"access_token":"t","token_type":"mac"}"#.to_owned(),
        r#"{"access_token":"t"}"#.to_owned(),
        "not json".to_owned(),
        r#"{"access_token":"has space","token_type":"Bearer"}"#.to_owned(),
        r#"{"access_token":"caf\u00e9","token_type":"Bearer"}"#.to_owned(),
        r#"{"access_token":"t","token_type":"Bearer","expires_in":"soon"}"#.to_owned(),
        r#"{"access_token":"t","token_type":"Bearer","expires_in":0}"#.to_owned(),
        r#"{"access_token":"t","token_type":"Bearer","expires_in":18446744073709551615}"#
            .to_owned(),
        oversized_token,
        over_cap.clone(),
    ];
    for body in token_answers {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        auth.set_token_mode(TokenMode::Answer(HttpAnswer::new("200 OK", &body)));
        let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
        assert_eq!(code(result), "oauth_response_malformed", "{:.60}", body);
        assert!(mcp.requests().iter().all(|r| authorization(r) == "anon"));
    }
    // A PRM and a metadata document over the 64 KiB cap.
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    mcp.set_document(PRM_PATH, "200 OK", &over_cap);
    let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
    assert_eq!(code(result), "oauth_response_malformed");
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    auth.set_document(AS_META, HttpAnswer::new("200 OK", &over_cap));
    let result = call(&transport(&mcp, &auth, McpServer::Web, &ManualClock::new()));
    assert_eq!(code(result), "oauth_response_malformed");
    assert!(auth.token_requests().is_empty());
}

// ---------------------------------------------------------------- AC7

struct Store(Vec<(SecretKey, &'static str)>);

impl SecretStore for Store {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretStoreError> {
        Ok(self
            .0
            .iter()
            .find(|(known, _)| *known == key)
            .map(|(_, value)| (*value).to_owned()))
    }
    fn put(&self, _key: SecretKey, _value: &str) -> Result<(), SecretStoreError> {
        Ok(())
    }
    fn delete(&self, _key: SecretKey) -> Result<SecretDeleteStatus, SecretStoreError> {
        Ok(SecretDeleteStatus::Absent)
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

struct Broken;

impl SecretStore for Broken {
    fn get(&self, _key: SecretKey) -> Result<Option<String>, SecretStoreError> {
        Err(SecretStoreError::Unavailable("canary-store-text".into()))
    }
    fn put(&self, _key: SecretKey, _value: &str) -> Result<(), SecretStoreError> {
        Ok(())
    }
    fn delete(&self, _key: SecretKey) -> Result<SecretDeleteStatus, SecretStoreError> {
        Ok(SecretDeleteStatus::Absent)
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

/// `Err(code)` as the composition root sees it; `Ok(true)` OAuth transport, `Ok(false)` static.
fn wired(
    secrets: &dyn SecretStore,
    has_bearer: bool,
    vars: &[(&str, &str)],
) -> Result<bool, &'static str> {
    let env: BTreeMap<String, String> = vars
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let io = policed(IoSubsystemAdapter::new());
    wire(
        &io,
        secrets,
        McpServer::Web,
        "https://mcp.example/mcp",
        has_bearer,
        EnvReader {
            read: &|name| {
                assert_ne!(name, SECRET_ENV, "presence does not read the secret");
                env.get(name).map(|value| value.as_str().into())
            },
            secret: env.get(SECRET_ENV).map_or(SecretEnv::Absent, |value| {
                if value.is_empty() {
                    SecretEnv::Invalid
                } else {
                    SecretEnv::Present
                }
            }),
        },
        &Declarations::default(),
    )
    .map(|transport| transport.is_some())
}

const ISSUER: &str = "MAOS_MCP_WEB_OAUTH_ISSUER";
const ID: &str = "MAOS_MCP_WEB_OAUTH_CLIENT_ID";
const PRIVATE: &str = "MAOS_MCP_WEB_OAUTH_ALLOW_PRIVATE";
const SECRET_ENV: &str = "MAOS_MCP_WEB_OAUTH_CLIENT_SECRET";

#[test]
fn a_bearer_and_oauth_together_leave_the_server_unconfigured() {
    let store = Store(vec![
        (SecretKey::McpBearer(McpServer::Web), "static-bearer"),
        (SecretKey::McpClientSecret(McpServer::Web), "the-secret"),
    ]);
    let vars = [(ISSUER, "https://as.example"), (ID, "client")];
    assert_eq!(wired(&store, true, &vars), Err("oauth_bearer_conflict"));
    // Only the secret store's bearer decides, never a value in a message.
    assert_eq!(wired(&store, false, &vars), Ok(true));
}

#[test]
fn incomplete_or_invalid_oauth_configuration_refuses_that_server_with_a_code() {
    let secret = Store(vec![(SecretKey::McpClientSecret(McpServer::Web), "s")]);
    let none = Store(vec![]);
    let full = [(ISSUER, "https://as.example"), (ID, "client")];
    assert_eq!(wired(&none, false, &full), Err("oauth_config_incomplete"));
    assert_eq!(
        wired(&secret, false, &[(ISSUER, "https://as.example")]),
        Err("oauth_config_incomplete")
    );
    assert_eq!(
        wired(&secret, false, &[(ID, "client")]),
        Err("oauth_config_incomplete"),
        "a client id without an issuer is a refusal, not a silent static path"
    );
    assert_eq!(
        wired(&secret, false, &[(PRIVATE, "true")]),
        Err("oauth_config_incomplete")
    );
    assert_eq!(
        wired(&secret, true, &[(SECRET_ENV, "s")]),
        Err("oauth_config_incomplete")
    );
    assert_eq!(
        wired(&secret, true, &[(SECRET_ENV, "")]),
        Err("oauth_config_invalid")
    );
    assert_eq!(
        wired(&secret, true, &[(ISSUER, "")]),
        Err("oauth_config_incomplete")
    );
    assert_eq!(
        wired(
            &secret,
            true,
            &[
                (ISSUER, "https://as.example"),
                (ID, "client"),
                (PRIVATE, "")
            ]
        ),
        Err("oauth_config_invalid")
    );
    assert_eq!(
        wired(
            &secret,
            false,
            &[
                (ISSUER, "https://as.example"),
                (ID, "c"),
                (PRIVATE, "maybe")
            ]
        ),
        Err("oauth_config_invalid")
    );
    assert_eq!(
        wired(&secret, false, &[(ISSUER, "ftp://as.example"), (ID, "c")]),
        Err("oauth_config_invalid")
    );
    assert_eq!(
        wired(&Broken, false, &full),
        Err("oauth_secret_unavailable")
    );
    // A bearer-only server (no OAuth variable) is the static path, byte for byte.
    assert_eq!(wired(&none, true, &[]), Ok(false));
    assert_eq!(wired(&none, false, &[]), Ok(false));
    assert_eq!(
        wired(
            &secret,
            false,
            &[(ISSUER, "https://as.example"), (ID, "c"), (PRIVATE, "1")]
        ),
        Ok(true)
    );
}

#[cfg(unix)]
#[test]
fn undecodable_oauth_setting_is_never_treated_as_absent() {
    use std::os::unix::ffi::OsStringExt;
    let result = read_settings(
        McpServer::Web,
        EnvReader {
            read: &|name| (name == ID).then(|| std::ffi::OsString::from_vec(vec![0xff])),
            secret: SecretEnv::Absent,
        },
    );
    assert!(matches!(result, Err("oauth_config_invalid")));
}

// ------------------------------------------------------------ Story 35.2: OAuth endpoints, class `mcp`

/// The production OAuth transport for a loopback pair, with the operator's flag and declarations
/// as the only things that differ between the cases below.
fn loopback_pair_transport(
    mcp: &ConformantMcp,
    auth: &OAuthFixture,
    allow_private: bool,
    declarations: &Declarations,
) -> StreamableHttpTransport {
    let mut vars = BTreeMap::from([
        (env_name(McpServer::Web, "ISSUER"), auth.issuer().to_owned()),
        (env_name(McpServer::Web, "CLIENT_ID"), CLIENT_ID.to_owned()),
    ]);
    if allow_private {
        vars.insert(env_name(McpServer::Web, "ALLOW_PRIVATE"), "1".to_owned());
    }
    let settings = read_settings(
        McpServer::Web,
        EnvReader {
            read: &|name| vars.get(name).map(|value| value.as_str().into()),
            secret: SecretEnv::Absent,
        },
    )
    .expect("a complete configuration")
    .expect("OAuth is on");
    build(
        policed(IoSubsystemAdapter::new()),
        mcp.url(),
        SECRET.to_owned(),
        &settings,
        wiring(&ManualClock::new()),
        declarations,
    )
    .expect("the configuration is accepted")
}

// Catches: a loopback authorization server answering with no flag and no declaration (the old
// unconditional literal-loopback http exception): its discovery request must be refused before
// any byte leaves, and the issuer must see nothing.
#[test]
fn an_undeclared_loopback_issuer_is_refused_before_a_byte_reaches_it() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    let transport = loopback_pair_transport(&mcp, &auth, false, &Declarations::default());
    assert_eq!(code(call(&transport)), "oauth_url_refused");
    assert!(
        auth.requests().is_empty(),
        "the issuer saw {:?}",
        trace(&auth.requests())
    );
}

// Catches: a declaration in another class, for another port or for only one of the endpoints
// discovery touches (the resource's metadata document and the issuer, both class `mcp`,
// D-35.2-01) admitting the exchange; and the exact `mcp` declarations, or the existing
// `_OAUTH_ALLOW_PRIVATE` flag alone, failing to admit it.
#[test]
fn a_declared_pair_or_the_flag_alone_reaches_the_issuer_and_nothing_else_does() {
    for (flag, declared, reaches) in [
        (false, "mcp=http://{mcp},mcp=http://{issuer}", true),
        (false, "mcp=http://{issuer}", false),
        (
            false,
            "provider=http://{mcp},provider=http://{issuer}",
            false,
        ),
        (false, "mcp=http://127.0.0.1:1", false),
        (true, "", true),
    ] {
        let (mcp, auth) = pair(McpEra::Modern, "tok-");
        let issuer = auth.issuer().strip_prefix("http://").unwrap().to_owned();
        let resource = origin_of(&mcp).strip_prefix("http://").unwrap().to_owned();
        let declarations = match declared
            .replace("{issuer}", &issuer)
            .replace("{mcp}", &resource)
            .as_str()
        {
            "" => Declarations::default(),
            text => Declarations::parse(text).expect("a valid declaration"),
        };
        let transport = loopback_pair_transport(&mcp, &auth, flag, &declarations);
        let result = call(&transport);
        match reaches {
            true => {
                result.expect("the declared or flagged pair answers");
                assert!(!auth.requests().is_empty(), "{declared}");
            }
            false => {
                assert_eq!(code(result), "oauth_url_refused", "{declared}");
                assert!(auth.requests().is_empty(), "{declared}");
            }
        }
    }
}
