#![cfg(feature = "network")]
//! Story 35.2 (AD-18), slice 2 — the provider class through the one policed factory.
//!
//! What is asserted is what a consumer can see: the `outbound_*` code of a refusal, how many
//! connections reached a loopback fixture (zero for every refusal), the Ollama default, the boot
//! row, and the configured-endpoint list. The ports are built by `outbound_io::for_class`, the
//! function `main.rs` builds the provider ports with; only the resolver is the test's.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_bin::effective_settings::EffectiveSettings;
use maos_bin::outbound_io::{
    configured_endpoints, for_class, ollama_default_declared, write_provider_endpoint_undeclared,
    Inner, ANTHROPIC_ENDPOINT, GEMINI_ENDPOINT, KIMI_ENDPOINT, OLLAMA_DEFAULT, OPENAI_ENDPOINT,
};
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::outbound::{OutboundPolicy, PolicedPort, ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_providers::{AnthropicProvider, OllamaProvider, Provider};

/// Answers every name with one fixed address, so a public-looking name reaches the policy with a
/// private or loopback answer.
#[derive(Clone, Copy)]
struct Answers(IpAddr);

impl ResolveHost for Answers {
    fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        Ok(vec![self.0])
    }
}

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PRIVATE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3));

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

    fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Connections accepted so far, after giving an in-flight one a moment to land.
    fn accepted_within(&self, wait: Duration) -> usize {
        let until = Instant::now() + wait;
        while self.accepted.load(Ordering::Acquire) == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.accepted.load(Ordering::Acquire)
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

fn provider_port(declared: &str, answer: IpAddr, inner: Inner) -> PolicedPort {
    let declarations = if declared.is_empty() {
        Declarations::default()
    } else {
        Declarations::parse(declared).expect("a valid declaration")
    };
    for_class(
        OutboundClass::Provider,
        &declarations,
        Answers(answer),
        OutboundPolicy::strict(),
        inner,
    )
}

fn request() -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0u8; 64]),
        "Hello".into(),
        InferenceOptions::default(),
        None,
        vec![],
    )
}

fn anthropic(port: PolicedPort, endpoint: &str) -> AnthropicProvider {
    AnthropicProvider::with_api_key(
        port,
        endpoint.into(),
        "claude-haiku-4-5".into(),
        "sk-ant-api03-fixture-key-0000000000".into(),
    )
    .expect("the driver builds")
}

fn failure_of(provider: &dyn Provider) -> String {
    match provider.complete(&request()) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("a fixture that answers nothing cannot complete a request"),
    }
}

// ───────────────────────────── AC5: the provider witness ─────────────────────────────

#[test]
fn a_hosted_provider_refuses_an_undeclared_loopback_answer_and_reaches_a_declared_one() {
    let fixture = Fixture::start();
    let endpoint = format!("https://provider.example:{}", fixture.port());

    // Undeclared: the name answers loopback; refused by code, no byte at the fixture.
    let undeclared = anthropic(provider_port("", LOOPBACK, Inner::Kernel), &endpoint);
    let refusal = failure_of(&undeclared);
    assert!(refusal.contains("outbound_loopback_refused"), "{refusal}");
    assert_eq!(fixture.accepted_within(Duration::from_millis(300)), 0);

    // Declared in another class: admits nothing for the provider class.
    let other_class = anthropic(
        provider_port(
            &format!("mcp=https://provider.example:{}", fixture.port()),
            LOOPBACK,
            Inner::Kernel,
        ),
        &endpoint,
    );
    assert!(failure_of(&other_class).contains("outbound_loopback_refused"));
    // Declared for another port of the same host: admits nothing for this one.
    let other_port = anthropic(
        provider_port(
            &format!("provider=https://provider.example:{}", fixture.port() ^ 1),
            LOOPBACK,
            Inner::Kernel,
        ),
        &endpoint,
    );
    assert!(failure_of(&other_port).contains("outbound_loopback_refused"));
    assert_eq!(fixture.accepted_within(Duration::from_millis(300)), 0);

    // Declared: the request reaches the fixture; whatever fails after is not the policy.
    let declared = anthropic(
        provider_port(
            &format!("provider=https://provider.example:{}", fixture.port()),
            LOOPBACK,
            Inner::Kernel,
        ),
        &endpoint,
    );
    let outcome = failure_of(&declared);
    assert!(!outcome.contains("outbound_"), "{outcome}");
    assert_eq!(fixture.accepted_within(Duration::from_secs(5)), 1);
}

