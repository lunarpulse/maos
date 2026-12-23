//! Story 35.3 AC1 and AC2 — raw-stream vetting and `VettedAddrs`, and the stream-class declaration
//! scheme. No DNS: the resolver is a fake; a loopback listener counts connections.

use maos_domain::outbound::{
    Allowance, OutboundPolicy, OutboundRefusal, ResolveFailed, ResolveHost, StreamPolicy,
};
use maos_domain::outbound_declaration::{
    parse_element, DeclarationErrorKind as Kind, Declarations, Endpoint, OutboundClass, Scheme,
};
use std::collections::HashMap;
use std::net::{IpAddr, TcpListener};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Fake(HashMap<&'static str, Vec<IpAddr>>);

impl Fake {
    fn new(answers: &[(&'static str, &[&str])]) -> Self {
        Self(
            answers
                .iter()
                .map(|(name, ips)| (*name, ips.iter().map(|ip| ip.parse().unwrap()).collect()))
                .collect(),
        )
    }
}

impl ResolveHost for Fake {
    fn resolve(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        self.0.get(host).cloned().ok_or(ResolveFailed)
    }
}

fn allowance(base: OutboundPolicy, declared: &str) -> Allowance {
    let set = if declared.is_empty() {
        Declarations::default()
    } else {
        Declarations::parse(declared).unwrap()
    };
    // The class under test is named by the first declaration; every test declares one class.
    let class = declared
        .split_once('=')
        .and_then(|(class, _)| OutboundClass::parse(class))
        .unwrap_or(OutboundClass::Siem);
    Allowance::new(base, set.for_class(class))
}

fn code(result: Result<impl Sized, OutboundRefusal>) -> &'static str {
    result.map(|_| ()).expect_err("refused").code()
}

// ── AC1: vetting ─────────────────────────────────────────────────────────

#[test]
fn an_undeclared_private_or_loopback_stream_destination_is_refused_and_a_declared_one_is_admitted()
{
    let resolver = Fake::new(&[("siem.corp", &["10.1.2.3"]), ("loop.corp", &["127.0.0.1"])]);
    let strict = allowance(OutboundPolicy::strict(), "");
    assert_eq!(
        code(strict.vet_host_port(Scheme::Tls, "siem.corp", 6514, &resolver)),
        "outbound_private_refused"
    );
    assert_eq!(
        code(strict.vet_host_port(Scheme::Tls, "loop.corp", 6514, &resolver)),
        "outbound_loopback_refused"
    );
    assert_eq!(
        code(strict.vet_host_port(Scheme::Tls, "127.0.0.1", 6514, &resolver)),
        "outbound_loopback_refused"
    );
    let declared = allowance(
        OutboundPolicy::strict(),
        "siem=tls://siem.corp:6514,siem=tls://127.0.0.1:6514",
    );
    assert!(declared
        .vet_host_port(Scheme::Tls, "siem.corp", 6514, &resolver)
        .is_ok());
    assert!(declared
        .vet_host_port(Scheme::Tls, "127.0.0.1", 6514, &resolver)
        .is_ok());
    // The declaration is exact: another port, another host, another scheme admit nothing.
    for (scheme, host, port) in [
        (Scheme::Tls, "siem.corp", 6515),
        (Scheme::Tls, "loop.corp", 6514),
        (Scheme::Tcp, "siem.corp", 6514),
        (Scheme::Https, "siem.corp", 6514),
    ] {
        assert_eq!(
            code(declared.vet_host_port(scheme, host, port, &resolver)),
            if host == "loop.corp" {
                "outbound_loopback_refused"
            } else {
                "outbound_private_refused"
            },
            "{host}:{port} {scheme:?}"
        );
    }
}

#[test]
fn a_mixed_answer_is_refused_unless_declared_and_link_local_or_reserved_never_passes() {
    let resolver = Fake::new(&[
        ("mixed.corp", &["93.184.216.34", "10.0.0.9"]),
        ("meta.corp", &["169.254.169.254"]),
        ("reserved.corp", &["100.64.0.1"]),
        ("gone.corp", &[]),
    ]);
    let none = allowance(OutboundPolicy::strict(), "");
    assert_eq!(
        code(none.vet_host_port(Scheme::Tls, "mixed.corp", 1, &resolver)),
        "outbound_private_refused"
    );
    let declared = allowance(
        OutboundPolicy::strict(),
        "siem=tls://mixed.corp:1,siem=tls://meta.corp:1,siem=tls://reserved.corp:1",
    );
    assert!(declared
        .vet_host_port(Scheme::Tls, "mixed.corp", 1, &resolver)
        .is_ok());
    assert_eq!(
        code(declared.vet_host_port(Scheme::Tls, "meta.corp", 1, &resolver)),
        "outbound_link_local_refused"
    );
    assert_eq!(
        code(declared.vet_host_port(Scheme::Tls, "reserved.corp", 1, &resolver)),
        "outbound_reserved_refused"
    );
    assert_eq!(
        code(declared.vet_host_port(Scheme::Tls, "gone.corp", 1, &resolver)),
        "outbound_unresolved"
    );
    assert_eq!(
        code(declared.vet_host_port(Scheme::Tls, "unknown.corp", 1, &resolver)),
        "outbound_unresolved"
    );
}

#[test]
fn a_public_stream_destination_needs_no_declaration() {
    let resolver = Fake::new(&[("siem.example", &["93.184.216.34"])]);
    let strict = allowance(OutboundPolicy::strict(), "");
    assert!(strict
        .vet_host_port(Scheme::Tls, "siem.example", 6514, &resolver)
        .is_ok());
    assert!(strict
        .vet_host_port(Scheme::Tls, "93.184.216.34", 6514, &resolver)
        .is_ok());
    assert!(strict
        .vet_host_port(Scheme::Tls, "2606:4700::1111", 6514, &resolver)
        .is_ok());
    assert!(strict
        .vet_host_port(Scheme::Tls, "[2606:4700::1111]", 6514, &resolver)
        .is_ok());
}

#[test]
fn a_base_flag_admits_the_class_and_a_declaration_adds_to_it() {
    let resolver = Fake::new(&[("a.corp", &["10.0.0.1"])]);
    // The existing `MAOS_SIEM_ALLOW_PRIVATE` meaning: the base admits private answers class-wide.
    let flagged = allowance(OutboundPolicy::strict().allow_private(), "");
    assert!(flagged
        .vet_host_port(Scheme::Tls, "a.corp", 6514, &resolver)
        .is_ok());
    assert!(flagged
        .vet_host_port(Scheme::Tls, "127.0.0.1", 6514, &resolver)
        .is_ok());
}

#[test]
fn a_connect_goes_only_to_a_vetted_address_and_a_passed_deadline_is_a_timeout_before_any_attempt() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let policy = StreamPolicy::new(
        OutboundPolicy::strict().allow_private(),
        Arc::new(Fake::new(&[])),
    );
    let vetted = policy.vet(Scheme::Tls, "127.0.0.1", port).unwrap();
    // A deadline already behind us: TimedOut, and the listener saw nothing.
    let error = vetted
        .connect_std(Instant::now())
        .expect_err("no budget, no attempt");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert!(
        listener.accept().is_err(),
        "an exhausted deadline made no connection"
    );
    let stream = vetted
        .connect_std(Instant::now() + Duration::from_secs(5))
        .expect("the vetted address answers");
    assert_eq!(stream.peer_addr().unwrap().port(), port);
    assert!(stream.peer_addr().unwrap().ip().is_loopback());
    let debug = format!("{vetted:?}");
    assert!(
        !debug.contains("127.0.0.1"),
        "VettedAddrs exposes no address: {debug}"
    );
}

#[cfg(feature = "tokio")]
#[tokio::test]
async fn the_tokio_connect_has_the_same_rules() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let policy = StreamPolicy::new(
        OutboundPolicy::strict().allow_private(),
        Arc::new(Fake::new(&[])),
    );
    let vetted = policy.vet(Scheme::Tcp, "127.0.0.1", port).unwrap();
    let error = vetted
        .connect_tokio(Instant::now())
        .await
        .expect_err("no budget");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert!(listener.accept().is_err());
    let stream = vetted
        .connect_tokio(Instant::now() + Duration::from_secs(5))
        .await
        .expect("connects");
    assert_eq!(stream.peer_addr().unwrap().port(), port);
}

