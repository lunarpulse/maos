#![cfg(feature = "online-adapters")]
//! Story 35.2 (AD-18), slice 4b — the A2A and OIDC classes through the one policed factory.
//!
//! What is asserted is what a consumer can see: the code of a refusal, how many connections
//! reached a loopback fixture (zero for every refusal), and what a declaration, a flag, or both
//! admit. A2A goes through the production port builder (`a2a_outbound::outbound_port`) under the
//! real client (`A2aOutbound`); OIDC through the two production fetchers: the A2A listener's
//! (`a2a_listener::DiscoveryParts::production`) and the operator door's
//! (`DiscoveryWiring::production`, behind `EnterpriseRuntime::from_env_with`). OTLP is witnessed
//! where its builder lives (`otel_wiring` unit tests and `otel_wiring_23_3`), since it is a binary
//! module.

use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_a2a_http::CardSigner;
use maos_bin::a2a_outbound::{outbound_port, A2aOutbound, OutboundPeer};
use maos_bin::operator_door::A2aOutboundPort;
use maos_control::OperatorOutcome;
use maos_domain::outbound_declaration::Declarations;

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

    /// Connections accepted, after giving an in-flight one a moment to land.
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

// ── a2a ─────────────────────────────────────────────────────────────────────

mod a2a {
    use super::*;

    /// One `send` to a peer whose card URL is `card_url`, over the production port.
    fn send(card_url: &str, allow_private: bool, declared: &str) -> String {
        let signer = CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap();
        let peer = OutboundPeer::new("partner", card_url, &signer.public_jwk(), None).unwrap();
        let sink: maos_bin::operator_door::A2aVerdictSink = Arc::new(|_| true);
        let floors = tempfile::tempdir().unwrap();
        let client = A2aOutbound::new(
            vec![peer],
            outbound_port(allow_private, &declarations(declared)),
            sink,
            floors.path().to_owned(),
        )
        .unwrap();
        match client.send("partner", "ping") {
            // A policy refusal is a conflict; a request that was made and failed is `Failed`.
            OperatorOutcome::Conflict { code, .. } | OperatorOutcome::Failed { code, .. } => code,
            other => panic!("a fixture that drops the connection cannot answer: {other:?}"),
        }
    }

    #[test]
    fn an_undeclared_loopback_peer_is_refused_before_any_byte() {
        let fixture = Fixture::start();
        let port = fixture.port();
        assert_eq!(
            send(&format!("http://127.0.0.1:{port}/card.json"), false, ""),
            "a2a_outbound_http_refused"
        );
        assert_eq!(
            send(&format!("https://127.0.0.1:{port}/card.json"), false, ""),
            "a2a_outbound_loopback_refused"
        );
        assert_eq!(
            send(&format!("https://10.0.0.5:{port}/card.json"), false, ""),
            "a2a_outbound_private_refused"
        );
        assert_eq!(fixture.accepted_settled(), 0, "no byte reached the fixture");
    }

    #[test]
    fn a_declared_peer_reaches_the_fixture_and_nothing_else_is_admitted() {
        let fixture = Fixture::start();
        let port = fixture.port();
        let origin = format!("http://127.0.0.1:{port}");
        let card = format!("{origin}/card.json");
        // Other class, other port, other scheme: each admits nothing.
        for declared in [
            format!("provider={origin}"),
            format!("a2a=http://127.0.0.1:{}", port.wrapping_add(1).max(1024)),
            format!("a2a=https://127.0.0.1:{port}"),
        ] {
            assert_eq!(send(&card, false, &declared), "a2a_outbound_http_refused");
        }
        assert_eq!(fixture.accepted_settled(), 0);
        // The exact endpoint in the class admits it (the fixture drops the connection).
        let code = send(&card, false, &format!("a2a={origin}"));
        assert_eq!(code, "a2a_card_fetch_failed");
        assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
    }

    #[test]
    fn link_local_stays_refused_when_declared() {
        let code = send(
            "https://169.254.169.254:8443/card.json",
            false,
            "a2a=https://169.254.169.254:8443",
        );
        assert_eq!(code, "a2a_outbound_link_local_refused");
    }

