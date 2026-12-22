#![forbid(unsafe_code)]

//! Story 35.9 (E35 C-8, AD-24) — the `claim.hole2.operator` leg of `maos verify --offline`: an
//! off-host operator can reach the Host only with a verified per-request assertion.
//!
//! Where the build has online adapters the leg re-derives the claim from the production pieces,
//! over loopback and scratch material only:
//!
//! 1. the production [`HostConfig`] loader refuses a `[host.remote_door]` file with no SSO
//!    (`host_config_remote_door_sso`) and admits the same file once SSO keys are present;
//! 2. the production [`SyncDriver`] and [`DoorHandler`] in [`DoorMode::RemoteAssertion`] serve a
//!    scratch certificate on `127.0.0.1:0`, and a real TLS client sends a request that carries a
//!    bearer and no assertion (400), a bearer and an assertion (400), no assertion (401), and an
//!    assertion alone (401 from the scripted verifier, which is consulted for that request only).
//!
//! The verdict fails when the loader admits the table without SSO, when any bearer-carrying
//! request is not refused 400 `operator_bearer_offhost`, when a request with no assertion is not
//! refused 401 `operator_assertion_required`, or when the verifier is consulted for anything
//! else. Without online adapters the leg reports the loader's `remote_door_unsupported_build`
//! refusal as its evidence (D-35.9-13 C). The Host's own file holds no table the leg could read
//! (`EffectiveSettings` is scalar), so the evidence names the Host's SSO state and judges nothing
//! about it.

use std::path::Path;

// maos-control: remote_operator_door
#[cfg(feature = "network")]
use maos_domain::invariants::Violation;

use crate::effective_settings::EffectiveSettings;
#[cfg(feature = "network")]
use crate::host_config::HostConfig;
#[cfg(feature = "network")]
use crate::verify_exercises::Measured;
use crate::verify_exercises::{Produced, Unavailable};

#[cfg(feature = "network")]
const INVARIANT: &str = "hole 2";

#[cfg(feature = "network")]
fn step<T, E>(result: Result<T, E>, what: &str) -> Result<T, Unavailable> {
    result.map_err(|_| Unavailable(format!("{what} failed")))
}

/// The Host's SSO state as the settings view resolves it: reported, never judged.
#[cfg(feature = "network")]
fn host_sso(settings: &EffectiveSettings) -> &'static str {
    let configured = [
        "MAOS_SSO_ISSUERS",
        "MAOS_SSO_JWKS",
        "MAOS_SSO_DISCOVERY_ISSUER",
    ]
    .iter()
    .any(|name| settings.is_set(name));
    if configured {
        "this Host configures SSO"
    } else {
        "this Host configures no SSO (a remote door would be refused host_config_remote_door_sso)"
    }
}

/// A Host file with a `[host.remote_door]` table, over certificate and key files in the same
/// directory, with or without the three SSO keys.
#[cfg(feature = "network")]
fn host_file(with_sso: bool) -> String {
    let sso = if with_sso {
        "sso_issuers = [\"https://idp.example\"]\nsso_audience = \"maos-door\"\nsso_jwks_file = \"jwks.json\"\n"
    } else {
        ""
    };
    format!(
        "[host]\n{sso}\n[host.remote_door]\nbind = \"127.0.0.1:7601\"\ntls_cert = \"door.pem\"\ntls_key = \"door.key\"\n"
    )
}

/// Load `body` as a Host file in `dir` with an empty environment: the verdict is about the file.
#[cfg(feature = "network")]
fn load_refusal(dir: &Path, name: &str, body: &str) -> Result<Option<&'static str>, Unavailable> {
    let path = dir.join(name);
    step(std::fs::write(&path, body), "write the scratch Host file")?;
    Ok(HostConfig::load_with(&path, &|_| None)
        .err()
        .map(|error| error.kind.as_str()))
}

// ─── the build without online adapters ─────────────────────────────────────────────────────────

