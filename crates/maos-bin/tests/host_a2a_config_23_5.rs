//! Story 23-5 (D-23-5-02, -04, -06, -16, AC6 a) — `[host.a2a]` is an opt-in whose every
//! invalid shape is the typed `host_config_a2a` refusal; absent, the Host has no A2A surface.
#![cfg(feature = "network")]
#![forbid(unsafe_code)]

#[cfg(feature = "online-adapters")]
use maos_bin::host_a2a::{A2aCredential, INTENT_READ, INTENT_SEND};
use maos_bin::host_config::{HostConfig, HostConfigKind};

const FP: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000001";

/// A valid table, with `edit` applied to its text.
fn load(
    edit: impl Fn(String) -> String,
) -> Result<HostConfig, maos_bin::host_config::HostConfigError> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cert.pem"), b"c").unwrap();
    std::fs::write(dir.path().join("key.pem"), b"k").unwrap();
    let body = edit(format!(
        r#"
[host.a2a]
bind = "127.0.0.1:7643"
public_url = "https://agents.example.com/"
tls_cert = "cert.pem"
tls_key = "key.pem"

[[host.a2a.expose]]
spirit = "mira"
alias = "mira"

[[host.a2a.peer]]
name = "acme"
issuer = "https://idp.acme.example"
subject = "agent-7"
intents = {{ mira = ["a2a-task:send", "a2a-task:read"] }}

[[host.a2a.peer]]
name = "partner"
cert_fingerprint = "{FP}"
intents = {{ mira = ["a2a-task:read"] }}
"#
    ));
    let path = dir.path().join("host.toml");
    std::fs::write(&path, body).unwrap();
    HostConfig::load(&path)
}

#[cfg(feature = "online-adapters")]
fn refused(edit: impl Fn(String) -> String) -> String {
    let error = load(edit).expect_err("must be refused");
    assert_eq!(error.kind, HostConfigKind::A2a, "{error}");
    assert_eq!(error.kind.as_str(), "host_config_a2a");
    error.detail
}

#[test]
fn no_table_means_no_listener_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host.toml");
    std::fs::write(&path, "[host]\nregion = \"eu-west\"\n").unwrap();
    assert!(HostConfig::load(&path).unwrap().a2a().is_none());
}

#[cfg(feature = "online-adapters")]
#[test]
fn a_valid_table_is_admitted_with_default_deny_shapes() {
    let config = load(|s| s).expect("valid");
    let a2a = config.a2a().expect("table present");
    assert_eq!(a2a.public_url, "https://agents.example.com");
    assert_eq!(
        a2a.interface_url("mira"),
        "https://agents.example.com/a2a/mira"
    );
    assert_eq!(a2a.spirit_for("mira"), Some("mira"));
    assert_eq!(a2a.spirit_for("other"), None);
    let acme = a2a.peer("acme").unwrap();
    assert!(matches!(acme.credential, A2aCredential::Bearer { .. }));
    assert_eq!(acme.allowlists_for("mira").accept_allowlist.len(), 2);
    // A peer with no grant on an alias has the empty (deny) allowlist there.
    assert!(a2a
        .peer("partner")
        .unwrap()
        .allowlists_for("other")
        .accept_allowlist
        .is_empty());
    assert!(a2a.peer("partner").unwrap().intents["mira"].contains(INTENT_READ));
    assert!(!a2a.peer("partner").unwrap().intents["mira"].contains(INTENT_SEND));
    assert_eq!(a2a.limits.peer_queued, 8);
    assert_eq!(a2a.limits.host_queued, 128);
    let limits = a2a.limits.task_limits(Default::default());
    assert_eq!((limits.a2a_peer, limits.a2a_host), (8, 128));
}

/// Guards N1: one peer must not be able to fill the per-Spirit `a2a` room (half of the
/// Spirit's 32 queue slots: 16), so a `peer_queued` above it is refused typed at load; the
/// room itself is admitted.
#[cfg(feature = "online-adapters")]
#[test]
fn a_peer_cap_above_the_per_spirit_a2a_room_is_refused() {
    let room = maos_bin::directed_task::TaskLimits::default().outside_spirit_room();
    assert_eq!(room, 16);
    let detail = refused(|s| format!("{s}\n[host.a2a.limits]\npeer_queued = {}\n", room + 1));
    assert!(
        detail.contains("peer_queued") && detail.contains("16"),
        "{detail}"
    );
    let ok = load(|s| format!("{s}\n[host.a2a.limits]\npeer_queued = {room}\n")).expect("room");
    assert_eq!(ok.a2a().unwrap().limits.peer_queued as usize, room);
}

