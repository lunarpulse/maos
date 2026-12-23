#![cfg(feature = "network")]
//! Story 35.8 — the upgrade report judges a configured endpoint by the allowance and the resolver
//! boot builds for its class (D-35.8-03 A, D-35.8-04 A). `outbound_io::Judge` is that function:
//! each case gives it an endpoint, the class's flag or declaration, and a fixture resolver, and
//! asserts the `outbound_*` code a consumer would meet; the MCP case also compares it with the
//! decision boot's own builder (`mcp_oauth::server_policy`) gives.

use std::net::IpAddr;
use std::sync::Arc;

use maos_bin::effective_settings::EffectiveSettings;
use maos_bin::mcp_oauth::{server_policy, EnvReader, SecretEnv};
use maos_bin::outbound_io::{
    allow_private_flag, configured_endpoints, otlp_allow_private, Judge, McpRefusal,
    UNPARSABLE_ENDPOINT,
};
use maos_domain::outbound::{ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::McpServer;

/// Every name answers `answer`, except `down.example`, which does not resolve.
struct Fixed(IpAddr);

impl ResolveHost for Fixed {
    fn resolve(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        if host == "down.example" {
            Err(ResolveFailed)
        } else {
            Ok(vec![self.0])
        }
    }
}

fn settings(vars: &[(&str, &str)]) -> EffectiveSettings {
    EffectiveSettings::from_vars(
        vars.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    )
}

fn vet(
    class: OutboundClass,
    endpoint: &str,
    vars: &[(&str, &str)],
    declared: &str,
    answer: &str,
) -> Result<(), &'static str> {
    let declarations = if declared.is_empty() {
        Declarations::default()
    } else {
        Declarations::parse(declared).unwrap()
    };
    let settings = settings(vars);
    Judge {
        settings: &settings,
        declarations: &declarations,
        a2a_allow_private: false,
        registry_development_http: false,
        resolver: Some(Arc::new(Fixed(answer.parse().unwrap()))),
    }
    .vet(class, endpoint)
    .map_err(maos_domain::outbound::OutboundRefusal::code)
}

#[test]
fn an_answer_is_admitted_by_a_flag_or_a_declaration_and_otherwise_refused_with_its_code() {
    let kms = OutboundClass::Kms;
    assert_eq!(
        vet(kms, "https://kms.corp:443", &[], "", "93.184.216.34"),
        Ok(())
    );
    assert_eq!(
        vet(kms, "https://kms.corp:443", &[], "", "10.0.0.9"),
        Err("outbound_private_refused")
    );
    assert_eq!(
        vet(
            kms,
            "https://kms.corp:443",
            &[("MAOS_KMS_ALLOW_PRIVATE", "true")],
            "",
            "10.0.0.9"
        ),
        Ok(())
    );
    assert_eq!(
        vet(
            kms,
            "https://kms.corp:443",
            &[],
            "kms=https://kms.corp:443",
            "10.0.0.9"
        ),
        Ok(()),
        "a declaration admits exactly its endpoint"
    );
    assert_eq!(
        vet(
            kms,
            "https://other.corp:443",
            &[],
            "kms=https://kms.corp:443",
            "10.0.0.9"
        ),
        Err("outbound_private_refused")
    );
    assert_eq!(
        vet(
            kms,
            "https://kms.corp:443",
            &[("MAOS_KMS_ALLOW_PRIVATE", "1")],
            "",
            "169.254.169.254"
        ),
        Err("outbound_link_local_refused"),
        "no flag and no declaration admits a link-local answer"
    );
    assert_eq!(
        vet(kms, "https://down.example:443", &[], "", "93.184.216.34"),
        Err("outbound_unresolved")
    );
    assert_eq!(
        vet(
            OutboundClass::Provider,
            "http://localhost:11434",
            &[],
            "",
            "127.0.0.1"
        ),
        Err("outbound_http_refused")
    );
}

#[test]
fn the_otlp_flag_is_exactly_one_and_the_kms_and_siem_flags_are_one_or_true() {
    use std::ffi::OsStr;
    assert!(otlp_allow_private(Some(OsStr::new("1"))));
    for no in [Some("true"), Some("0"), Some(""), None] {
        assert!(!otlp_allow_private(no.map(OsStr::new)), "{no:?}");
    }
    for yes in ["1", "true", " TRUE "] {
        assert!(allow_private_flag(yes), "{yes:?}");
    }
    assert!(!allow_private_flag("yes"));
    let otlp = OutboundClass::Otlp;
    let url = "https://collector.corp:4318";
    assert_eq!(
        vet(
            otlp,
            url,
            &[("MAOS_OTLP_ALLOW_PRIVATE", "1")],
            "",
            "10.0.0.9"
        ),
        Ok(())
    );
    assert_eq!(
        vet(
            otlp,
            url,
            &[("MAOS_OTLP_ALLOW_PRIVATE", "true")],
            "",
            "10.0.0.9"
        ),
        Err("outbound_private_refused")
    );
}

