//! Story 23-1 — MCP OAuth client-credentials (FR67, NFR-Sec-20).
//!
//! The real `StreamableHttpTransport` with its real `OAuthClient`, built by the production
//! wiring (`maos_bin::mcp_oauth::build`, the same policy derivation as `wire`), against
//! `ConformantMcp` in OAuth mode and `OAuthFixture`. Hermetic: loopback `http` only (no test
//! root store, D-23-0b-05 a; D-23-1-18 A). Every observable comes from a fixture's capture, in
//! the arrival order of ONE fixture; gates are held and released by the test, the clock is
//! injected, and a fixture that times out fails the test instead of releasing a gate.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use maos_bin::mcp_oauth::{build, env_name, read_settings, wire, Wiring};
use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::outbound::{ResolveFailed, ResolveHost};
use maos_domain::ports::io_subsystem::IoSubsystemPort;
use maos_domain::ports::mcp::{McpClientPort, McpRequest, McpTransportId};
use maos_domain::ports::{McpServer, SecretDeleteStatus, SecretKey, SecretStore, SecretStoreError};
use maos_journey_test::{
    ChallengeStyle, ConformantMcp, HttpAnswer, McpEra, McpRequestCapture, OAuthFixture, TokenMode,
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
const CLIENT_ID: &str = "maos client/1";
const SECRET: &str = "canary-secret-23-1:+&=%!";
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

fn port_of(url: &str) -> u16 {
    url.rsplit(':')
        .next()
        .and_then(|tail| tail.split('/').next())
        .and_then(|port| port.parse().ok())
        .expect("a URL with a port")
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
    let env = BTreeMap::from([
        (env_name(server, "ISSUER"), issuer.to_owned()),
        (env_name(server, "CLIENT_ID"), CLIENT_ID.to_owned()),
    ]);
    let settings = read_settings(server, &|name| env.get(name).cloned())
        .expect("a complete configuration")
        .expect("OAuth is on");
    match build(
        Arc::new(IoSubsystemAdapter::new()),
        mcp_url,
        SECRET.to_owned(),
        &settings,
        wiring,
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
    // The Basic payload is the form-encoded id and secret (RFC 6749 §2.3.1), never the raw text.
    let expected = base64::engine::general_purpose::STANDARD
        .encode("maos+client%2F1:canary-secret-23-1%3A%2B%26%3D%25%21");
    assert_eq!(header, format!("Basic {expected}"));
    assert_eq!(
        basic_credentials(token),
        (CLIENT_ID.to_owned(), SECRET.to_owned())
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
        Arc::new(IoSubsystemAdapter::new()),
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

    call(&a).expect("A");
    call(&b).expect("B");
    call(&a).expect("A again (cached)");
    call(&b).expect("B again (cached)");
    clock.advance(91); // past both renewal points (100 - 10)
    call(&a).expect("A after expiry");
    call(&b).expect("B after expiry");
    mcp_a.revoke_token("tokA-2");
    call(&a).expect("A after a 401-driven renewal");
    call(&b).expect("B untouched");

    for (mcp, prefix) in [(&mcp_a, "tokA-"), (&mcp_b, "tokB-")] {
        for request in mcp.requests() {
            let who = authorization(&request);
            assert!(
                who == "anon" || who.starts_with(prefix),
                "{prefix}: a request carried {who}"
            );
        }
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
    let capability = Arc::new(CapabilityRegistryAdapter::new(
        Arc::new(RingCryptoProvider),
        Ed25519SigningKey::new([0x23; 32]),
        0x23_01,
        policy,
        audit_tx,
        maos_kernel_core::capability::cap_quota::CapQuotaTracker::new(),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(TelemetryStreamAdapter::default()),
    ));
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x23_01));
    let adapter = McpClientAdapter::new(
        client_a.clone(),
        Arc::clone(&capability),
        Arc::clone(&log),
        Arc::new(IacRtMetrics::new()),
    );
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

    // refusal and failure paths: every one is rendered the way the Spirit sees it.
    let mut failures: Vec<String> = Vec::new();
    let mut record = |client: &McpClientImpl| {
        let error = client
            .call("web", "search", json!({"query": "fail"}))
            .expect_err("the call fails typed");
        failures.push(format!("{error} | {error:?}"));
    };
    auth_a.set_token_mode(TokenMode::Answer(HttpAnswer::new(
        "400 Bad Request",
        &format!(r#"{{"error":"invalid_client","echo":"{SECRET} {TOKEN_PREFIX}9"}}"#),
    )));
    mcp_a.revoke_token(&format!("{TOKEN_PREFIX}2"));
    mcp_a.revoke_token(&format!("{TOKEN_PREFIX}3"));
    clock.advance(1_000);
    record(&client_a); // token endpoint refuses and echoes
    auth_a.set_token_mode(TokenMode::Answer(HttpAnswer::new(
        "200 OK",
        &format!(r#"{{"access_token":"{TOKEN_PREFIX}bad token","token_type":"Bearer"}}"#),
    )));
    record(&client_a); // malformed token (a space) is refused
    auth_a.set_document(
        AS_META,
        HttpAnswer::new("200 OK", r#"{"issuer":"http://other.test"}"#),
    );
    let refused = client_for(transport(&mcp_a, &auth_a, McpServer::Web, &clock), "web");
    record(&refused); // issuer mismatch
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
    record(&down); // the authorization server is not there
    mcp_b.reject_every_token(true);
    let b = client_for(transport(&mcp_b, &auth_b, McpServer::Arxiv, &clock), "web");
    record(&b); // a server that rejects every token

    let rows = log
        .query_frames(FrameFilter {
            kind: Some(FrameKind::McpInvocation),
            spirit_pid: Some(PID),
            ..Default::default()
        })
        .expect("the journal");
    assert_eq!(rows.len(), 3, "one McpInvocation row per returned call");
    surfaces.push(format!("{rows:?}"));
    surfaces.extend(failures.iter().cloned());
    // What the OTHER server and its authorization server ever saw.
    for request in mcp_b.requests().iter().chain(auth_b.requests().iter()) {
        surfaces.push(format!("{request:?}"));
    }

    assert_eq!(failures.len(), 5);
    for surface in &surfaces {
        assert!(
            !surface.contains("CANARY-TOKEN") && !surface.contains("canary-secret"),
            "a canary reached a Spirit-visible surface: {surface}"
        );
        assert!(
            !surface.contains("LEAK") && !surface.contains("bad token"),
            "a token endpoint body reached a Spirit-visible surface"
        );
    }
    for failure in &failures {
        assert!(failure.contains("oauth_"), "typed: {failure}");
    }
}

// ---------------------------------------------------------------- AC4

#[test]
fn a_401_without_oauth_configured_stays_unauthorized_and_makes_no_discovery() {
    let mcp = ConformantMcp::start(McpEra::Modern, Some("right-bearer"));
    let wrong = StreamableHttpTransport::new(
        Arc::new(IoSubsystemAdapter::new()),
        mcp.url().to_owned(),
        Some("wrong-bearer".into()),
    );
    assert!(matches!(call(&wrong), Err(McpTransportError::Unauthorized)));
    assert_eq!(trace(&mcp.requests()), ["POST tools/call wrong-bearer"]);
}

// ---------------------------------------------------------------- AC5

/// A challenge whose `resource_metadata` is `url`: discovery refuses it with `expected`.
fn refused_challenge(url: &str, expected: &str, resolver: Vec<IpAddr>) {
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
    let error = call(&transport).expect_err("refused");
    let shown = format!("{error} {error:?}");
    for secret in ["QUERYCANARY", "USERINFOCANARY", "FRAGCANARY"] {
        assert!(!shown.contains(secret), "{url}: the error echoes {secret}");
    }
    assert_eq!(code::<()>(Err(error)), expected, "{url}");
    expect_unavailable_to_target(&auth);
    assert_eq!(trace(&mcp.requests()), ["POST tools/call anon"], "{url}");
}

#[test]
fn a_challenge_url_the_policy_refuses_is_never_connected_to() {
    let target = {
        let auth = OAuthFixture::start("tok-");
        port_of(auth.base())
    };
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
        refused_challenge(&url, "oauth_url_refused", loopback.clone());
    }
}

#[test]
fn a_remote_https_configuration_admits_no_http_url_even_when_the_server_names_one() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    // The issuer is a remote https name: no loopback http is admitted for this server.
    let prm = format!("{}/prm", auth.base());
    mcp.require_oauth(
        "tok-",
        ChallengeStyle::Metadata {
            url: prm,
            scope: None,
        },
    );
    let transport = transport_with(
        mcp.url(),
        "https://as.maos.test",
        McpServer::Web,
        Wiring {
            resolver: Fixed(vec!["203.0.113.7".parse().unwrap()]),
            timeouts: timeouts(),
            clock: ManualClock::new(),
            wait: Duration::from_secs(10),
        },
    );
    assert_eq!(code(call(&transport)), "oauth_url_refused");
    expect_unavailable_to_target(&auth);
}

#[test]
fn a_token_endpoint_the_policy_refuses_receives_no_secret() {
    let target = {
        let auth = OAuthFixture::start("tok-");
        port_of(auth.base())
    };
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
fn a_hung_token_endpoint_does_not_block_another_server() {
    let clock = ManualClock::new();
    let (mcp_a, auth_a) = pair(McpEra::Modern, "tokA-");
    let (mcp_b, auth_b) = pair(McpEra::Modern, "tokB-");
    let wait = Duration::from_millis(300);
    let a = Arc::new(transport_with(
        mcp_a.url(),
        auth_a.issuer(),
        McpServer::Web,
        Wiring {
            resolver: NoLookup,
            timeouts: timeouts(),
            clock: clock.clone(),
            wait,
        },
    ));
    let b = transport(&mcp_b, &auth_b, McpServer::Arxiv, &clock);

    auth_a.hold_token_endpoint();
    let first = {
        let a = Arc::clone(&a);
        std::thread::spawn(move || code(call(&a)))
    };
    auth_a.wait_token_requests(1);

    // A second call to A waits on the single-flight cell, then fails typed: no second request.
    assert_eq!(code(call(&a)), "oauth_token_unavailable");
    assert_eq!(auth_a.token_requests().len(), 1);
    // Server B is not affected by A's hung endpoint.
    call(&b).expect("B completes while A's token endpoint is held");
    // The first call fails typed once the bounded transport gives up; the gate was never opened.
    assert_eq!(first.join().unwrap(), "oauth_token_unavailable");
    assert_eq!(auth_a.token_requests().len(), 1, "no second token request");
    auth_a.release_token_endpoint();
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

#[tokio::test(flavor = "current_thread")]
async fn a_call_made_through_the_blocking_pool_leaves_the_runtime_free_while_a_token_is_fetched() {
    let (mcp, auth) = pair(McpEra::Modern, "tok-");
    let slow = Wiring {
        resolver: NoLookup,
        // Generous: the gate is opened by this test, never by a timeout.
        timeouts: Timeouts {
            connect: Duration::from_secs(20),
            io: Duration::from_secs(25),
            overall: Duration::from_secs(28),
            probe: Duration::from_secs(20),
        },
        clock: ManualClock::new(),
        wait: Duration::from_secs(10),
    };
    let transport = transport_with(mcp.url(), auth.issuer(), McpServer::Web, slow);
    let entry = McpServerEntry {
        name: "web".into(),
        transport: McpTransportId::StreamableHttp,
        fallback_transport: None,
    };
    let client = Arc::new(
        McpClientImpl::new(
            BTreeMap::from([(
                McpTransportId::StreamableHttp,
                Arc::new(transport) as Arc<dyn McpTransport>,
            )]),
            McpTransportId::StreamableHttp,
            BTreeMap::from([("web".to_owned(), entry)]),
        )
        .unwrap(),
    );
    auth.hold_token_endpoint();
    let pending = tokio::spawn(maos_bin::mcp_oauth::call_on_blocking_pool({
        let client = Arc::clone(&client);
        move || client.call("web", "search", json!({"query": "q"}))
    }));
    // The runtime has ONE thread. It must stay free while the token request is held.
    while auth.token_requests().is_empty() {
        tokio::task::yield_now().await;
    }
    let other = tokio::spawn(async { 7 });
    assert_eq!(other.await.unwrap(), 7, "another task completed meanwhile");
    auth.release_token_endpoint();
    let response = pending.await.unwrap().expect("the call finished");
    response.expect("the call succeeded once the gate opened");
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
    let io: Arc<dyn IoSubsystemPort> = Arc::new(IoSubsystemAdapter::new());
    wire(
        &io,
        secrets,
        McpServer::Web,
        "https://mcp.example/mcp",
        has_bearer,
        &|name| env.get(name).cloned(),
    )
    .map(|transport| transport.is_some())
}

const ISSUER: &str = "MAOS_MCP_WEB_OAUTH_ISSUER";
const ID: &str = "MAOS_MCP_WEB_OAUTH_CLIENT_ID";
const PRIVATE: &str = "MAOS_MCP_WEB_OAUTH_ALLOW_PRIVATE";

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