/// The verdict of a build that cannot serve the table: the loader must refuse it
/// `remote_door_unsupported_build`, never admit or ignore it.
#[cfg(all(feature = "network", not(feature = "online-adapters")))]
pub(crate) fn judge_unsupported(refusal: Option<&str>) -> Result<(), Violation> {
    if refusal == Some("remote_door_unsupported_build") {
        Ok(())
    } else {
        Err(Violation {
            invariant: INVARIANT,
            rule: "a build without online adapters did not refuse [host.remote_door] remote_door_unsupported_build",
        })
    }
}

/// `claim.hole2.operator` for a build without online adapters.
#[cfg(all(feature = "network", not(feature = "online-adapters")))]
pub fn hole2(base: &Path, settings: &EffectiveSettings) -> Produced {
    let dir = base.join("hole2");
    step(std::fs::create_dir_all(&dir), "scratch directory")?;
    // Everything else valid (SSO keys and their key set present): only the build can refuse.
    step(
        std::fs::write(dir.join("jwks.json"), br#"{"keys":[]}"#),
        "write the scratch key set",
    )?;
    let refusal = load_refusal(&dir, "unsupported.toml", &host_file(true))?;
    Ok(Measured {
        judged: judge_unsupported(refusal),
        evidence: format!(
            "this build has no online adapters: the loader refuses [host.remote_door] ({}); {}",
            refusal.unwrap_or("admitted"),
            host_sso(settings)
        ),
    })
}

// ─── a build without the Host file loader ──────────────────────────────────────────────────────

/// Without `network` there is no Host file loader and no TLS listener to exercise: no evidence, so
/// the leg is SKIPPED, never a pass.
#[cfg(not(feature = "network"))]
pub fn hole2(_: &Path, _: &EffectiveSettings) -> Produced {
    Err(Unavailable(
        "no evidence: this build has no Host file loader and no TLS listener to exercise"
            .to_owned(),
    ))
}

// ─── the build with online adapters ────────────────────────────────────────────────────────────

/// One reply of the remote face: status and body.
#[cfg(feature = "online-adapters")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reply {
    pub status: u16,
    pub body: String,
}

/// Everything the online leg observed; [`judge`] is a pure function of it.
#[cfg(feature = "online-adapters")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Observation {
    /// The code the loader refused the table with when no SSO was configured.
    pub loader_without_sso: Option<&'static str>,
    /// The loader admitted the same table once SSO keys were present (the leg's control).
    pub loader_with_sso_admitted: bool,
    pub bearer_only: Reply,
    pub bearer_and_assertion: Reply,
    pub no_assertion: Reply,
    pub assertion_only: Reply,
    /// How many times the scripted verifier was consulted over all four requests.
    pub verifier_calls: usize,
}

#[cfg(feature = "online-adapters")]
fn refused(reply: &Reply, status: u16, code: &str) -> bool {
    reply.status == status && reply.body.contains(code)
}

/// The verdict: a door that admits a bearer, or admits a request with no assertion, fails.
#[cfg(feature = "online-adapters")]
pub(crate) fn judge(seen: &Observation) -> Result<(), Violation> {
    let violation = |rule: &'static str| {
        Err(Violation {
            invariant: INVARIANT,
            rule,
        })
    };
    if seen.loader_without_sso != Some("host_config_remote_door_sso") {
        return violation(
            "the production loader did not refuse [host.remote_door] without SSO host_config_remote_door_sso",
        );
    }
    if !seen.loader_with_sso_admitted {
        return violation(
            "the production loader refused [host.remote_door] although SSO was configured (the leg's control)",
        );
    }
    if !refused(&seen.bearer_only, 400, "operator_bearer_offhost") {
        return violation(
            "a TLS request carrying a bearer and no assertion was not refused 400 operator_bearer_offhost",
        );
    }
    if !refused(&seen.bearer_and_assertion, 400, "operator_bearer_offhost") {
        return violation(
            "a TLS request carrying a bearer and an assertion was not refused 400 operator_bearer_offhost",
        );
    }
    if !refused(&seen.no_assertion, 401, "operator_assertion_required") {
        return violation(
            "a TLS request carrying no assertion was not refused 401 operator_assertion_required",
        );
    }
    if seen.assertion_only.status != 401 || seen.verifier_calls != 1 {
        return violation(
            "the remote face did not consult its verifier for exactly the one request that carried an assertion and no bearer",
        );
    }
    Ok(())
}

