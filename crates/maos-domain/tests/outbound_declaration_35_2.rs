//! Story 35.2 AC1 and AC2 — the declaration grammar and what a declaration admits. No DNS, no
//! network: the resolver is a fake and the inner port counts what reaches it.

use maos_domain::outbound::{
    fixture, Allowance, OutboundPolicy, OutboundRefusal, PolicedIo, PolicedPort, ResolveFailed,
    ResolveHost, VettedUrl,
};
use maos_domain::outbound_declaration::{
    parse_element, DeclarationErrorKind as Kind, Declarations, Endpoint, OutboundClass, Scheme,
};
use maos_domain::ports::io_subsystem::{IoError, IoSubsystemPort};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn kind(element: &str) -> Kind {
    parse_element(element).expect_err(element).kind()
}

fn declared(joined: &str) -> Declarations {
    Declarations::parse(joined).unwrap_or_else(|e| panic!("{joined}: {e}"))
}

// ── grammar ──────────────────────────────────────────────────────────────

#[test]
fn every_contract_class_parses_and_only_those() {
    let names = [
        "provider",
        "registry",
        "mcp",
        "kms",
        "push",
        "otlp",
        "a2a",
        "oidc",
        "siem",
        "cohort",
        "worker_egress",
        "postgres",
        "witness",
    ];
    assert_eq!(OutboundClass::ALL.map(OutboundClass::as_str), names);
    for name in names {
        // A stream class declares in its own scheme (D-35.3-02 B).
        let scheme = match name {
            "siem" | "cohort" => "tls",
            "postgres" => "tcp",
            _ => "https",
        };
        let text = format!("{scheme}://svc.example:8443");
        let (class, endpoint) = parse_element(&format!("{name}={text}")).expect(name);
        assert_eq!(class.as_str(), name);
        assert_eq!(endpoint.to_string(), text);
    }
    for bad in [
        "Provider",
        "PROVIDER",
        "providers",
        "worker-egress",
        "oauth",
        "",
        " provider ",
    ] {
        let element = format!("{bad}=https://svc.example:8443");
        assert_eq!(kind(&element), Kind::Class, "{element:?}");
    }
}

#[test]
fn an_element_without_a_class_or_an_equals_sign_is_refused() {
    assert_eq!(kind("https://svc.example:8443"), Kind::Shape);
    assert_eq!(kind("provider"), Kind::Shape);
    assert_eq!(kind("=https://svc.example:8443"), Kind::Class);
    assert_eq!(kind("provider="), Kind::Scheme);
    assert_eq!(kind(""), Kind::Empty);
    assert_eq!(kind("   "), Kind::Empty);
}

#[test]
fn only_http_and_https_schemes_are_declarable() {
    for scheme in ["ftp", "ws", "wss", "tcp", "file", "gopher", ""] {
        let element = format!("provider={scheme}://127.0.0.1:1");
        assert_eq!(kind(&element), Kind::Scheme, "{element}");
    }
    assert_eq!(kind("provider=127.0.0.1:11434"), Kind::Scheme);
    assert_eq!(kind("provider=//127.0.0.1:11434"), Kind::Scheme);
    let (_, endpoint) = parse_element("provider=HTTPS://Svc.Example:443").unwrap();
    assert_eq!(
        endpoint.scheme(),
        Scheme::Https,
        "the scheme is case-folded"
    );
    assert_eq!(endpoint.host(), "svc.example", "the host is case-folded");
}

#[test]
fn the_port_must_be_explicit_even_when_it_is_the_scheme_default() {
    for bad in [
        "mcp=https://svc.example",
        "mcp=https://svc.example:",
        "mcp=https://[::1]",
        "mcp=https://[::1]:",
        "mcp=https://svc.example:0",
        "mcp=https://svc.example:65536",
        "mcp=https://svc.example:-1",
        "mcp=https://svc.example:80a",
        "mcp=https://svc.example:+80",
        "mcp=https://::1:443",
    ] {
        assert_eq!(kind(bad), Kind::Port, "{bad}");
    }
    // The scheme default written out is still explicit, and is kept.
    let (_, https) = parse_element("mcp=https://svc.example:443").unwrap();
    assert_eq!(
        (https.port(), https.to_string().as_str()),
        (443, "https://svc.example:443")
    );
    let (_, max) = parse_element("mcp=https://svc.example:65535").unwrap();
    assert_eq!(max.port(), 65535);
    // Leading zeros are the same port.
    let (_, zeros) = parse_element("mcp=https://svc.example:00443").unwrap();
    assert_eq!(zeros, https);
}