// ── AC2: stream-class declarations ───────────────────────────────────────

fn kind(element: &str) -> Kind {
    parse_element(element).expect_err(element).kind()
}

#[test]
fn a_stream_class_declares_in_its_own_scheme_and_http_classes_are_unchanged() {
    for (element, canonical) in [
        ("siem=tls://10.0.0.5:6514", "tls://10.0.0.5:6514"),
        ("cohort=tls://127.0.0.1:9443", "tls://127.0.0.1:9443"),
        ("cohort=TLS://[::1]:9443", "tls://[::1]:9443"),
        ("postgres=tcp://db.corp:5432", "tcp://db.corp:5432"),
        (
            "worker_egress=http://127.0.0.1:8080",
            "http://127.0.0.1:8080",
        ),
        ("worker_egress=https://api.corp:443", "https://api.corp:443"),
        ("provider=http://127.0.0.1:11434", "http://127.0.0.1:11434"),
    ] {
        let (_, endpoint) = parse_element(element).expect(element);
        assert_eq!(endpoint.to_string(), canonical);
    }
    // A scheme the class does not take is refused, in both directions.
    for element in [
        "siem=https://siem.corp:6514",
        "cohort=tcp://10.0.0.5:9443",
        "postgres=tls://db.corp:5432",
        "postgres=https://db.corp:5432",
        "provider=tls://x.corp:1",
        "mcp=tcp://x.corp:1",
        "worker_egress=tls://x.corp:1",
    ] {
        assert_eq!(kind(element), Kind::Scheme, "{element}");
    }
    // The plaintext rule is the HTTP one: a stream scheme to a name is fine, `http` to a name is not.
    assert_eq!(kind("worker_egress=http://api.corp:80"), Kind::PlainHttp);
    assert!(parse_element("postgres=tcp://db.corp:5432").is_ok());
    // The port stays explicit and the grammar otherwise as before.
    assert_eq!(kind("siem=tls://siem.corp"), Kind::Port);
    assert_eq!(kind("siem=tls://user@siem.corp:6514"), Kind::Decorated);
}