#[test]
fn a_private_answer_is_refused_unless_declared_and_never_touches_the_network_undeclared() {
    let endpoint = "https://provider.example:8443";
    let undeclared = anthropic(provider_port("", PRIVATE, Inner::Kernel), endpoint);
    assert!(failure_of(&undeclared).contains("outbound_private_refused"));
}

#[test]
fn link_local_stays_refused_even_when_declared() {
    let link_local = IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254));
    let declared = anthropic(
        provider_port(
            "provider=https://provider.example:8443",
            link_local,
            Inner::Kernel,
        ),
        "https://provider.example:8443",
    );
    assert!(failure_of(&declared).contains("outbound_link_local_refused"));
}

// ───────────────────────────── AC6: the Ollama default ─────────────────────────────

#[test]
fn the_ollama_default_is_the_loopback_literal_and_is_reachable_only_when_declared() {
    assert_eq!(OLLAMA_DEFAULT, "http://127.0.0.1:11434");
    assert!(!ollama_default_declared(&Declarations::default()));
    // A declaration of another class or another port does not declare it.
    for other in [
        "mcp=http://127.0.0.1:11434",
        "provider=http://127.0.0.1:11435",
        "provider=https://provider.example:11434",
    ] {
        let declarations = Declarations::parse(other).unwrap();
        assert!(!ollama_default_declared(&declarations), "{other}");
    }
    let declared = Declarations::parse("provider=http://127.0.0.1:11434").unwrap();
    assert!(ollama_default_declared(&declared));
}

#[test]
fn an_undeclared_ollama_endpoint_sends_nothing_and_a_declared_one_reaches_the_fixture() {
    let fixture = Fixture::start();
    let url = format!("http://127.0.0.1:{}", fixture.port());
    let ollama = |declared: &str| {
        OllamaProvider::new(
            provider_port(declared, LOOPBACK, Inner::Kernel),
            url.clone(),
            "llama3.1:8b".into(),
        )
        .expect("the driver builds")
    };

    let refusal = failure_of(&ollama(""));
    assert!(refusal.contains("outbound_http_refused"), "{refusal}");
    assert_eq!(fixture.accepted_within(Duration::from_millis(300)), 0);

    let outcome = failure_of(&ollama(&format!("provider={url}")));
    assert!(!outcome.contains("outbound_"), "{outcome}");
    assert_eq!(fixture.accepted_within(Duration::from_secs(5)), 1);
}

#[test]
fn an_explicit_localhost_ollama_url_is_refused_even_with_its_port_declared() {
    let fixture = Fixture::start();
    // A name over plain http is never admitted, and the grammar cannot declare one.
    assert!(Declarations::parse(&format!("provider=http://localhost:{}", fixture.port())).is_err());
    let provider = OllamaProvider::new(
        provider_port(
            &format!("provider=http://127.0.0.1:{}", fixture.port()),
            LOOPBACK,
            Inner::Kernel,
        ),
        format!("http://localhost:{}", fixture.port()),
        "llama3.1:8b".into(),
    )
    .unwrap();
    let refusal = failure_of(&provider);
    assert!(refusal.contains("outbound_http_refused"), "{refusal}");
    assert_eq!(fixture.accepted_within(Duration::from_millis(300)), 0);
}

#[test]
fn the_ollama_collector_adapter_obeys_the_same_policy() {
    // D-35.2-12: the collector's `TimedHttp` port is built by the same factory.
    let fixture = Fixture::start();
    let url = format!("http://127.0.0.1:{}", fixture.port());
    let timeouts = maos_secrets::timed_http::Timeouts::default();
    let ollama = |declared: &str| {
        OllamaProvider::new(
            provider_port(declared, LOOPBACK, Inner::TimedHttp(timeouts)),
            url.clone(),
            "llama3.1:8b".into(),
        )
        .unwrap()
    };
    assert!(failure_of(&ollama("")).contains("outbound_http_refused"));
    assert_eq!(fixture.accepted_within(Duration::from_millis(300)), 0);
    let outcome = failure_of(&ollama(&format!("provider={url}")));
    assert!(!outcome.contains("outbound_"), "{outcome}");
    assert_eq!(fixture.accepted_within(Duration::from_secs(5)), 1);
}