#[test]
fn a_path_query_userinfo_or_fragment_is_refused_without_echoing_it() {
    for bad in [
        "mcp=https://svc.example:8443/",
        "mcp=https://svc.example:8443/v1",
        "mcp=https://svc.example:8443?x=1",
        "mcp=https://svc.example:8443#frag",
        "mcp=https://user@svc.example:8443",
        "mcp=https://user:s3cret@svc.example:8443",
        "mcp=https://svc.example:8443\\x",
    ] {
        let error = parse_element(bad).expect_err(bad);
        assert_eq!(error.kind(), Kind::Decorated, "{bad}");
        let shown = error.to_string();
        assert!(
            !shown.contains("s3cret") && !shown.contains("svc.example"),
            "a refusal never echoes the input: {shown}"
        );
    }
}

#[test]
fn plain_http_is_declarable_only_to_a_literal_loopback_address() {
    for ok in [
        "provider=http://127.0.0.1:11434",
        "provider=http://[::1]:11434",
        "provider=http://127.0.0.2:11434",
    ] {
        parse_element(ok).expect(ok);
    }
    for bad in [
        "provider=http://localhost:11434",
        "provider=http://LOCALHOST:11434",
        "provider=http://svc.example:11434",
        "provider=http://10.0.0.5:11434",
        "provider=http://192.168.1.2:11434",
        "provider=http://169.254.169.254:80",
        "provider=http://1.1.1.1:80",
        "provider=http://[fd00::1]:80",
    ] {
        assert_eq!(kind(bad), Kind::PlainHttp, "{bad}");
    }
    // The same private literal is fine over https.
    parse_element("provider=https://10.0.0.5:11434").expect("https to a private literal");
}

#[test]
fn hosts_are_normalised_so_a_request_url_matches_its_declaration() {
    let (_, short) = parse_element("provider=http://127.1:11434").unwrap();
    assert_eq!(short.host(), "127.0.0.1");
    let (_, v6) = parse_element("provider=http://[0:0:0:0:0:0:0:1]:11434").unwrap();
    assert_eq!(v6.host(), "[::1]");
    for bad in [
        "mcp=https://:443",
        "mcp=https://exa mple.test:443",
        "mcp=https://[::1:443",
    ] {
        assert!(
            matches!(kind(bad), Kind::Host | Kind::Port),
            "{bad}: {:?}",
            kind(bad)
        );
    }
}

// ── lists ────────────────────────────────────────────────────────────────

#[test]
fn a_list_joins_each_element_to_its_class_with_exactly_scheme_host_and_port() {
    let set = declared(
        "provider=http://127.0.0.1:11434, mcp=https://mcp.corp.example:8443,mcp=https://other.example:443",
    );
    let provider = set.for_class(OutboundClass::Provider);
    assert_eq!(provider.len(), 1);
    assert_eq!(provider[0].to_string(), "http://127.0.0.1:11434");
    let mcp: Vec<String> = set
        .for_class(OutboundClass::Mcp)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        mcp,
        ["https://mcp.corp.example:8443", "https://other.example:443"],
        "declaration order"
    );
    for class in OutboundClass::ALL {
        if !matches!(class, OutboundClass::Provider | OutboundClass::Mcp) {
            assert!(set.for_class(class).is_empty(), "{class}");
        }
    }
    assert_eq!(set.iter().count(), 3);
}

#[test]
fn a_repeated_element_is_one_declaration_and_the_same_endpoint_in_two_classes_is_two() {
    let set = declared(
        "mcp=https://a.example:8443,mcp=https://A.example:8443,kms=https://a.example:8443",
    );
    assert_eq!(set.for_class(OutboundClass::Mcp).len(), 1);
    assert_eq!(set.for_class(OutboundClass::Kms).len(), 1);
    assert_eq!(set.iter().count(), 2);
}

#[test]
fn an_empty_value_or_an_empty_element_is_refused_and_the_position_is_named() {
    for empty in [
        "",
        "   ",
        ",",
        "mcp=https://a.example:1,",
        ",mcp=https://a.example:1",
    ] {
        let error = Declarations::parse(empty).expect_err(empty);
        assert_eq!(error.kind(), Kind::Empty, "{empty:?}");
    }
    let error = Declarations::parse(
        "mcp=https://a.example:1,kms=https://b.example:2,bogus=https://c.example:3",
    )
    .unwrap_err();
    assert_eq!(error.kind(), Kind::Class);
    assert_eq!(error.element(), Some(3));
    assert!(error.to_string().starts_with("element 3:"), "{error}");
    // One bad element refuses the whole list: nothing is half-declared.
    assert!(Declarations::parse("mcp=https://a.example:1,mcp=https://b.example").is_err());
}