#[cfg(feature = "online-adapters")]
mod online {
    use super::*;
    use crate::host_remote_door::RemoteDoorLimits;
    use crate::tls_listener::{serve_door, EndpointConfig, KeySource, SyncDriver};
    use maos_control::{
        AdmittedCommand, Assertion, AuthnFailure, DaemonStatusRow, DoorHandler, DoorMode,
        OperatorCommand, OperatorCommandPort, OperatorOutcome, OperatorSubmission,
        OrchestratorStatusRow, RevocationRow, SandboxReportSource, SpiritStatusRow,
    };
    use maos_domain::ports::OperatorPrincipal;
    use maos_domain::sandbox::SandboxInspectReport;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(5);
    /// A syntactically valid compact JWT that no verifier would accept.
    const ASSERTION: &str = "scratch.assertion.signature";

    struct NoSandbox;

    impl SandboxReportSource for NoSandbox {
        fn sandbox_report(&self, _spirit_id: &str) -> Option<SandboxInspectReport> {
            None
        }
    }

    /// The scripted verifier: counts every consultation and accepts nothing. The default bearer
    /// path stays the trait's fail-closed `Unavailable`, so a request that reached it would not
    /// be a 400 or a 401 and would fail the verdict.
    struct ScriptedVerifier {
        consulted: AtomicUsize,
    }

    impl OperatorCommandPort for ScriptedVerifier {
        fn authenticate_remote(
            &self,
            _assertion: &Assertion,
        ) -> Result<OperatorPrincipal, AuthnFailure> {
            self.consulted.fetch_add(1, Ordering::SeqCst);
            Err(AuthnFailure::Invalid)
        }

        fn submit(
            &self,
            _admitted: AdmittedCommand,
            _command: OperatorCommand,
            _deadline: Duration,
        ) -> OperatorSubmission {
            // No route is reachable without a principal; a closed channel answers "internal".
            let (_sender, completion) = mpsc::channel();
            OperatorSubmission {
                operation_id: String::new(),
                state: Arc::new(AtomicU8::new(0)),
                completion,
            }
        }

        fn spirit_status(&self, _spirit_id: &str) -> Option<SpiritStatusRow> {
            None
        }

        fn daemon_status(&self) -> DaemonStatusRow {
            DaemonStatusRow {
                pid: 0,
                boot_nonce: String::new(),
                version: String::new(),
                spirit_ids: Vec::new(),
                lifecycle_states: Vec::new(),
                audit_degraded: false,
                audit_drop_count: 0,
                audit_store_writable: true,
            }
        }

        fn orchestrator_status(&self, _spirit_id: &str) -> Option<OrchestratorStatusRow> {
            None
        }

        fn applied_revocations(&self) -> Vec<RevocationRow> {
            Vec::new()
        }

        fn skills_status(&self, _entry: Option<&str>, _roots: &[String]) -> OperatorOutcome {
            OperatorOutcome::NotFound {
                code: "not_found".to_owned(),
                detail: String::new(),
            }
        }
    }