#[test]
fn the_undeclared_default_writes_one_boot_row_naming_the_declaration() {
    let log = TransparencyLogAdapter::open_in_memory(0x35_02);
    write_provider_endpoint_undeclared(&log, OLLAMA_DEFAULT);
    let rows: Vec<_> = log
        .query_frames(FrameFilter::default())
        .expect("read the log")
        .into_iter()
        .filter(|row| row.intent == "provider.ollama:provider_endpoint_undeclared")
        .collect();
    assert_eq!(rows.len(), 1);
}

// ───────────────────────────── AC8: configured endpoints ─────────────────────────────

fn settings(vars: &[(&str, &str)]) -> EffectiveSettings {
    EffectiveSettings::from_vars(
        vars.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    )
}

fn of_class(found: &[(OutboundClass, String)], class: OutboundClass) -> Vec<&str> {
    found
        .iter()
        .filter(|(c, _)| *c == class)
        .map(|(_, endpoint)| endpoint.as_str())
        .collect()
}

#[test]
fn configured_endpoints_lists_one_pair_per_configured_endpoint_and_none_for_an_unconfigured_class()
{
    let nothing = configured_endpoints(&settings(&[]), None, None, &[]);
    // The undeclared Ollama default is not registered (D-35.2-06), so it is not an endpoint.
    assert_eq!(
        of_class(&nothing, OutboundClass::Provider),
        [
            ANTHROPIC_ENDPOINT,
            OPENAI_ENDPOINT,
            GEMINI_ENDPOINT,
            KIMI_ENDPOINT,
        ]
    );
    let declared = configured_endpoints(
        &settings(&[("MAOS_OUTBOUND_PRIVATE", "provider=http://127.0.0.1:11434")]),
        None,
        None,
        &[],
    );
    assert!(of_class(&declared, OutboundClass::Provider).contains(&OLLAMA_DEFAULT));
    // A declaration in another class, or for another port, registers nothing.
    for other in [
        "kms=http://127.0.0.1:11434",
        "provider=http://127.0.0.1:11435",
    ] {
        let found = configured_endpoints(
            &settings(&[("MAOS_OUTBOUND_PRIVATE", other)]),
            None,
            None,
            &[],
        );
        assert!(
            !of_class(&found, OutboundClass::Provider).contains(&OLLAMA_DEFAULT),
            "{other}"
        );
    }
    for class in [
        OutboundClass::Registry,
        OutboundClass::Mcp,
        OutboundClass::Kms,
        OutboundClass::Otlp,
        OutboundClass::Oidc,
        OutboundClass::A2a,
    ] {
        assert!(of_class(&nothing, class).is_empty(), "{class:?}");
    }

    let full = configured_endpoints(
        &settings(&[
            ("MAOS_OLLAMA_URL", "http://10.0.0.7:11434"),
            ("MAOS_MCP_WEB_URI", "https://web.mcp.example:8443"),
            ("MAOS_MCP_FIGMA_URI", "https://figma.mcp.example:8443"),
            ("MAOS_KMS_ENDPOINT", "https://kms.example:443"),
            ("MAOS_OTLP_ENDPOINT", "https://otel.example:4318"),
            ("MAOS_SSO_DISCOVERY_ISSUER", "https://idp.example"),
        ]),
        None,
        Some("https://registry.example:8443"),
        &[],
    );
    let providers = of_class(&full, OutboundClass::Provider);
    assert!(providers.contains(&"http://10.0.0.7:11434") && !providers.contains(&OLLAMA_DEFAULT));
    assert_eq!(
        of_class(&full, OutboundClass::Registry),
        ["https://registry.example:8443"]
    );
    assert_eq!(
        of_class(&full, OutboundClass::Mcp),
        [
            "https://figma.mcp.example:8443",
            "https://web.mcp.example:8443"
        ]
    );
    assert_eq!(
        of_class(&full, OutboundClass::Kms),
        ["https://kms.example:443"]
    );
    assert_eq!(
        of_class(&full, OutboundClass::Otlp),
        ["https://otel.example:4318"]
    );
    assert_eq!(
        of_class(&full, OutboundClass::Oidc),
        ["https://idp.example"]
    );
}