#[test]
fn nothing_declared_by_default() {
    let none = Declarations::default();
    assert!(none.is_empty());
    assert!(OutboundClass::ALL
        .into_iter()
        .all(|class| none.for_class(class).is_empty()));
    assert!(!declared("mcp=https://a.example:1").is_empty());
}

// ── policy ───────────────────────────────────────────────────────────────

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

/// An inner port that counts every request that reaches it, bound or not.
struct Counting(Arc<AtomicUsize>);

impl IoSubsystemPort for Counting {
    fn never_follows_redirects(&self) -> bool {
        true
    }
    fn bind(&self, _: &VettedUrl) -> Result<Box<dyn IoSubsystemPort>, IoError> {
        Ok(Box::new(Self(Arc::clone(&self.0))))
    }
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(b"ok".to_vec())
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(b"ok".to_vec())
    }
}

const NAMES: &[(&str, &[&str])] = &[
    ("private.example", &["10.1.2.3"]),
    ("loop.example", &["127.0.0.1"]),
    ("link.example", &["169.254.169.254"]),
    ("reserved.example", &["240.0.0.1"]),
    ("mixed.example", &["93.184.216.34", "10.1.2.3"]),
    ("public.example", &["93.184.216.34"]),
];

/// A policed port of one class: its base flags and its declarations, plus the count of requests
/// that reached the inner port.
fn port(
    base: OutboundPolicy,
    class: OutboundClass,
    joined: &str,
) -> (PolicedPort, Arc<AtomicUsize>) {
    let reached = Arc::new(AtomicUsize::new(0));
    let set = if joined.is_empty() {
        Declarations::default()
    } else {
        declared(joined)
    };
    let io = PolicedIo::new(
        Counting(Arc::clone(&reached)),
        Fake::new(NAMES),
        Allowance::new(base, set.for_class(class)),
    )
    .unwrap();
    (PolicedPort::new(io), reached)
}

fn code(result: Result<Vec<u8>, IoError>) -> Option<String> {
    match result {
        Err(IoError::InvalidUrl(code)) => Some(code),
        _ => None,
    }
}

#[test]
fn undeclared_private_loopback_link_local_reserved_and_mixed_answers_are_refused_before_any_byte() {
    let (port, reached) = port(OutboundPolicy::strict(), OutboundClass::Mcp, "");
    for (url, expected) in [
        ("https://private.example:8443/x", OutboundRefusal::Private),
        ("https://loop.example:8443/x", OutboundRefusal::Loopback),
        ("https://link.example:8443/x", OutboundRefusal::LinkLocal),
        ("https://reserved.example:8443/x", OutboundRefusal::Reserved),
        ("https://mixed.example:8443/x", OutboundRefusal::Private),
        ("http://127.0.0.1:8443/x", OutboundRefusal::Http),
        ("http://public.example:8443/x", OutboundRefusal::Http),
    ] {
        assert_eq!(
            code(port.http_get(url)).as_deref(),
            Some(expected.code()),
            "{url}"
        );
    }
    assert_eq!(
        reached.load(Ordering::SeqCst),
        0,
        "no request reached the inner port"
    );
    port.http_get("https://public.example:8443/x")
        .expect("a public https answer is admitted");
    assert_eq!(reached.load(Ordering::SeqCst), 1);
}

#[test]
fn a_declared_endpoint_admits_its_private_loopback_and_mixed_answers_and_nothing_else() {
    let (port, reached) = port(
        OutboundPolicy::strict(),
        OutboundClass::Mcp,
        "mcp=https://private.example:8443,mcp=https://loop.example:8443,mcp=https://mixed.example:8443,mcp=https://link.example:8443,mcp=https://reserved.example:8443",
    );
    for url in [
        "https://private.example:8443/v1/x?q=1",
        "https://loop.example:8443/",
        "https://mixed.example:8443/",
    ] {
        port.http_get(url).unwrap_or_else(|e| panic!("{url}: {e}"));
    }
    assert_eq!(reached.load(Ordering::SeqCst), 3);
    // Link-local and reserved answers stay refused even when declared.
    for (url, expected) in [
        ("https://link.example:8443/", OutboundRefusal::LinkLocal),
        ("https://reserved.example:8443/", OutboundRefusal::Reserved),
    ] {
        assert_eq!(
            code(port.http_get(url)).as_deref(),
            Some(expected.code()),
            "{url}"
        );
    }
    assert_eq!(reached.load(Ordering::SeqCst), 3);
}