#[test]
fn the_stream_classes_are_judged_by_scheme_host_and_port() {
    let siem = OutboundClass::Siem;
    assert_eq!(
        vet(siem, "tls://collector.corp:6514", &[], "", "10.0.0.5"),
        Err("outbound_private_refused")
    );
    assert_eq!(
        vet(
            siem,
            "tls://collector.corp:6514",
            &[("MAOS_SIEM_ALLOW_PRIVATE", "1")],
            "",
            "10.0.0.5"
        ),
        Ok(())
    );
    assert_eq!(
        vet(
            siem,
            "tls://collector.corp:6514",
            &[],
            "siem=tls://collector.corp:6514",
            "10.0.0.5"
        ),
        Ok(())
    );
    // A literal cohort peer is judged by its own address.
    let cohort = OutboundClass::Cohort;
    assert_eq!(
        vet(cohort, "tls://127.0.0.1:9443", &[], "", "93.184.216.34"),
        Err("outbound_loopback_refused")
    );
    assert_eq!(
        vet(
            cohort,
            "tls://127.0.0.1:9443",
            &[],
            "cohort=tls://127.0.0.1:9443",
            "93.184.216.34"
        ),
        Ok(())
    );
    let postgres = OutboundClass::Postgres;
    assert_eq!(
        vet(postgres, "tcp://db.corp:5432", &[], "", "10.0.0.9"),
        Err("outbound_private_refused")
    );
    let worker = OutboundClass::WorkerEgress;
    assert_eq!(
        vet(
            worker,
            "https://api.example.com:443",
            &[],
            "",
            "93.184.216.34"
        ),
        Ok(())
    );
    assert_eq!(
        vet(
            worker,
            "https://10.1.1.1:443",
            &[],
            "worker_egress=https://10.1.1.1:443",
            "93.184.216.34"
        ),
        Ok(())
    );
}

/// The MCP flag is read through the function boot builds the server's policy with, so the judge
/// and boot agree on every literal endpoint.
#[test]
fn an_mcp_endpoint_gets_the_decision_boots_server_policy_gives() {
    for (vars, declared, boot_admits) in [
        (vec![], "", false),
        (vec![("MAOS_MCP_WEB_ALLOW_PRIVATE", "1")], "", true),
        (vec![], "mcp=https://127.0.0.1:8443", true),
    ] {
        let uri = "https://127.0.0.1:8443";
        let all: Vec<(&str, &str)> = vars
            .iter()
            .copied()
            .chain([("MAOS_MCP_WEB_URI", uri)])
            .collect();
        let declarations = if declared.is_empty() {
            Declarations::default()
        } else {
            Declarations::parse(declared).unwrap()
        };
        let lookup = |name: &str| {
            all.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, value)| std::ffi::OsString::from(value))
        };
        let boot = server_policy(
            McpServer::Web,
            uri,
            EnvReader {
                read: &lookup,
                secret: SecretEnv::Absent,
            },
            &declarations,
        )
        .is_ok();
        let judged = vet(OutboundClass::Mcp, uri, &all, declared, "127.0.0.1").is_ok();
        assert_eq!(boot, boot_admits, "{all:?} {declared}");
        assert_eq!(
            judged, boot,
            "the report and boot disagree: {all:?} {declared}"
        );
    }
}

fn judge<'a>(settings: &'a EffectiveSettings, declarations: &'a Declarations) -> Judge<'a> {
    Judge {
        settings,
        declarations,
        a2a_allow_private: false,
        registry_development_http: false,
        resolver: Some(Arc::new(Fixed("93.184.216.34".parse().unwrap()))),
    }
}