/// Guards N6: with no `audience` every exposed interface URL is an effective audience, and
/// the door's SSO audience equal to ANY of them (a trailing `/` ignored) refuses the boot;
/// with a configured `audience` only that one is compared.
#[cfg(feature = "online-adapters")]
#[test]
fn every_effective_audience_is_compared_with_the_doors_sso_audience() {
    let two = |s: String| format!("{s}\n[[host.a2a.expose]]\nspirit = \"zed\"\nalias = \"zed\"\n");
    // Default audiences: each interface URL.
    let config = load(two).unwrap();
    let a2a = config.a2a().unwrap();
    assert_eq!(
        a2a.effective_audiences(),
        vec![
            "https://agents.example.com/a2a/mira".to_owned(),
            "https://agents.example.com/a2a/zed".to_owned()
        ]
    );
    for door in [
        "https://agents.example.com/a2a/mira",
        "https://agents.example.com/a2a/zed/",
    ] {
        let error = a2a.refuse_door_audience(Some(door)).expect_err(door);
        assert_eq!(error.kind, HostConfigKind::A2a, "{door}");
    }
    assert!(a2a.refuse_door_audience(None).is_ok());
    assert!(a2a
        .refuse_door_audience(Some("https://sso.example.com/door"))
        .is_ok());
    // A configured audience is the only one compared.
    let config = load(|s| {
        two(s.replace(
            "tls_key = \"key.pem\"\n",
            "tls_key = \"key.pem\"\naudience = \"https://agents.example.com/a2a\"\n",
        ))
    })
    .unwrap();
    let a2a = config.a2a().unwrap();
    assert_eq!(
        a2a.effective_audiences(),
        vec!["https://agents.example.com/a2a".to_owned()]
    );
    assert!(a2a
        .refuse_door_audience(Some("https://agents.example.com/a2a"))
        .is_err());
    assert!(a2a
        .refuse_door_audience(Some("https://agents.example.com/a2a/mira"))
        .is_ok());
}