#[test]
fn a_declaration_differing_in_port_scheme_host_or_class_admits_nothing() {
    let joined = "mcp=https://private.example:8443";
    let (mcp, reached) = port(OutboundPolicy::strict(), OutboundClass::Mcp, joined);
    port_admits(&mcp, "https://private.example:8443/");
    for (url, expected) in [
        ("https://private.example:8444/", OutboundRefusal::Private),
        ("https://private.example/", OutboundRefusal::Private),
        ("https://loop.example:8443/", OutboundRefusal::Loopback),
        ("http://private.example:8443/", OutboundRefusal::Http),
    ] {
        assert_eq!(
            code(mcp.http_get(url)).as_deref(),
            Some(expected.code()),
            "{url}"
        );
    }
    assert_eq!(reached.load(Ordering::SeqCst), 1);
    // The same declaration, read for another class, admits nothing there.
    let (kms, reached) = port(OutboundPolicy::strict(), OutboundClass::Kms, joined);
    assert_eq!(
        code(kms.http_get("https://private.example:8443/")).as_deref(),
        Some(OutboundRefusal::Private.code())
    );
    assert_eq!(reached.load(Ordering::SeqCst), 0);
}

fn port_admits(port: &PolicedPort, url: &str) {
    port.http_get(url).unwrap_or_else(|e| panic!("{url}: {e}"));
}

#[test]
fn a_declared_https_default_port_matches_a_url_that_leaves_the_port_out() {
    let (port, reached) = port(
        OutboundPolicy::strict(),
        OutboundClass::Kms,
        "kms=https://private.example:443",
    );
    port_admits(&port, "https://private.example/key");
    port_admits(&port, "https://PRIVATE.example:443/key");
    assert_eq!(reached.load(Ordering::SeqCst), 2);
}

#[test]
fn plain_http_is_admitted_to_a_declared_loopback_literal_only() {
    let (port, reached) = port(
        OutboundPolicy::strict(),
        OutboundClass::Provider,
        "provider=http://127.0.0.1:11434",
    );
    port_admits(&port, "http://127.0.0.1:11434/api/chat");
    for (url, expected) in [
        ("http://127.0.0.1:11435/", OutboundRefusal::Http),
        ("http://127.0.0.2:11434/", OutboundRefusal::Http),
        ("https://127.0.0.1:11434/", OutboundRefusal::Loopback),
        ("http://localhost:11434/", OutboundRefusal::Http),
        ("http://[::1]:11434/", OutboundRefusal::Http),
    ] {
        assert_eq!(
            code(port.http_get(url)).as_deref(),
            Some(expected.code()),
            "{url}"
        );
    }
    assert_eq!(reached.load(Ordering::SeqCst), 1);
}

#[test]
fn a_declaration_adds_to_a_flag_and_neither_narrows_the_other() {
    // The flag admits every private answer; the declaration adds plain http to one loopback literal.
    let flag = OutboundPolicy::strict().allow_private();
    let (port, reached) = port(flag, OutboundClass::Otlp, "otlp=http://127.0.0.1:4318");
    port_admits(&port, "https://private.example:9/");
    port_admits(&port, "https://loop.example:9/");
    port_admits(&port, "http://127.0.0.1:4318/v1/traces");
    assert_eq!(
        code(port.http_get("http://127.0.0.1:9/")).as_deref(),
        Some(OutboundRefusal::Http.code()),
        "the declaration does not widen http to another port"
    );
    assert_eq!(
        code(port.http_get("https://link.example:9/")).as_deref(),
        Some(OutboundRefusal::LinkLocal.code()),
        "no flag and no declaration admits link-local"
    );
    assert_eq!(reached.load(Ordering::SeqCst), 3);
}

#[test]
fn an_endpoint_matches_on_the_url_a_request_carries() {
    let url = url::Url::parse("https://Svc.Example:8443/a/b?c#d").unwrap();
    let endpoint = Endpoint::of_url(&url).unwrap();
    assert_eq!(endpoint.to_string(), "https://svc.example:8443");
    assert_eq!(
        Endpoint::of_url(&url::Url::parse("https://svc.example/").unwrap())
            .unwrap()
            .port(),
        443
    );
    assert!(Endpoint::of_url(&url::Url::parse("ftp://svc.example/").unwrap()).is_none());
}

#[test]
fn the_fixture_port_policy_is_present_and_the_mock_sees_a_name_through_bind() {
    // `fixture::policed` keeps a policy in the path: link-local is refused, a name reaches the mock.
    let reached = Arc::new(AtomicUsize::new(0));
    let port = fixture::policed(Counting(Arc::clone(&reached)));
    port.http_get("https://anything.example/x")
        .expect("a name reaches the mock");
    assert_eq!(reached.load(Ordering::SeqCst), 1);
    assert_eq!(
        code(port.http_get("https://169.254.169.254/")).as_deref(),
        Some(OutboundRefusal::LinkLocal.code())
    );
    assert!(port.never_follows_redirects());
    assert_eq!(reached.load(Ordering::SeqCst), 1);
}