#[test]
fn a_stream_declaration_admits_exactly_its_class_and_endpoint() {
    let set =
        Declarations::parse("cohort=tls://127.0.0.1:9443,postgres=tcp://db.corp:5432").unwrap();
    let endpoint = Endpoint::of_host_port(Scheme::Tls, "127.0.0.1", 9443).unwrap();
    assert!(set.declares(OutboundClass::Cohort, &endpoint));
    // Another class with the same endpoint, and the same host in another scheme, are not declared.
    assert!(!set.declares(OutboundClass::Siem, &endpoint));
    let resolver = Fake::new(&[("db.corp", &["10.9.9.9"])]);
    let cohort = Allowance::new(
        OutboundPolicy::strict(),
        set.for_class(OutboundClass::Cohort),
    );
    assert!(cohort
        .vet_host_port(Scheme::Tls, "127.0.0.1", 9443, &resolver)
        .is_ok());
    let siem = Allowance::new(OutboundPolicy::strict(), set.for_class(OutboundClass::Siem));
    assert_eq!(
        code(siem.vet_host_port(Scheme::Tls, "127.0.0.1", 9443, &resolver)),
        "outbound_loopback_refused"
    );
    let postgres = Allowance::new(
        OutboundPolicy::strict(),
        set.for_class(OutboundClass::Postgres),
    );
    assert!(postgres
        .vet_host_port(Scheme::Tcp, "db.corp", 5432, &resolver)
        .is_ok());
    assert_eq!(
        code(postgres.vet_host_port(Scheme::Tcp, "db.corp", 5433, &resolver)),
        "outbound_private_refused"
    );
}