/// R3 — a server configuration boot refuses is reported as boot's own refusal (its code and its
/// setting), not replaced by a strict policy that judges the endpoint instead.
#[test]
fn an_mcp_server_setting_boot_refuses_is_reported_as_boots_refusal() {
    for vars in [
        // The static server's allow-private flag is neither 1/true nor 0/false.
        vec![
            ("MAOS_MCP_WEB_URI", "https://mcp.corp:8443"),
            ("MAOS_MCP_WEB_ALLOW_PRIVATE", "maybe"),
        ],
        // An OAuth variable without its issuer.
        vec![
            ("MAOS_MCP_WEB_URI", "https://mcp.corp:8443"),
            ("MAOS_MCP_WEB_OAUTH_CLIENT_ID", "client"),
        ],
    ] {
        let settings = settings(&vars);
        let declarations = Declarations::default();
        let lookup = |name: &str| {
            vars.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, value)| std::ffi::OsString::from(value))
        };
        let boot = server_policy(
            McpServer::Web,
            "https://mcp.corp:8443",
            EnvReader {
                read: &lookup,
                secret: SecretEnv::Absent,
            },
            &declarations,
        )
        .expect_err("boot refuses the configuration");
        let judge = judge(&settings, &declarations);
        let row = judge
            .mcp_endpoints()
            .into_iter()
            .find(|row| !row.oauth_issuer)
            .unwrap();
        assert_eq!(
            judge.vet_mcp(&row),
            Err(McpRefusal::Server(boot)),
            "{vars:?}"
        );
    }
}

/// R4 — a cohort peer is judged with the transport's own parser: what it cannot dial is refused,
/// whatever the allowance would say of its host and port.
#[test]
fn a_cohort_peer_the_transport_cannot_dial_is_refused() {
    let cohort = OutboundClass::Cohort;
    for endpoint in [
        "tls://peer.corp:9443",
        "tcp://127.0.0.1:9443",
        "127.0.0.1:9443",
        "tls://127.0.0.1",
    ] {
        assert!(
            maos_a2a_tcp::peer_endpoint_addr(endpoint).is_err(),
            "the transport dials {endpoint}"
        );
        assert_eq!(
            vet(
                cohort,
                endpoint,
                &[],
                "cohort=tls://127.0.0.1:9443",
                "93.184.216.34"
            ),
            Err("outbound_url_invalid"),
            "{endpoint}"
        );
    }
    assert!(maos_a2a_tcp::peer_endpoint_addr("tls://127.0.0.1:9443").is_ok());
    assert_eq!(
        vet(
            cohort,
            "tls://127.0.0.1:9443",
            &[],
            "cohort=tls://127.0.0.1:9443",
            "93.184.216.34"
        ),
        Ok(())
    );
}

/// R5 — a SIEM or collective-store setting boot cannot parse is listed (as an endpoint every class
/// refuses, never with its text), and only an unset setting or a Unix socket lists nothing.
#[test]
fn a_siem_or_postgres_setting_boot_cannot_parse_is_listed_and_never_echoed() {
    let configured = |vars: &[(&str, &str)]| {
        configured_endpoints(&settings(vars), None, None, &[])
            .into_iter()
            .filter(|(class, _)| matches!(class, OutboundClass::Siem | OutboundClass::Postgres))
            .collect::<Vec<_>>()
    };
    let bad = [
        ("MAOS_SIEM_ENDPOINT", "bad host:6514"),
        (
            "MAOS_LOOM_POSTGRES",
            "host=db.corp port=notaport password=CANARY-pw dbname=loom",
        ),
    ];
    let listed = configured(&bad);
    assert_eq!(
        listed,
        [
            (OutboundClass::Siem, UNPARSABLE_ENDPOINT.to_owned()),
            (OutboundClass::Postgres, UNPARSABLE_ENDPOINT.to_owned()),
        ]
    );
    for (class, endpoint) in &listed {
        assert_eq!(
            vet(*class, endpoint, &[], "", "93.184.216.34"),
            Err("outbound_url_invalid")
        );
    }
    // Boot refuses the same SIEM value.
    #[cfg(feature = "online-adapters")]
    {
        use maos_bin::enterprise_identity::{configure_siem, SiemEnv};
        let refusal = configure_siem(
            &SiemEnv {
                endpoint: Some("bad host:6514"),
                ca_file: Some("ca.pem"),
                ..SiemEnv::default()
            },
            Arc::new(Fixed("93.184.216.34".parse().unwrap())),
        )
        .err()
        .expect("boot refuses the endpoint");
        assert_eq!(refusal.code(), "siem_endpoint_refused");
    }
    // Unset, and a Unix socket, list nothing; a good value lists its endpoint.
    assert!(configured(&[]).is_empty());
    assert!(
        configured(&[("MAOS_LOOM_POSTGRES", "host=/var/run/postgresql dbname=loom")]).is_empty()
    );
    assert_eq!(
        configured(&[
            ("MAOS_SIEM_ENDPOINT", "collector.corp"),
            ("MAOS_LOOM_POSTGRES", "host=db.corp dbname=loom"),
        ]),
        [
            (OutboundClass::Siem, "tls://collector.corp:6514".to_owned()),
            (OutboundClass::Postgres, "tcp://db.corp:5432".to_owned()),
        ]
    );
}