    /// `outbound_allow_private` alone admits what it admitted at baseline: plain http to a literal
    /// loopback address (and private ranges); with a declaration for another peer, the union.
    #[test]
    fn the_flag_alone_keeps_its_destinations_and_a_declaration_adds_to_it() {
        let fixture = Fixture::start();
        let port = fixture.port();
        let card = format!("http://127.0.0.1:{port}/card.json");
        assert_eq!(send(&card, true, ""), "a2a_card_fetch_failed");
        assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
        assert_eq!(
            send(&card, true, "a2a=https://peer.corp.example:8443"),
            "a2a_card_fetch_failed"
        );
        assert_eq!(fixture.accepted.load(Ordering::Acquire), 2);
        // The flag does not open link-local.
        assert_eq!(
            send("https://169.254.169.254/card.json", true, ""),
            "a2a_outbound_link_local_refused"
        );
    }
}

// ── oidc ────────────────────────────────────────────────────────────────────

mod oidc {
    use super::*;
    use maos_bin::a2a_listener::DiscoveryParts;
    use maos_domain::outbound::OutboundRefusal;
    use maos_sso::discovery::FetchError;

    fn discovery_url(port: u16) -> String {
        format!("https://127.0.0.1:{port}/.well-known/openid-configuration")
    }

    /// The A2A listener's key-discovery fetcher (`TimedHttp`, D-35.2-08 A).
    #[test]
    fn listener_undeclared_loopback_issuer_is_refused_before_any_byte() {
        let fixture = Fixture::start();
        let url = discovery_url(fixture.port());
        let parts = DiscoveryParts::production(&Declarations::default());
        assert_eq!(
            parts.fetcher.get(&url).unwrap_err(),
            FetchError::Refused(OutboundRefusal::Loopback)
        );
        assert_eq!(fixture.accepted_settled(), 0);
    }

    #[test]
    fn listener_declared_issuer_reaches_the_fixture_and_other_declarations_do_not() {
        let fixture = Fixture::start();
        let port = fixture.port();
        let url = discovery_url(port);
        for declared in [
            format!("a2a=https://127.0.0.1:{port}"),
            format!("oidc=https://127.0.0.1:{}", port.wrapping_add(1).max(1024)),
            format!("oidc=http://127.0.0.1:{port}"),
        ] {
            let parts = DiscoveryParts::production(&declarations(&declared));
            assert_eq!(
                parts.fetcher.get(&url).unwrap_err(),
                FetchError::Refused(OutboundRefusal::Loopback),
                "{declared}"
            );
        }
        assert_eq!(fixture.accepted_settled(), 0);
        let parts =
            DiscoveryParts::production(&declarations(&format!("oidc=https://127.0.0.1:{port}")));
        // The handshake with a fixture that drops the connection fails: unavailable, not refused.
        assert_eq!(
            parts.fetcher.get(&url).unwrap_err(),
            FetchError::Unavailable
        );
        assert_eq!(fixture.accepted_within(Duration::from_secs(2)), 1);
    }

    /// The operator door's discovery, built by `DiscoveryWiring::production` (kernel adapter,
    /// D-35.2-08 A) under the real constructor: the boot fetch is the witness.
    #[test]
    fn door_discovery_is_refused_undeclared_and_reaches_the_fixture_declared() {
        use maos_bin::enterprise_identity::{DiscoveryWiring, EnterpriseRuntime, SsoEnv};
        use maos_domain::ports::CryptoProvider;
        use maos_kernel_core::security::RingCryptoProvider;

        let run = |issuer: &str, declared: &str| {
            let env = SsoEnv {
                issuers: Some(issuer.to_owned()),
                audience: Some("aud".to_owned()),
                discovery_issuer: Some(issuer.to_owned()),
                ..SsoEnv::default()
            };
            let declarations = declarations(declared);
            let crypto: Arc<dyn CryptoProvider> = Arc::new(RingCryptoProvider);
            let runtime = EnterpriseRuntime::from_env_with(
                &env,
                &|| Ok(DiscoveryWiring::production(&declarations)),
                crypto,
                std::env::temp_dir().join("maos-35-2-door-never-written.sqlite"),
                1,
                None,
                None,
            )
            .expect("a runtime always builds");
            // Give the verifier's first fetch a moment; it is made at start.
            std::thread::sleep(Duration::from_millis(300));
            runtime
        };

        let fixture = Fixture::start();
        let issuer = format!("https://127.0.0.1:{}", fixture.port());
        let runtime = run(&issuer, "");
        assert!(runtime.sso_configured());
        assert_eq!(
            fixture.accepted_settled(),
            0,
            "an undeclared loopback issuer receives no byte"
        );
        drop(runtime);
        let runtime = run(&issuer, &format!("oidc={issuer}"));
        assert!(runtime.sso_configured());
        assert!(
            fixture.accepted_within(Duration::from_secs(3)) >= 1,
            "the declared issuer is reached"
        );
    }
}
