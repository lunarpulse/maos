#![cfg(feature = "network")]
//! Story 35.2 (AD-18), slice 3 — the MCP class through the one policed factory.
//!
//! The Researcher and Butler servers are built by `mcp_live::live_mcp_client`, the function
//! `main.rs` builds both with, and Butler's per-call views by `ServerEndpoint::production_io`.
//! What is asserted is what a consumer can see: the refusal code, how many connections reached a
//! loopback fixture (zero for every refusal), and whether a declared endpoint, an existing flag,
//! or both together reach it.

use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_bin::butler_lanes::ServerEndpoint;
use maos_bin::effective_settings::EffectiveSettings;
use maos_bin::mcp_live::{live_mcp_client, LiveMcpError};
use maos_bin::mcp_oauth::{
    server_policy, EnvReader, PolicyRefusal, SecretEnv, ServerPolicy, STATIC_URI_REFUSED,
};
use maos_domain::outbound::OutboundPolicy;
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::mcp::{CallId, CallScope};
use maos_domain::ports::{
    IoSubsystemPort, McpServer, SecretDeleteStatus, SecretKey, SecretStore, SecretStoreError,
};
use maos_mcp::McpClient as _;

/// A loopback listener that counts the connections it accepts and drops each one.
struct Fixture {
    addr: SocketAddr,
    accepted: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (accepted, stop) = (Arc::clone(&accepted), Arc::clone(&stop));
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            accepted.fetch_add(1, Ordering::AcqRel);
                            drop(stream);
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            addr,
            accepted,
            stop,
            thread: Some(thread),
        }
    }

    /// `scheme://127.0.0.1:<port>`: the form a declaration takes.
    fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn uri(&self) -> String {
        format!("{}/mcp", self.origin())
    }

    /// Connections accepted so far, after giving an in-flight one a moment to land.
    fn accepted_within(&self, wait: Duration) -> usize {
        let until = Instant::now() + wait;
        while self.accepted.load(Ordering::Acquire) == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.accepted.load(Ordering::Acquire)
    }

    /// Connections accepted after a refusal: waits long enough for a connect that was not
    /// prevented to land.
    fn accepted_after_refusal(&self) -> usize {
        self.accepted_within(Duration::from_millis(300))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A secret store with no credentials at all: every server is static without a bearer.
struct NoSecrets;

impl SecretStore for NoSecrets {
    fn get(&self, _key: SecretKey) -> Result<Option<String>, SecretStoreError> {
        Ok(None)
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

fn declarations(text: &str) -> Declarations {
    match text {
        "" => Declarations::default(),
        text => Declarations::parse(text).expect("a valid declaration"),
    }
}

/// `live_mcp_client` for `server` at `uri` with the operator's `MAOS_MCP_<S>_*` variables `vars`.
fn live(
    declared: &Declarations,
    server: McpServer,
    uri: &str,
    vars: &[(String, &str)],
) -> Result<(maos_mcp::McpClientImpl, ServerPolicy), LiveMcpError> {
    live_mcp_client(
        declared,
        &NoSecrets,
        server,
        uri.to_owned(),
        SecretEnv::Absent,
        &|name| {
            vars.iter()
                .find(|(var, _)| var == name)
                .map(|(_, value)| (*value).into())
        },
    )
    .map(|wired| wired.expect("a configured server"))
}

fn refusal(result: Result<(maos_mcp::McpClientImpl, ServerPolicy), LiveMcpError>) -> PolicyRefusal {
    match result {
        Err(LiveMcpError::Refused(refusal)) => refusal,
        Err(LiveMcpError::Build(error)) => panic!("expected a policy refusal, got {error}"),
        Ok(_) => panic!("expected a policy refusal, the client was built"),
    }
}

fn allow_private(server: McpServer) -> (String, &'static str) {
    (maos_bin::mcp_oauth::static_allow_private_name(server), "1")
}

// Catches: a Researcher MCP server dialling a loopback or private URI nobody declared (it was
// built over the raw kernel adapter with no policy at all). The refusal names the setting and the
// outbound class, carries no value, and nothing reaches the fixture.
#[test]
fn a_researcher_server_at_an_undeclared_loopback_or_private_uri_is_refused_before_any_byte() {
    let fixture = Fixture::start();
    for (uri, code) in [
        (fixture.uri(), "outbound_http_refused"),
        (
            "https://10.1.2.3/mcp".to_owned(),
            "outbound_private_refused",
        ),
        (
            "https://127.0.0.1:9/mcp".to_owned(),
            "outbound_loopback_refused",
        ),
    ] {
        let refused = refusal(live(&Declarations::default(), McpServer::Web, &uri, &[]));
        assert_eq!(refused.code, STATIC_URI_REFUSED, "{uri}");
        assert_eq!(refused.setting, "MAOS_MCP_WEB_URI", "{uri}");
        assert_eq!(refused.outbound, Some(code), "{uri}");
        assert!(!refused.to_string().contains("10.1.2.3"));
    }
    assert_eq!(fixture.accepted_after_refusal(), 0);
}

// Catches: a declaration admitting more than its exact scheme, host, port and class, and a
// declared Researcher server that does not actually reach its endpoint.
#[test]
fn a_declared_researcher_server_reaches_its_endpoint_and_only_that_one() {
    let fixture = Fixture::start();
    let other_port = fixture.addr.port().wrapping_add(1);
    for declared in [
        format!("provider={}", fixture.origin()),
        format!("mcp=http://127.0.0.1:{other_port}"),
        format!("mcp=https://127.0.0.1:{}", fixture.addr.port()),
    ] {
        let refused = refusal(live(
            &declarations(&declared),
            McpServer::Web,
            &fixture.uri(),
            &[],
        ));
        assert_eq!(refused.code, STATIC_URI_REFUSED, "{declared}");
    }
    assert_eq!(fixture.accepted_after_refusal(), 0);

    let declared = declarations(&format!("mcp={}", fixture.origin()));
    let (client, _) = live(&declared, McpServer::Web, &fixture.uri(), &[])
        .ok()
        .unwrap();
    let _ = client.call("web", "search", serde_json::json!({}));
    assert_eq!(
        fixture.accepted_within(Duration::from_secs(5)),
        1,
        "the declared endpoint is reached by the Researcher client"
    );
}

// Catches: the per-server flag narrowing, or being narrowed by, a declaration (AC7). The flag
// alone admits what it admitted before (a private https literal, a loopback http literal); with a
// declaration the two add up; link-local stays refused whatever is set.
#[test]
fn the_static_allow_private_flag_admits_what_it_did_and_adds_to_a_declaration() {
    let fixture = Fixture::start();
    let flag = [allow_private(McpServer::Web)];
    for uri in [fixture.uri(), "https://10.1.2.3/mcp".to_owned()] {
        live(&Declarations::default(), McpServer::Web, &uri, &flag)
            .map(|_| ())
            .unwrap_or_else(|error| panic!("{uri}: the flag alone admits it: {error}"));
    }
    let declared = declarations(&format!("mcp={}", fixture.origin()));
    live(&declared, McpServer::Web, &fixture.uri(), &flag)
        .ok()
        .unwrap();
    live(&declared, McpServer::Web, "https://10.1.2.3/mcp", &flag)
        .ok()
        .unwrap();
    for uri in ["https://169.254.169.254/mcp", "http://10.1.2.3/mcp"] {
        let refused = refusal(live(&declared, McpServer::Web, uri, &flag));
        assert_eq!(refused.code, STATIC_URI_REFUSED, "{uri}");
    }
}

fn butler_endpoint(policy: ServerPolicy) -> ServerEndpoint {
    // The long-lived client is not what is under test; a public-https server builds anywhere.
    let (client, _) = live(
        &Declarations::default(),
        McpServer::Calendar,
        "https://mcp.example/mcp",
        &[],
    )
    .ok()
    .unwrap();
    ServerEndpoint::new(
        "calendar",
        client,
        policy,
        maos_bin::bounded_resolver::system(),
    )
}

fn scope() -> CallScope {
    CallScope::new(
        Instant::now() + Duration::from_secs(5),
        false,
        CallId::generate(),
    )
}

fn refused_by_policy(error: impl std::fmt::Display, code: &str) {
    let shown = error.to_string();
    assert!(shown.contains(code), "expected {code}, got {shown}");
}

// Catches: a Butler per-call view (the resource view and, for an OAuth server, the OAuth view of
// discovery, metadata and token) reaching an endpoint nobody declared, or an OAuth endpoint
// declared in another class being admitted. Both views are class `mcp` (D-35.2-01).
#[test]
fn butler_views_refuse_an_undeclared_endpoint_before_any_byte_and_reach_a_declared_one() {
    let fixture = Fixture::start();
    let url = format!(
        "{}/.well-known/oauth-authorization-server",
        fixture.origin()
    );
    let policy = |declared: &str| ServerPolicy {
        resource: OutboundPolicy::strict(),
        oauth: Some(OutboundPolicy::strict()),
        declarations: declarations(declared),
    };

    for declared in [
        String::new(),
        format!("provider={}", fixture.origin()),
        format!(
            "mcp=http://127.0.0.1:{}",
            fixture.addr.port().wrapping_add(1)
        ),
    ] {
        let io = butler_endpoint(policy(&declared)).production_io(&scope());
        let oauth = io.oauth.expect("an OAuth server has an OAuth view");
        refused_by_policy(oauth.http_get(&url).unwrap_err(), "outbound_http_refused");
        refused_by_policy(
            io.resource.http_post(&url, b"{}", &[]).unwrap_err(),
            "outbound_http_refused",
        );
    }
    assert_eq!(fixture.accepted_after_refusal(), 0);

    let io = butler_endpoint(policy(&format!("mcp={}", fixture.origin()))).production_io(&scope());
    let error = io.oauth.expect("OAuth view").http_get(&url).unwrap_err();
    assert!(
        !error.to_string().contains("outbound_"),
        "a declared OAuth endpoint is not an outbound refusal: {error}"
    );
    assert_eq!(fixture.accepted_within(Duration::from_secs(5)), 1);
}

// Catches: `server_policy` (the Butler boot check and the Researcher's) and the per-call views
// disagreeing about what a flag admits: an OAuth server's `_OAUTH_ALLOW_PRIVATE` admits private
// answers over https but, without a declaration, not plain http to loopback unless the MCP URI and
// the issuer are both loopback literals.
#[test]
fn the_oauth_allow_private_flag_alone_keeps_its_baseline_and_a_declaration_adds_to_it() {
    let fixture = Fixture::start();
    let uri = fixture.uri();
    let issuer = fixture.origin();
    let vars = |allow: bool| {
        let mut vars = vec![
            ("MAOS_MCP_WEB_OAUTH_ISSUER".to_owned(), issuer.clone()),
            ("MAOS_MCP_WEB_OAUTH_CLIENT_ID".to_owned(), "id".to_owned()),
        ];
        if allow {
            vars.push((
                "MAOS_MCP_WEB_OAUTH_ALLOW_PRIVATE".to_owned(),
                "1".to_owned(),
            ));
        }
        vars
    };
    let policy = |allow: bool, declared: &Declarations| {
        let vars = vars(allow);
        server_policy(
            McpServer::Web,
            &uri,
            EnvReader {
                read: &|name| {
                    vars.iter()
                        .find(|(var, _)| var == name)
                        .map(|(_, v)| v.into())
                },
                secret: SecretEnv::Present,
            },
            declared,
        )
        .expect("an OAuth server's policy is judged per call")
    };
    let scope_io = |policy: ServerPolicy| butler_endpoint(policy).production_io(&scope());
    let probe = format!("{issuer}/probe");

    let none = policy(false, &Declarations::default());
    let io = scope_io(none);
    refused_by_policy(
        io.oauth.unwrap().http_get(&probe).unwrap_err(),
        "outbound_http_refused",
    );
    assert_eq!(fixture.accepted_after_refusal(), 0);

    let flagged = policy(true, &Declarations::default());
    let error = scope_io(flagged)
        .oauth
        .unwrap()
        .http_get(&probe)
        .unwrap_err();
    assert!(!error.to_string().contains("outbound_"), "{error}");
    assert_eq!(fixture.accepted_within(Duration::from_secs(5)), 1);

    let declared = policy(false, &declarations(&format!("mcp={issuer}")));
    let error = scope_io(declared)
        .oauth
        .unwrap()
        .http_get(&probe)
        .unwrap_err();
    assert!(!error.to_string().contains("outbound_"), "{error}");
    let mut seen = 1;
    let until = Instant::now() + Duration::from_secs(5);
    while seen < 2 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
        seen = fixture.accepted.load(Ordering::Acquire);
    }
    assert_eq!(seen, 2, "a declaration alone reaches the endpoint");
}

// Catches: an MCP server, or its OAuth authorization server, missing from the list the upgrade
// report is built from (both are class `mcp`, D-35.2-01), and an unconfigured server
// contributing a pair.
#[test]
fn configured_endpoints_lists_each_mcp_server_and_its_oauth_issuer() {
    let settings = |vars: &[(&str, &str)]| {
        EffectiveSettings::from_vars(
            vars.iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
        )
    };
    let mcp = |found: Vec<(OutboundClass, String)>| -> Vec<String> {
        found
            .into_iter()
            .filter(|(class, _)| *class == OutboundClass::Mcp)
            .map(|(_, endpoint)| endpoint)
            .collect()
    };
    assert!(mcp(maos_bin::outbound_io::configured_endpoints(
        &settings(&[]),
        None,
        None,
        &[]
    ))
    .is_empty());
    let found = mcp(maos_bin::outbound_io::configured_endpoints(
        &settings(&[
            ("MAOS_MCP_CALENDAR_URI", "https://cal.example:8443"),
            ("MAOS_MCP_CALENDAR_OAUTH_ISSUER", "https://as.example"),
            ("MAOS_MCP_WEB_URI", "http://127.0.0.1:9000/mcp"),
            ("MAOS_MCP_SLACK_OAUTH_ISSUER", " "),
        ]),
        None,
        None,
        &[],
    ));
    assert_eq!(
        found,
        [
            "https://cal.example:8443",
            "https://as.example",
            "http://127.0.0.1:9000/mcp"
        ]
    );
}
