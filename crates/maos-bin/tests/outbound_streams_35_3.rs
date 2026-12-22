#![cfg(all(feature = "network", feature = "online-adapters"))]
//! Story 35.3 — raw streams through the production builders. The ports are built by the functions
//! `main.rs` builds them with (`configure_siem`, `egress::worker_outbound`,
//! `outbound_io::cohort_policy`, `outbound_io::postgres_policy`); only the fixture is the test's:
//! a loopback listener that counts connections. What is asserted is what a consumer can see: the
//! `outbound_*` code of a refusal and how many connections reached the fixture.

use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use maos_bin::effective_settings::EffectiveSettings;
use maos_bin::enterprise_identity::{configure_siem, SiemBootRefusal, SiemEnv};
use maos_bin::outbound_io::{
    cohort_policy, configured_endpoints, declaration_env, postgres_policy, DECLARATIONS_ENV,
};
use maos_domain::host_grant::EgressDestination;
use maos_domain::outbound::{ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::{Declarations, OutboundClass, Scheme};
use maos_loom_lite::store::{LoomLiteStore, StoreConfig};

/// A loopback listener that counts connections and closes each at once.
struct Fixture {
    port: u16,
    count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (count, stop) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (seen, halt) = (Arc::clone(&count), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !halt.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok(_) => {
                        seen.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        Self { port, count, stop }
    }

    fn accepted(&self) -> usize {
        std::thread::sleep(Duration::from_millis(150));
        self.count.load(Ordering::SeqCst)
    }
}

struct NoNames;
impl ResolveHost for NoNames {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        Err(ResolveFailed)
    }
}

fn settings(vars: &[(&str, &str)]) -> EffectiveSettings {
    EffectiveSettings::from_vars(
        vars.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    )
}

/// The stream witness of hole 1: for each stream class, the production builder refuses an
/// undeclared loopback destination before any byte (the fixture counts zero connections), and the
/// same destination declared in its own class is admitted and reached.
#[tokio::test]
async fn every_stream_class_refuses_an_undeclared_loopback_destination_before_any_byte() {
    let fixture = Fixture::start();
    let port = fixture.port;
    let none = Declarations::default();
    let all = Declarations::parse(&format!(
        "siem=tls://127.0.0.1:{port},cohort=tls://127.0.0.1:{port},worker_egress=http://127.0.0.1:{port},postgres=tcp://127.0.0.1:{port}"
    ))
    .unwrap();

    // Worker egress upstream.
    let refused = maos_bin::egress::worker_outbound(&none)
        .vet(Scheme::Http, "127.0.0.1", port)
        .expect_err("an undeclared loopback upstream");
    assert_eq!(refused.code(), "outbound_loopback_refused");
    assert!(maos_bin::egress::worker_outbound(&all)
        .vet(Scheme::Http, "127.0.0.1", port)
        .is_ok());

    // Cohort dial.
    let refused = cohort_policy(&none)
        .vet(Scheme::Tls, "127.0.0.1", port)
        .expect_err("an undeclared loopback peer");
    assert_eq!(refused.code(), "outbound_loopback_refused");
    assert!(cohort_policy(&all)
        .vet(Scheme::Tls, "127.0.0.1", port)
        .is_ok());

    // SIEM collector, at boot (the same allowance every send uses).
    let ca = Path::new("/nonexistent-ca.pem");
    let endpoint = format!("127.0.0.1:{port}");
    let siem = |declarations: &Declarations| {
        let declared = declarations.for_class(OutboundClass::Siem);
        configure_siem(
            &SiemEnv {
                endpoint: Some(&endpoint),
                ca_file: ca.to_str(),
                declared: &declared,
                ..SiemEnv::default()
            },
            Arc::new(NoNames),
        )
    };
    assert_eq!(
        siem(&none).unwrap_err(),
        SiemBootRefusal::EndpointRefused("outbound_loopback_refused")
    );
    // Declared, the vet passes and the next boot step (the CA file) is what stops it.
    assert_eq!(siem(&all).unwrap_err(), SiemBootRefusal::CaInvalid);

    // The collective store's pool.
    let init = |declarations: Declarations| {
        let connection =
            format!("host=127.0.0.1 port={port} dbname=loom user=maos connect_timeout=2");
        async move {
            let store = LoomLiteStore::new(StoreConfig {
                connection_string: connection,
                outbound: Some(postgres_policy(&declarations)),
                ..StoreConfig::default()
            })
            .await
            .expect("a lazy pool");
            store
                .init_schema()
                .await
                .expect_err("no Postgres")
                .to_string()
        }
    };
    let message = init(none.clone()).await;
    assert!(message.contains("outbound_loopback_refused"), "{message}");

    // Every refusal above made no connection; the declared store is the first to reach it.
    assert_eq!(fixture.accepted(), 0, "no byte before the declaration");
    let message = init(all).await;
    assert!(!message.contains("outbound_"), "{message}");
    assert!(fixture.accepted() >= 1, "the declared store was reached");
}

/// AC14: the upgrade report's input lists each stream endpoint (every Worker grant, story 35.8
/// D-35.8-06 A), and none for an unconfigured class.
#[test]
fn configured_endpoints_lists_the_stream_endpoints_and_none_for_an_unconfigured_class() {
    let streams = |found: &[(OutboundClass, String)]| -> Vec<(OutboundClass, String)> {
        found
            .iter()
            .filter(|(class, _)| {
                matches!(
                    class,
                    OutboundClass::Siem
                        | OutboundClass::Cohort
                        | OutboundClass::WorkerEgress
                        | OutboundClass::Postgres
                )
            })
            .cloned()
            .collect()
    };
    assert!(streams(&configured_endpoints(&settings(&[]), None, None, &[])).is_empty());

    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("cohort.toml");
    std::fs::write(
        &config,
        "local_host = \"host_a\"\n\n[[peers]]\npeer_id = \"host_b\"\nendpoint = \"tls://127.0.0.1:9443\"\n\n[[peers]]\npeer_id = \"host_c\"\nendpoint = \"tls://203.0.113.9:9443\"\n",
    )
    .unwrap();
    let grants: Vec<EgressDestination> = [
        "127.0.0.1:8080",
        "10.1.1.1:443",
        "api.example.com:443",
        "93.184.216.34:443",
    ]
    .iter()
    .map(|g| (*g).to_owned().try_into().unwrap())
    .collect();
    let found = streams(&configured_endpoints(
        &settings(&[
            ("MAOS_SIEM_ENDPOINT", "collector.corp:6515"),
            (
                "MAOS_LOOM_POSTGRES",
                "host=db.corp port=5433 dbname=loom user=maos",
            ),
            ("MAOS_COHORT_DAEMON_CONFIG", config.to_str().unwrap()),
        ]),
        None,
        None,
        &grants,
    ));
    assert_eq!(
        found,
        vec![
            (OutboundClass::Siem, "tls://collector.corp:6515".to_owned()),
            (OutboundClass::Postgres, "tcp://db.corp:5433".to_owned()),
            (OutboundClass::Cohort, "tls://127.0.0.1:9443".to_owned()),
            (OutboundClass::Cohort, "tls://203.0.113.9:9443".to_owned()),
            (
                OutboundClass::WorkerEgress,
                "http://127.0.0.1:8080".to_owned()
            ),
            (
                OutboundClass::WorkerEgress,
                "https://10.1.1.1:443".to_owned()
            ),
            // Story 35.8 (D-35.8-06 A): every granted destination is listed, names and public
            // literals included; the upgrade report classifies each.
            (
                OutboundClass::WorkerEgress,
                "https://api.example.com:443".to_owned()
            ),
            (
                OutboundClass::WorkerEgress,
                "https://93.184.216.34:443".to_owned()
            ),
        ]
    );
    // Every listed Worker endpoint is directly usable as a declaration.
    for (class, endpoint) in found
        .iter()
        .filter(|(c, _)| *c == OutboundClass::WorkerEgress)
    {
        let element = format!("{}={endpoint}", class.as_str());
        let declared = Declarations::parse(&element).unwrap_or_else(|e| panic!("{element}: {e}"));
        assert_eq!(declared.for_class(OutboundClass::WorkerEgress).len(), 1);
    }
    // The default SIEM port, an IPv6 literal, and a Unix-socket store (not an outbound endpoint).
    let found = streams(&configured_endpoints(
        &settings(&[
            ("MAOS_SIEM_ENDPOINT", "[2606:4700::1111]"),
            (
                "MAOS_LOOM_POSTGRES",
                "host=/var/run/postgresql dbname=loom user=maos",
            ),
        ]),
        None,
        None,
        &[],
    ));
    assert_eq!(
        found,
        vec![(
            OutboundClass::Siem,
            "tls://[2606:4700::1111]:6514".to_owned()
        )]
    );
}

/// The environment helper fixtures use declares each peer and the store, nothing else.
#[test]
fn the_fixture_declaration_env_names_each_peer_and_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("cohort.toml");
    std::fs::write(
        &config,
        "[[peers]]\nendpoint = \"tls://127.0.0.1:9443\"\n[[peers]]\nendpoint = \"https://not-a-peer.example\"\n",
    )
    .unwrap();
    let env = declaration_env(
        Some(&config),
        Some("host=127.0.0.1 port=5432 dbname=loom user=maos"),
    );
    assert_eq!(
        env,
        vec![(
            DECLARATIONS_ENV,
            "cohort=tls://127.0.0.1:9443,postgres=tcp://127.0.0.1:5432".to_owned()
        )]
    );
    assert!(declaration_env(None, Some("host=/run/pg dbname=loom user=maos")).is_empty());
    assert!(Declarations::parse(&env[0].1).is_ok());
}