#[cfg(feature = "online-adapters")]
#[test]
fn every_invalid_table_is_refused_typed() {
    let cases: Vec<(&str, Box<dyn Fn(String) -> String>)> = vec![
        (
            "missing tls_cert",
            Box::new(|s| s.replace("tls_cert = \"cert.pem\"\n", "")),
        ),
        (
            "missing tls_key",
            Box::new(|s| s.replace("tls_key = \"key.pem\"\n", "")),
        ),
        (
            "tls_cert not a file",
            Box::new(|s| s.replace("cert.pem\"\ntls_key", "absent.pem\"\ntls_key")),
        ),
        (
            "unknown key",
            Box::new(|s| s.replace("bind = ", "surprise = 1\nbind = ")),
        ),
        (
            "bind not ip:port",
            Box::new(|s| s.replace("127.0.0.1:7643", "localhost:7643")),
        ),
        (
            "bind port 0",
            Box::new(|s| s.replace("127.0.0.1:7643", "127.0.0.1:0")),
        ),
        (
            "public_url http non-loopback",
            Box::new(|s| s.replace("https://agents.example.com/", "http://agents.example.com")),
        ),
        (
            "public_url http localhost name",
            Box::new(|s| s.replace("https://agents.example.com/", "http://localhost:7643")),
        ),
        (
            "public_url userinfo",
            Box::new(|s| s.replace("https://agents", "https://u:p@agents")),
        ),
        (
            "public_url query",
            Box::new(|s| s.replace("example.com/\"", "example.com/?x=1\"")),
        ),
        (
            "no expose",
            Box::new(|s| {
                s.replace(
                    "[[host.a2a.expose]]\nspirit = \"mira\"\nalias = \"mira\"\n",
                    "",
                )
            }),
        ),
        (
            "bad alias",
            Box::new(|s| s.replace("alias = \"mira\"", "alias = \"Mira/../x\"")),
        ),
        (
            "duplicate alias",
            Box::new(|s| {
                s.replace("[[host.a2a.peer]]\nname = \"acme\"", "[[host.a2a.expose]]\nspirit = \"nash\"\nalias = \"mira\"\n\n[[host.a2a.peer]]\nname = \"acme\"")
            }),
        ),
        (
            "no peer",
            Box::new(|s| s.split("[[host.a2a.peer]]").next().unwrap().to_owned()),
        ),
        (
            "peer without credential",
            Box::new(|s| {
                s.replace(
                    "issuer = \"https://idp.acme.example\"\nsubject = \"agent-7\"\n",
                    "",
                )
            }),
        ),
        (
            "peer with both credentials",
            Box::new(|s| {
                s.replace(
                    "subject = \"agent-7\"",
                    &format!("subject = \"agent-7\"\ncert_fingerprint = \"{FP}\""),
                )
            }),
        ),
        (
            "issuer without subject",
            Box::new(|s| s.replace("subject = \"agent-7\"\n", "")),
        ),
        (
            "issuer http non-loopback",
            Box::new(|s| s.replace("https://idp.acme", "http://idp.acme")),
        ),
        (
            "bad fingerprint",
            Box::new(|s| s.replace(FP, "sha256:abcd")),
        ),
        (
            "repeated credential",
            Box::new(|s| {
                s.replace(
                    &format!("cert_fingerprint = \"{FP}\""),
                    "issuer = \"https://idp.acme.example\"\nsubject = \"agent-7\"",
                )
            }),
        ),
        (
            "duplicate peer name",
            Box::new(|s| s.replace("name = \"partner\"", "name = \"acme\"")),
        ),
        (
            "intent on a non-exposed alias",
            Box::new(|s| {
                s.replace(
                    "intents = { mira = [\"a2a-task:read\"] }",
                    "intents = { ghost = [\"a2a-task:read\"] }",
                )
            }),
        ),
        (
            "unknown intent",
            Box::new(|s| {
                s.replace(
                    "\"a2a-task:read\"] }\n\n[[host.a2a.peer]]\nname = \"partner\"",
                    "\"a2a-task:admin\"] }\n\n[[host.a2a.peer]]\nname = \"partner\"",
                )
            }),
        ),
        (
            "cohort intent",
            Box::new(|s| {
                s.replace(
                    "intents = { mira = [\"a2a-task:read\"] }",
                    "intents = { mira = [\"cohort:digest-read\"] }",
                )
            }),
        ),
        (
            "peer with no grant",
            Box::new(|s| {
                s.replace(
                    "intents = { mira = [\"a2a-task:read\"] }",
                    "intents = { mira = [] }",
                )
            }),
        ),
        (
            "zero limit",
            Box::new(|s| format!("{s}\n[host.a2a.limits]\nconnections = 0\n")),
        ),
        // Guards R3: the 1..=3600 validation of `blocking_wait_secs` (a bound of 0 would fire
        // before the turn starts; one above an hour holds a connection slot too long).
        (
            "blocking wait of zero",
            Box::new(|s| format!("{s}\n[host.a2a.limits]\nblocking_wait_secs = 0\n")),
        ),
        (
            "blocking wait above an hour",
            Box::new(|s| format!("{s}\n[host.a2a.limits]\nblocking_wait_secs = 3601\n")),
        ),
        (
            "peer cap above host cap",
            Box::new(|s| format!("{s}\n[host.a2a.limits]\npeer_queued = 9\nhost_queued = 8\n")),
        ),
        (
            "host cap above half the Host",
            Box::new(|s| format!("{s}\n[host.a2a.limits]\nhost_queued = 257\n")),
        ),
        (
            "unknown limit",
            Box::new(|s| format!("{s}\n[host.a2a.limits]\nfoo = 1\n")),
        ),
        (
            "not a table",
            Box::new(|_| "[host]\na2a = \"yes\"\n".to_owned()),
        ),
    ];
    for (name, edit) in cases {
        let error = load(&edit).expect_err(name);
        assert_eq!(error.kind, HostConfigKind::A2a, "{name}: {error}");
    }
}

#[cfg(feature = "online-adapters")]
#[test]
fn http_to_a_literal_loopback_is_the_only_plain_url() {
    let config =
        load(|s| s.replace("https://agents.example.com/", "http://127.0.0.1:7643")).unwrap();
    assert_eq!(config.a2a().unwrap().public_url, "http://127.0.0.1:7643");
    let detail = refused(|s| s.replace("https://agents.example.com/", "http://agents.example.com"));
    assert!(detail.contains("public_url"), "{detail}");
}

#[cfg(not(feature = "online-adapters"))]
#[test]
fn configured_listener_is_refused_in_the_compiled_out_profile() {
    assert_eq!(
        load(|s| s).unwrap_err().kind,
        HostConfigKind::A2aUnsupportedBuild
    );
}