    /// One TLS request to `addr`, trusting exactly `cert_der`; the reply's status and body.
    fn tls_request(addr: SocketAddr, cert_der: &[u8], request: &str) -> Result<Reply, Unavailable> {
        use rustls::pki_types::{CertificateDer, ServerName};
        let mut roots = rustls::RootCertStore::empty();
        step(
            roots.add(CertificateDer::from(cert_der.to_vec())),
            "trust the scratch certificate",
        )?;
        let config = step(
            rustls::ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions(),
            "client TLS versions",
        )?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let name = step(ServerName::try_from("localhost"), "server name")?;
        let tcp = step(
            TcpStream::connect_timeout(&addr, TIMEOUT),
            "connect to the scratch door",
        )?;
        step(tcp.set_read_timeout(Some(TIMEOUT)), "read timeout")?;
        step(tcp.set_write_timeout(Some(TIMEOUT)), "write timeout")?;
        let connection = step(
            rustls::ClientConnection::new(Arc::new(config), name),
            "client session",
        )?;
        let mut tls = rustls::StreamOwned::new(connection, tcp);
        step(tls.write_all(request.as_bytes()), "send the request")?;
        step(tls.flush(), "flush the request")?;
        let mut bytes = Vec::new();
        // A close without close_notify after the reply is how the door ends a connection.
        let _ = tls.read_to_end(&mut bytes);
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        let status = raw
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| Unavailable("the scratch door answered no HTTP status".to_owned()))?;
        let body = raw
            .split_once("\r\n\r\n")
            .map_or(String::new(), |(_, body)| body.to_owned());
        Ok(Reply { status, body })
    }

    fn request(headers: &[&str]) -> String {
        let mut text = "GET /v1/daemon HTTP/1.1\r\nHost: door\r\n".to_owned();
        for header in headers {
            text.push_str(header);
            text.push_str("\r\n");
        }
        text.push_str("Connection: close\r\n\r\n");
        text
    }

    pub(super) fn observe(dir: &Path) -> Result<Observation, Unavailable> {
        let made = step(
            rcgen::generate_simple_self_signed(vec![
                "localhost".to_owned(),
                "127.0.0.1".to_owned(),
            ]),
            "scratch certificate",
        )?;
        let (cert, key) = (dir.join("door.pem"), dir.join("door.key"));
        step(
            std::fs::write(&cert, made.cert.pem()),
            "write the scratch certificate",
        )?;
        step(
            std::fs::write(&key, made.key_pair.serialize_pem()),
            "write the scratch key",
        )?;
        step(
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)),
            "restrict the scratch key",
        )?;
        step(
            std::fs::write(dir.join("jwks.json"), br#"{"keys":[]}"#),
            "write the scratch key set",
        )?;
        let loader_without_sso = load_refusal(dir, "no_sso.toml", &host_file(false))?;
        let loader_with_sso_admitted =
            load_refusal(dir, "with_sso.toml", &host_file(true))?.is_none();

        let verifier = Arc::new(ScriptedVerifier {
            consulted: AtomicUsize::new(0),
        });
        let handler = Arc::new(DoorHandler::new(
            Arc::new(NoSandbox),
            None,
            None,
            None,
            Some(Arc::clone(&verifier) as Arc<dyn OperatorCommandPort>),
        ));
        let mode = DoorMode::RemoteAssertion { request: TIMEOUT };
        let config = EndpointConfig {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            cert,
            key: KeySource::Path(key),
            limits: RemoteDoorLimits {
                connections: 4,
                handshake_secs: 5,
                request_secs: 5,
            },
        };
        let mut server = step(
            SyncDriver::start(&config, serve_door(handler, mode)),
            "start the scratch remote door",
        )?;
        let addr = server.local_addr();
        let der = made.cert.der().to_vec();
        let assertion = format!("X-Maos-Operator-Assertion: {ASSERTION}");
        let probe = |headers: &[&str]| tls_request(addr, &der, &request(headers));
        let outcome: Result<Observation, Unavailable> = (|| {
            Ok(Observation {
                loader_without_sso,
                loader_with_sso_admitted,
                bearer_only: probe(&["Authorization: Bearer scratch-door-bearer"])?,
                bearer_and_assertion: probe(&[
                    "Authorization: Bearer scratch-door-bearer",
                    &assertion,
                ])?,
                no_assertion: probe(&[])?,
                assertion_only: probe(&[&assertion])?,
                verifier_calls: 0,
            })
        })();
        server.shutdown();
        let mut seen: Observation = outcome?;
        seen.verifier_calls = verifier.consulted.load(Ordering::SeqCst);
        Ok(seen)
    }
}

/// `claim.hole2.operator` for a build with online adapters.
#[cfg(feature = "online-adapters")]
pub fn hole2(base: &Path, settings: &EffectiveSettings) -> Produced {
    let dir = base.join("hole2");
    step(std::fs::create_dir_all(&dir), "scratch directory")?;
    let seen = online::observe(&dir)?;
    Ok(Measured {
        judged: judge(&seen),
        evidence: format!(
            "loader: [host.remote_door] without SSO refused ({}), with SSO admitted ({}); TLS \
             requests: bearer-only {}, bearer+assertion {}, no assertion {}, assertion-only {}; \
             verifier consulted {} time(s); {}",
            seen.loader_without_sso.unwrap_or("admitted"),
            seen.loader_with_sso_admitted,
            seen.bearer_only.status,
            seen.bearer_and_assertion.status,
            seen.no_assertion.status,
            seen.assertion_only.status,
            seen.verifier_calls,
            host_sso(settings)
        ),
    })
}