#[test]
fn ollama_contributes_no_pair_when_switched_off_and_a_non_http_registry_none() {
    for off in ["", "skip"] {
        let found = configured_endpoints(
            &settings(&[("MAOS_OLLAMA_URL", off)]),
            None,
            Some("stub"),
            &[],
        );
        assert_eq!(
            of_class(&found, OutboundClass::Provider).len(),
            4,
            "{off:?}"
        );
        assert!(of_class(&found, OutboundClass::Registry).is_empty());
    }
}

#[cfg(feature = "online-adapters")]
#[test]
fn the_a2a_outbound_peers_of_the_host_file_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host.toml");
    std::fs::write(
        &path,
        r#"
[host.a2a]
[[host.a2a.outbound]]
name = "partner"
card_url = "https://partner.example/.well-known/agent-card.json"
key = { kty = "EC", crv = "P-256", x = "AAAA", y = "BBBB" }
"#,
    )
    .unwrap();
    let host = maos_bin::host_config::HostConfig::load(&path).expect("an outbound-only table");
    let found = configured_endpoints(&settings(&[]), Some(&host), None, &[]);
    assert_eq!(
        of_class(&found, OutboundClass::A2a),
        ["https://partner.example/.well-known/agent-card.json"]
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn the_a2a_listeners_discovered_issuers_are_oidc_endpoints_and_static_jwks_ones_are_not() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cert.pem"), b"c").unwrap();
    std::fs::write(dir.path().join("key.pem"), b"k").unwrap();
    std::fs::write(dir.path().join("static.json"), b"{}").unwrap();
    let path = dir.path().join("host.toml");
    std::fs::write(
        &path,
        r#"
[host.a2a]
bind = "127.0.0.1:7643"
public_url = "https://agents.example.com/"
tls_cert = "cert.pem"
tls_key = "key.pem"

[host.a2a.jwks]
"https://idp.static.example" = "static.json"

[[host.a2a.expose]]
spirit = "mira"
alias = "mira"

[[host.a2a.peer]]
name = "acme"
issuer = "https://idp.acme.example"
subject = "agent-7"
intents = { mira = ["a2a-task:read"] }

[[host.a2a.peer]]
name = "pinned"
issuer = "https://idp.static.example"
subject = "agent-8"
intents = { mira = ["a2a-task:read"] }
"#,
    )
    .unwrap();
    let host = maos_bin::host_config::HostConfig::load(&path).expect("a listener table");
    let found = configured_endpoints(&settings(&[]), Some(&host), None, &[]);
    assert_eq!(
        of_class(&found, OutboundClass::Oidc),
        ["https://idp.acme.example/"]
            .iter()
            .map(|s| s.trim_end_matches('/'))
            .collect::<Vec<_>>(),
    );
}

/// `maos run` in live mode with no key at all: the mode resolves only when a provider is
/// available, and a registered Ollama (explicit, or the default once declared) is one.
#[cfg(unix)]
fn live_mode_refusal(declared: Option<&str>) -> (bool, String) {
    let home = tempfile::tempdir().unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_maos"));
    command
        .args(["run", "spirits/butler/manifest.toml", "--once"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env("MAOS_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("MAOS_INFERENCE_MODE", "live")
        .env_remove("MAOS_OLLAMA_URL")
        .env_remove("MAOS_ANTHROPIC_API_KEY")
        .env_remove("MAOS_OPENAI_API_KEY")
        .env_remove("MAOS_GEMINI_API_KEY")
        .env_remove("MAOS_KIMI_API_KEY")
        .env_remove("MAOS_OUTBOUND_PRIVATE")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(declared) = declared {
        command.env("MAOS_OUTBOUND_PRIVATE", declared);
    }
    let mut child = command.spawn().expect("spawn maos run");
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().expect("try_wait").is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = child.wait_with_output().expect("output");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (
        text.contains("requires an explicitly configured inference provider"),
        text,
    )
}

#[cfg(unix)]
#[test]
fn live_mode_boots_with_only_the_declared_default_ollama_and_refuses_without_it() {
    let (refused, text) = live_mode_refusal(None);
    assert!(refused, "undeclared default Ollama is no provider:\n{text}");
    let (refused, text) = live_mode_refusal(Some("provider=http://127.0.0.1:11434"));
    assert!(
        !refused,
        "a registered (declared default) Ollama counts as an available provider:\n{text}"
    );
}