// ------------------------------------------------------------ outbound-only table (F6)

/// A `[host.a2a]` table that is `body` after the two TLS files exist beside the Host file.
#[cfg(feature = "online-adapters")]
fn load_body(body: &str) -> Result<HostConfig, maos_bin::host_config::HostConfigError> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cert.pem"), b"c").unwrap();
    std::fs::write(dir.path().join("key.pem"), b"k").unwrap();
    let path = dir.path().join("host.toml");
    std::fs::write(&path, body).unwrap();
    HostConfig::load(&path)
}

#[cfg(feature = "online-adapters")]
const OUTBOUND: &str = r#"
[[host.a2a.outbound]]
name = "partner"
card_url = "https://partner.example/.well-known/agent-card.json"
key = { kty = "EC", crv = "P-256", x = "AAAA", y = "BBBB" }
"#;

#[cfg(feature = "online-adapters")]
const INBOUND_TLS: &str = r#"
bind = "127.0.0.1:7643"
public_url = "https://agents.example.com"
tls_cert = "cert.pem"
tls_key = "key.pem"
"#;

#[cfg(feature = "online-adapters")]
const EXPOSE: &str = r#"
[[host.a2a.expose]]
spirit = "mira"
alias = "mira"
"#;

#[cfg(feature = "online-adapters")]
#[test]
fn outbound_entries_alone_are_a_valid_table_that_opens_no_listener() {
    let config = load_body(&format!("[host.a2a]\n{OUTBOUND}")).expect("outbound only is valid");
    let a2a = config.a2a().expect("the table is present");
    assert!(!a2a.listens(), "no inbound key, no listener");
    assert!(a2a.expose.is_empty() && a2a.peers.is_empty());
    // The operator's task quotas still read from the same table.
    let with_limits = load_body(&format!(
        "[host.a2a]\n{OUTBOUND}\n[host.a2a.limits]\npeer_queued = 4\n"
    ))
    .expect("limits beside outbound entries");
    assert_eq!(with_limits.a2a().unwrap().limits.peer_queued, 4);
    // The full inbound table still listens.
    assert!(load(|s| s).unwrap().a2a().unwrap().listens());
    assert!(load_body(&format!(
        "[host.a2a]\n{INBOUND_TLS}{EXPOSE}\n[[host.a2a.peer]]\nname = \"acme\"\n\
         issuer = \"https://idp.acme.example\"\nsubject = \"agent-7\"\n\
         intents = {{ mira = [\"a2a-task:read\"] }}\n{OUTBOUND}"
    ))
    .unwrap()
    .a2a()
    .unwrap()
    .listens());
}

#[cfg(feature = "online-adapters")]
#[test]
fn an_inbound_key_makes_a_listener_table_whose_every_rule_applies() {
    let detail = |body: String| {
        let error = load_body(&body).expect_err("must be refused");
        assert_eq!(error.kind, HostConfigKind::A2a, "{error}");
        error.detail
    };
    // `expose` without `bind` and TLS.
    let d = detail(format!("[host.a2a]\n{EXPOSE}{OUTBOUND}"));
    assert!(d.contains("missing field `bind`"), "{d}");
    // `bind` and TLS without `expose`.
    let d = detail(format!("[host.a2a]\n{INBOUND_TLS}{OUTBOUND}"));
    assert!(d.contains("no [[host.a2a.expose]]"), "{d}");
    // Any other inbound key alone.
    for key in [
        "audience = \"https://agents.example.com/a2a\"\n",
        "public_url = \"https://agents.example.com\"\n",
        "tls_cert = \"cert.pem\"\n",
    ] {
        let d = detail(format!("[host.a2a]\n{key}{OUTBOUND}"));
        assert!(d.contains("missing field"), "{key}: {d}");
    }
    // A table with nothing in it at all.
    let d = detail("[host.a2a]\n".to_owned());
    assert!(d.contains("missing field `bind`"), "{d}");
    let d = detail("[host.a2a]\n[host.a2a.limits]\npeer_queued = 4\n".to_owned());
    assert!(d.contains("missing field `bind`"), "{d}");
    // Listener fields with no peer.
    let d = detail(format!("[host.a2a]\n{INBOUND_TLS}{EXPOSE}{OUTBOUND}"));
    assert!(d.contains("no [[host.a2a.peer]]"), "{d}");
}