#[cfg(all(test, feature = "network"))]
mod tests {
    use super::*;

    /// The refusing observation: what the production face gives.
    #[cfg(feature = "online-adapters")]
    fn production() -> Observation {
        let reply = |status, body: &str| Reply {
            status,
            body: body.to_owned(),
        };
        Observation {
            loader_without_sso: Some("host_config_remote_door_sso"),
            loader_with_sso_admitted: true,
            bearer_only: reply(400, r#"{"error":"operator_bearer_offhost"}"#),
            bearer_and_assertion: reply(400, r#"{"error":"operator_bearer_offhost"}"#),
            no_assertion: reply(401, r#"{"error":"operator_assertion_required"}"#),
            assertion_only: reply(401, r#"{"error":"unauthorized"}"#),
            verifier_calls: 1,
        }
    }

    #[cfg(feature = "online-adapters")]
    #[test]
    fn the_judge_passes_what_the_production_face_answers() {
        assert_eq!(judge(&production()), Ok(()));
    }

    /// A door that accepts a bearer, one that accepts a request with no assertion, one that
    /// consults the verifier for a bearer, and a loader that admits the table without SSO each
    /// fail the leg.
    #[cfg(feature = "online-adapters")]
    #[test]
    fn the_judge_fails_a_door_that_accepts_a_bearer_or_an_unauthenticated_request() {
        let ok = Reply {
            status: 200,
            body: "{}".to_owned(),
        };
        let mutations: [fn(&mut Observation, Reply); 5] = [
            |seen, reply| seen.bearer_only = reply,
            |seen, reply| seen.bearer_and_assertion = reply,
            |seen, reply| seen.no_assertion = reply,
            |seen, _| seen.verifier_calls = 2,
            |seen, _| seen.loader_without_sso = None,
        ];
        for (index, mutate) in mutations.into_iter().enumerate() {
            let mut seen = production();
            mutate(&mut seen, ok.clone());
            let violation = judge(&seen).expect_err(&format!("mutation {index} must fail the leg"));
            assert_eq!(violation.invariant, "hole 2", "mutation {index}");
        }
        // A bearer refused for the wrong reason is not the claim either.
        let mut seen = production();
        seen.bearer_only = Reply {
            status: 401,
            body: r#"{"error":"unauthorized"}"#.to_owned(),
        };
        assert!(judge(&seen).is_err());
        // A leg whose control (the table with SSO) is refused proves nothing about the refusal.
        let mut seen = production();
        seen.loader_with_sso_admitted = false;
        assert!(judge(&seen).is_err());
    }

    /// The production leg over the production face: the whole path through TLS.
    #[cfg(feature = "online-adapters")]
    #[test]
    fn the_leg_passes_over_the_production_remote_face() {
        let dir = tempfile::tempdir().unwrap();
        let measured = hole2(dir.path(), &EffectiveSettings::default()).expect("measurable");
        assert_eq!(measured.judged, Ok(()), "{}", measured.evidence);
        assert!(
            measured.evidence.contains("bearer-only 400"),
            "{}",
            measured.evidence
        );
        assert!(
            measured.evidence.contains("no assertion 401"),
            "{}",
            measured.evidence
        );
    }

    #[cfg(all(feature = "network", not(feature = "online-adapters")))]
    #[test]
    fn a_build_without_online_adapters_must_refuse_the_table_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let measured = hole2(dir.path(), &EffectiveSettings::default()).expect("measurable");
        assert_eq!(measured.judged, Ok(()), "{}", measured.evidence);
        assert!(judge_unsupported(None).is_err());
        assert!(judge_unsupported(Some("host_config_remote_door")).is_err());
    }
}
