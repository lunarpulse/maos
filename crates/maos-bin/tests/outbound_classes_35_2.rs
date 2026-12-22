#![cfg(feature = "network")]
//! Story 35.2 (AD-18), slice 4a — the registry, KMS and push classes through the one policed
//! factory.
//!
//! What is asserted is what a consumer can see: the `outbound_*` code of a refusal, how many
//! connections reached a loopback fixture (zero for every refusal), and what a declaration, a
//! flag, or both admit. The ports come from the functions `main.rs` builds them with
//! (`outbound_io::registry_port`, `enterprise_identity::configure_kms`, `outbound_io::for_class`);
//! only the resolver is the test's, so a public-looking name can answer private or loopback.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_bin::outbound_io::{configured_endpoints, for_class, registry_port, Inner};
use maos_domain::outbound::{OutboundPolicy, PolicedPort, ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::io_subsystem::IoSubsystemPort;
use maos_registry::security::RegistrySecurityConfig;

/// Answers every name with the address currently set, so a public-looking name reaches the policy
/// with a private or loopback answer, and the answer can change between two lookups.
#[derive(Clone)]
struct Answers(Arc<std::sync::Mutex<IpAddr>>);

impl Answers {
    fn new(ip: IpAddr) -> Self {
        Self(Arc::new(std::sync::Mutex::new(ip)))
    }

    fn set(&self, ip: IpAddr) {
        *self.0.lock().unwrap() = ip;
    }
}

impl ResolveHost for Answers {
    fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        Ok(vec![*self.0.lock().unwrap()])
    }
}

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PRIVATE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3));
const PUBLIC: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const LINK_LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254));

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

    /// Connections accepted after a refusal: nothing should arrive, so a short fixed settle.
    fn accepted_settled(&self) -> usize {
        std::thread::sleep(Duration::from_millis(150));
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

fn declarations(joined: &str) -> Declarations {
    if joined.is_empty() {
        Declarations::default()
    } else {
        Declarations::parse(joined).expect("a valid declaration")
    }
}

/// The error text of a refused or failed exchange (the code of a refusal is in it).
fn post_error(port: &PolicedPort, url: &str) -> String {
    match port.http_post(url, b"{}", &[("content-type", "application/json")]) {
        Ok(_) => panic!("{url}: a fixture that drops the connection cannot answer"),
        Err(error) => error.to_string(),
    }
}

// ── registry ────────────────────────────────────────────────────────────────

const REGISTRY_NAME: &str = "registry.example.test";

fn https_security(uri: &str) -> RegistrySecurityConfig {
    RegistrySecurityConfig {
        uri: Some(uri.to_owned()),
        signing_pubkey: Some([7u8; 32]),
        ca_certificate: None,
        development_http: false,
    }
}

/// The production registry call path: the Host's `McpSpiritRegistryClient::over_port` over the
/// factory's port, driven by the yank poll (the request `main.rs` sends it for).
fn yank_error(port: PolicedPort, uri: &str) -> String {
    let client = maos_registry::client::McpSpiritRegistryClient::over_port(
        port,
        uri.to_owned(),
        maos_registry::client::RegistryClientConfig::default(),
    )
    .expect("a registry client over the policed port");
    match client.yanks_since(0) {
        Ok(_) => panic!("{uri}: a fixture that drops the connection cannot answer"),
        Err(error) => error.to_string(),
    }
}

fn registry(declared: &str, answer: Answers, uri: &str) -> PolicedPort {
    registry_port(&declarations(declared), uri, &https_security(uri), answer)
        .expect("a bound https registry URI with a key")
}

#[test]
fn registry_undeclared_private_loopback_and_link_local_answers_are_refused_before_any_byte() {
    let fixture = Fixture::start();
    let uri = format!("https://{REGISTRY_NAME}:{}/mcp", fixture.port());
    for (answer, code) in [
        (LOOPBACK, "outbound_loopback_refused"),
        (PRIVATE, "outbound_private_refused"),
        (LINK_LOCAL, "outbound_link_local_refused"),
    ] {
        let port = registry("", Answers::new(answer), &uri);
        let error = yank_error(port, &uri);
        assert!(error.contains(code), "{answer}: {error}");
    }
    assert_eq!(fixture.accepted_settled(), 0, "no byte reached the fixture");
}

#[test]
fn registry_a_declaration_admits_exactly_its_scheme_host_and_port() {
    let fixture = Fixture::start();
    let uri = format!("https://{REGISTRY_NAME}:{}/mcp", fixture.port());
    // Another class, another port and another host admit nothing.
    for declared in [
        format!("kms=https://{REGISTRY_NAME}:{}", fixture.port()),
        format!("registry=https://{REGISTRY_NAME}:{}", fixture.port() ^ 1),
        format!("registry=https://other.example.test:{}", fixture.port()),
    ] {
        let port = registry(&declared, Answers::new(LOOPBACK), &uri);
        let error = yank_error(port, &uri);
        assert!(
            error.contains("outbound_loopback_refused"),
            "{declared}: {error}"
        );
    }
    assert_eq!(fixture.accepted_settled(), 0);

    // The exact declaration reaches the fixture; whatever fails afterwards is not the policy.
    let declared = format!("registry=https://{REGISTRY_NAME}:{}", fixture.port());
    let port = registry(&declared, Answers::new(LOOPBACK), &uri);
    let error = yank_error(port, &uri);
    assert!(!error.contains("outbound_"), "{error}");
    assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
}

#[test]
fn registry_link_local_stays_refused_when_declared() {
    let fixture = Fixture::start();
    let uri = format!("https://{REGISTRY_NAME}:{}/mcp", fixture.port());
    let declared = format!("registry=https://{REGISTRY_NAME}:{}", fixture.port());
    let port = registry(&declared, Answers::new(LINK_LOCAL), &uri);
    assert!(post_error(&port, &uri).contains("outbound_link_local_refused"));
    assert_eq!(fixture.accepted_settled(), 0);
}

#[test]
fn registry_development_http_alone_admits_a_literal_loopback_and_a_declaration_is_not_needed() {
    let fixture = Fixture::start();
    let uri = format!("http://127.0.0.1:{}/mcp", fixture.port());
    let security = RegistrySecurityConfig {
        development_http: true,
        ..RegistrySecurityConfig::default()
    };
    let port = registry_port(
        &Declarations::default(),
        &uri,
        &security,
        Answers::new(PUBLIC),
    )
    .expect("development http to a literal loopback");
    let error = post_error(&port, &uri);
    assert!(!error.contains("outbound_"), "{error}");
    assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
}

#[test]
fn registry_plain_http_without_the_development_flag_is_refused_by_the_adapter() {
    let uri = "http://127.0.0.1:9/mcp";
    let refused = registry_port(
        &declarations("registry=http://127.0.0.1:9"),
        uri,
        &RegistrySecurityConfig::default(),
        Answers::new(PUBLIC),
    );
    assert!(
        refused.is_err(),
        "a declaration never lifts the adapter's own rule"
    );
}

// ── KMS ─────────────────────────────────────────────────────────────────────

#[cfg(feature = "online-adapters")]
mod kms {
    use super::*;
    use maos_bin::enterprise_identity::{configure_kms, KmsBootRefusal, KmsEnv};

    const KMS_NAME: &str = "kms.example.test";

    fn select(
        endpoint: &str,
        allow_private: bool,
        declared: &str,
        answers: Answers,
    ) -> Result<maos_bin::enterprise_identity::ConfiguredKms, KmsBootRefusal> {
        configure_kms(
            &KmsEnv {
                endpoint: Some(endpoint),
                master_key: None,
                allow_private,
                any_kms_variable: true,
            },
            &declarations(declared),
            answers,
        )
        .map(|kms| kms.expect("an endpoint selects the external KMS"))
    }

    fn refusal_code(
        result: Result<maos_bin::enterprise_identity::ConfiguredKms, KmsBootRefusal>,
    ) -> String {
        match result {
            Err(KmsBootRefusal::EndpointRefused(detail)) => {
                detail.split(':').next().unwrap_or_default().to_owned()
            }
            Ok(_) => panic!("expected a refusal"),
            Err(other) => panic!("expected an endpoint refusal, got {other}"),
        }
    }

    #[test]
    fn undeclared_private_or_loopback_endpoints_are_refused_at_boot_before_any_byte() {
        let fixture = Fixture::start();
        let port = fixture.port();
        for (endpoint, answer, code) in [
            (
                format!("https://{KMS_NAME}:{port}"),
                LOOPBACK,
                "outbound_loopback_refused",
            ),
            (
                format!("https://{KMS_NAME}:{port}"),
                PRIVATE,
                "outbound_private_refused",
            ),
            (
                format!("http://127.0.0.1:{port}"),
                PUBLIC,
                "outbound_http_refused",
            ),
            (
                format!("https://127.0.0.1:{port}"),
                PUBLIC,
                "outbound_loopback_refused",
            ),
        ] {
            let result = select(&endpoint, false, "", Answers::new(answer));
            assert_eq!(refusal_code(result), code, "{endpoint} -> {answer}");
        }
        assert_eq!(fixture.accepted_settled(), 0);
    }

    #[test]
    fn a_declaration_admits_the_exact_endpoint_and_the_probe_reaches_the_fixture() {
        let fixture = Fixture::start();
        let port = fixture.port();
        let endpoint = format!("http://127.0.0.1:{port}");
        // Another class, another port, another scheme: nothing.
        for declared in [
            format!("registry={endpoint}"),
            format!("kms=http://127.0.0.1:{}", port ^ 1),
            format!("kms=https://127.0.0.1:{port}"),
        ] {
            let result = select(&endpoint, false, &declared, Answers::new(PUBLIC));
            assert_eq!(refusal_code(result), "outbound_http_refused", "{declared}");
        }
        assert_eq!(fixture.accepted_settled(), 0);

        let kms = select(
            &endpoint,
            false,
            &format!("kms={endpoint}"),
            Answers::new(PUBLIC),
        )
        .expect("declared");
        (kms.probe().expect("an external endpoint has a probe"))();
        assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
    }

    #[test]
    fn the_flag_alone_admits_what_it_always_did_and_a_declaration_adds_to_it() {
        let fixture = Fixture::start();
        let port = fixture.port();
        // `MAOS_KMS_ALLOW_PRIVATE` alone: loopback http, private and loopback answers.
        let endpoint = format!("http://127.0.0.1:{port}");
        assert!(select(&endpoint, true, "", Answers::new(PUBLIC)).is_ok());
        assert!(select(
            &format!("https://{KMS_NAME}:{port}"),
            true,
            "",
            Answers::new(PRIVATE)
        )
        .is_ok());
        // The flag does not admit plain http to a name or a non-loopback literal.
        assert_eq!(
            refusal_code(select(
                "http://10.1.2.3:8200",
                true,
                "",
                Answers::new(PUBLIC)
            )),
            "outbound_http_refused"
        );
        // Flag and a declaration for another endpoint: both stand.
        let other = format!("https://{KMS_NAME}:{port}");
        assert!(select(
            &other,
            true,
            &format!("kms={endpoint}"),
            Answers::new(LOOPBACK)
        )
        .is_ok());
        assert!(select(
            &endpoint,
            false,
            &format!("kms={endpoint}"),
            Answers::new(PUBLIC)
        )
        .is_ok());
    }

    /// The adapter's port vets every request, not only the boot URL: a name that answered public
    /// at boot and answers loopback later (rebinding) reaches nothing unless it is declared.
    #[test]
    fn a_name_that_changes_its_answer_after_boot_is_refused_at_request_time() {
        let fixture = Fixture::start();
        let endpoint = format!("https://{KMS_NAME}:{}", fixture.port());
        let answers = Answers::new(PUBLIC);
        let kms = select(&endpoint, false, "", answers.clone()).expect("public at boot");
        answers.set(LOOPBACK);
        (kms.probe().expect("probe"))();
        assert_eq!(
            fixture.accepted_settled(),
            0,
            "the rebinding answer was refused"
        );

        let answers = Answers::new(PUBLIC);
        let kms = select(
            &endpoint,
            false,
            &format!("kms={endpoint}"),
            answers.clone(),
        )
        .expect("declared");
        answers.set(LOOPBACK);
        (kms.probe().expect("probe"))();
        assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
    }
}

// ── push ────────────────────────────────────────────────────────────────────
// No production composition builds a push channel at this commit, so the Host contributes no
// push endpoint pair and no `main.rs` call exists to run. The witness is the recipe such a
// composition is given: class `push` over `Inner::TimedHttp`, the 2 s bound `DEFAULT_TIMEOUT`.

mod push {
    use super::*;
    use maos_director_surface::notification::{
        NotificationChannel, NotificationEvent, NotificationLevel,
    };
    use maos_domain::frame::EpistemicHaltPayload;
    use maos_notify_push::{MobilePushHttp, PushConfig, DEFAULT_TIMEOUT};
    use maos_secrets::timed_http::Timeouts;

    fn channel(url: &str, declared: &str, answer: IpAddr) -> MobilePushHttp {
        let each = DEFAULT_TIMEOUT;
        let port = for_class(
            OutboundClass::Push,
            &declarations(declared),
            Answers::new(answer),
            OutboundPolicy::strict(),
            Inner::TimedHttp(Timeouts {
                connect: each,
                io: each,
                overall: each,
                probe: each,
            }),
        );
        MobilePushHttp::new(PushConfig::new(url, Some("token".into())), port)
    }

    fn halt() -> NotificationEvent {
        NotificationEvent::Halt {
            payload: EpistemicHaltPayload::new(
                "halt-35-2".into(),
                "claim.example".into(),
                0.2,
                Some(0.7),
                "policy".into(),
                "source-ref".into(),
            )
            .unwrap(),
        }
    }

    fn dispatch_error(channel: &MobilePushHttp) -> String {
        format!(
            "{:?}",
            channel
                .dispatch(&halt(), NotificationLevel::Immediate)
                .expect_err("a fixture that drops the connection cannot answer")
        )
    }

    #[test]
    fn undeclared_loopback_and_private_gateways_are_refused_before_any_byte() {
        let fixture = Fixture::start();
        let port = fixture.port();
        for (url, answer, code) in [
            (
                format!("http://127.0.0.1:{port}/push"),
                PUBLIC,
                "outbound_http_refused",
            ),
            (
                format!("https://push.example.test:{port}/push"),
                LOOPBACK,
                "outbound_loopback_refused",
            ),
            (
                format!("https://push.example.test:{port}/push"),
                PRIVATE,
                "outbound_private_refused",
            ),
        ] {
            let error = dispatch_error(&channel(&url, "", answer));
            assert!(error.contains(code), "{url}: {error}");
        }
        assert_eq!(fixture.accepted_settled(), 0);
    }

    #[test]
    fn a_declared_gateway_is_reached() {
        let fixture = Fixture::start();
        let origin = format!("http://127.0.0.1:{}", fixture.port());
        // Another class does not declare it.
        let error = dispatch_error(&channel(
            &format!("{origin}/push"),
            &format!("mcp={origin}"),
            PUBLIC,
        ));
        assert!(error.contains("outbound_http_refused"), "{error}");
        assert_eq!(fixture.accepted_settled(), 0);

        let error = dispatch_error(&channel(
            &format!("{origin}/push"),
            &format!("push={origin}"),
            PUBLIC,
        ));
        assert!(!error.contains("outbound_"), "{error}");
        assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
    }
}

// ── configured_endpoints ────────────────────────────────────────────────────

#[test]
fn configured_endpoints_lists_the_registry_and_kms_and_nothing_for_push() {
    let settings = maos_bin::effective_settings::EffectiveSettings::from_vars([(
        "MAOS_KMS_ENDPOINT".to_owned(),
        "https://kms.corp.example:8200".to_owned(),
    )]);
    let found = configured_endpoints(
        &settings,
        None,
        Some("https://registry.corp.example:8443"),
        &[],
    );
    assert!(found.contains(&(
        OutboundClass::Registry,
        "https://registry.corp.example:8443".to_owned()
    )));
    assert!(found.contains(&(
        OutboundClass::Kms,
        "https://kms.corp.example:8200".to_owned()
    )));
    assert!(found.iter().all(|(class, _)| *class != OutboundClass::Push));
    // No registry URI, no KMS variable: neither class contributes a pair.
    let none = configured_endpoints(
        &maos_bin::effective_settings::EffectiveSettings::from_vars([]),
        None,
        Some("stub"),
        &[],
    );
    assert!(none
        .iter()
        .all(|(class, _)| !matches!(class, OutboundClass::Registry | OutboundClass::Kms)));
}