// ------------------------------------------------------------ outbound bearer file (F8)

#[cfg(all(feature = "online-adapters", unix))]
mod bearer_file {
    use super::HostConfigKind;
    use maos_bin::host_config::HostConfig;
    use std::os::unix::fs::{symlink, PermissionsExt as _};
    use std::path::Path;

    /// The outbound peers of a Host file whose `partner.token` is made by `setup`.
    fn peers(setup: impl Fn(&Path)) -> Result<usize, maos_bin::host_config::HostConfigError> {
        let dir = tempfile::tempdir().unwrap();
        setup(dir.path());
        let jwk = {
            let pkcs8 = maos_a2a_http::CardSigner::generate_pkcs8().unwrap();
            maos_a2a_http::CardSigner::from_pkcs8(&pkcs8)
                .unwrap()
                .public_jwk()
        };
        let fields: Vec<String> = jwk
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| format!("{k} = {}", serde_json::to_string(v).unwrap()))
            .collect();
        let path = dir.path().join("host.toml");
        std::fs::write(
            &path,
            format!(
                "[host.a2a]\n[[host.a2a.outbound]]\nname = \"partner\"\n\
                 card_url = \"https://partner.example/.well-known/agent-card.json\"\n\
                 bearer_file = \"partner.token\"\nkey = {{ {} }}\n",
                fields.join(", ")
            ),
        )
        .unwrap();
        let config = HostConfig::load(&path)?;
        config
            .a2a()
            .unwrap()
            .outbound_peers()
            .map(|peers| peers.len())
    }

    fn token(mode: u32, bytes: &[u8]) -> impl Fn(&Path) + '_ {
        move |dir| {
            let file = dir.join("partner.token");
            std::fs::write(&file, bytes).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    }

    fn detail(result: Result<usize, maos_bin::host_config::HostConfigError>) -> String {
        let error = result.expect_err("must be refused");
        assert_eq!(error.kind, HostConfigKind::A2a, "{error}");
        error.detail
    }

    #[test]
    fn a_private_regular_file_is_read_and_its_trailing_newline_trimmed() {
        assert_eq!(peers(token(0o600, b"abc.def.ghi\n")).unwrap(), 1);
        assert_eq!(peers(token(0o400, b"abc.def.ghi\r\n")).unwrap(), 1);
        let dir = tempfile::tempdir().unwrap();
        token(0o600, b"abc.def.ghi\r\n\n")(dir.path());
        assert_eq!(
            maos_bin::host_a2a::read_outbound_bearer(&dir.path().join("partner.token")).unwrap(),
            "abc.def.ghi"
        );
        // Exactly the cap is accepted.
        let at_cap = vec![b'a'; 4096];
        assert_eq!(peers(token(0o600, &at_cap)).unwrap(), 1);
    }

    #[test]
    fn a_file_others_can_read_is_refused() {
        for mode in [0o644, 0o640, 0o604, 0o666] {
            let d = detail(peers(token(mode, b"abc.def\n")));
            assert!(d.contains("lets others read"), "{mode:o}: {d}");
            assert!(!d.contains("abc.def"), "the token is never in the refusal");
        }
    }

    #[test]
    fn a_symlink_is_refused() {
        let d = detail(peers(|dir| {
            let real = dir.join("real.token");
            std::fs::write(&real, b"abc.def\n").unwrap();
            std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
            symlink(&real, dir.join("partner.token")).unwrap();
        }));
        assert!(d.contains("not a regular file"), "{d}");
    }

    #[test]
    fn a_directory_is_refused() {
        let d = detail(peers(|dir| {
            std::fs::create_dir(dir.join("partner.token")).unwrap()
        }));
        assert!(d.contains("not a regular file"), "{d}");
    }

    #[test]
    fn an_over_size_file_is_refused() {
        let too_big = vec![b'a'; 4097];
        let d = detail(peers(token(0o600, &too_big)));
        assert!(d.contains("exceeds 4096 bytes"), "{d}");
    }

    #[test]
    fn a_file_empty_after_the_trim_is_refused() {
        for body in [&b""[..], b"\n", b"\r\n\r\n"] {
            let d = detail(peers(token(0o600, body)));
            assert!(d.contains("empty"), "{body:?}: {d}");
        }
    }

    #[test]
    fn a_missing_file_is_refused() {
        let d = detail(peers(|_| {}));
        assert!(d.contains("unreadable"), "{d}");
    }
}
