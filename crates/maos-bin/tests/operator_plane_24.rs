//! Epic 24 — the multi-operator control plane's single hermetic exit.
//! `cargo test --locked --offline -p maos-bin --test operator_plane_24`.
//!
//! Created by Story 24.1 (operator principal and door authorization); 24.2–24.6 APPEND their
//! own sessions at the marked place at the end of this file and reuse the fixtures below.
//!
//! # What is real
//! * **The daemon**: the production loopback `OperatorHttpServer` over the real `OperatorDoor`
//!   (real scheduler, real Transparency Log / Approval Decision Log in a temp dir, real worker
//!   pipeline) with the real `OperatorAdmission`: Cedar policy FILES in temp dirs, and the
//!   production `RuntimeVerifier` over a real `EnterpriseRuntime` and the real `OidcVerifier`
//!   (ES256). Keys are generated at test time (`ring`); no private key is committed.
//! * **The CLI**: the shipped `maosctl` binary, spawned with an isolated home, reading its
//!   assertion from a protected file (the value never enters argv).
//! * **The children**: the shipped `maos` binary in `legal-hold-release` / `collective-erase`
//!   one-shot mode against an isolated store, with installer trust provided through the
//!   debug-build-only seam (`operator_trust_fixture_24_1`).
//!
//! # What is scripted (and why)
//! * The door's `DoorProbe` (barriers and write-fault injection at the four admission/receipt
//!   boundaries) and a counting wrapper around the command port, so "zero submissions" is a
//!   counter, not an inference.
//! * The daemon's verifier reads the wall clock (`maos-sso` `now_ns`, no injected clock), so
//!   expiry at the door is exercised with tokens whose `exp`/`nbf` are really in the past /
//!   future. The receiver-freshness boundary is exercised at controlled time through the pure
//!   `verify_delegated_validity` (the contract 24.5's receiver repeats).
//!
//! No hosted service, no ambient credentials, no timing sleeps: waits are barriers (`Gate`,
//! channels) or the bounded polls of the shared rig. Every test owns its temp dirs and port.
//!
//! # Plants
//! Each AC test names its one-site plant (anchor verbatim, mutation, expected red test). They are
//! NOT applied here; run each against a green baseline and restore by hash.
#![cfg(all(feature = "network", unix))]
#![forbid(unsafe_code)]

#[path = "support/operator_plane_support_24.rs"]
mod operator_plane_support_24;
#[path = "support/operator_trust_fixture_24_1.rs"]
mod operator_trust_fixture_24_1;
#[path = "support/shell_world_16_2.rs"]
#[allow(dead_code)]
mod shell_world;

use std::fs;
use std::io::Write;
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

use maos_bin::enterprise_identity::{EnterpriseConfig, EnterpriseRuntime};
use maos_bin::operator_oneshot::{EXIT_FORBIDDEN, EXIT_TRUST, EXIT_UNAUTHENTICATED};
use maos_bin::operator_wiring::{OperatorVerifier, RuntimeVerifier};
use maos_control::{
    Admission, DenyReason, OperatorAction, OperatorAuthorizer, OperatorTarget, PolicyOutcome,
    SubmitOutcome,
};
use maos_domain::ports::{
    capped_delegation_deadline, verify_delegated_validity, ActorProjection, DecisionStage,
    DelegatedValidityError, DelegationBinding, IdentityAssertionPort, OperatorActorKind,
    OperatorDecisionRecord, OperatorPrincipal, TrustedRuleLoader, UtcNumericDate,
};
use maos_pdp::{OperatorPolicy, OperatorPolicyQuery, OperatorVerdict};
use maos_sso::{OidcAlgorithm, OidcVerifier};
use operator_plane_support_24::*;
#[path = "support/ask_task_host_24_1.rs"]
mod ask_task_host_24_1;
use ask_task_host_24_1::LogHost;
use operator_trust_fixture_24_1::InstalledTrust;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Shared fixtures (24.2–24.6 reuse these)
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// The audience the daemon (and every installed child trust) is configured for.
const AUD: &str = "maos-door";
/// A fixed, past `iat` shared by every fixture token.
const IAT: u64 = 1_700_000_000;
/// Year 2096: valid for the lifetime of any test, and the receiver-freshness `expires_at`.
const FAR: u64 = 4_000_000_000;
/// Year 2023: really expired for the daemon's wall-clock verifier.
const LONG_PAST: u64 = 1_700_000_100;

fn b64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(char::from(ALPHABET[(n >> 18 & 63) as usize]));
        out.push(char::from(ALPHABET[(n >> 12 & 63) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(ALPHABET[(n >> 6 & 63) as usize]));
        }
        if chunk.len() > 2 {
            out.push(char::from(ALPHABET[(n & 63) as usize]));
        }
    }
    out
}

/// One identity provider: a P-256 key generated NOW, its issuer and `kid`.
struct Idp {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
    issuer: &'static str,
    kid: &'static str,
}

impl Idp {
    fn new(issuer: &'static str, kid: &'static str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .expect("generate a P-256 key");
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .expect("load the generated key");
        Self {
            pair,
            rng,
            issuer,
            kid,
        }
    }

    fn jwk(&self) -> Value {
        let point = self.pair.public_key().as_ref();
        json!({ "kty": "EC", "crv": "P-256", "kid": self.kid, "alg": "ES256", "use": "sig",
                "x": b64url(&point[1..33]), "y": b64url(&point[33..65]) })
    }

    fn sign(&self, claims: &Value) -> String {
        let header = json!({ "alg": "ES256", "typ": "JWT", "kid": self.kid });
        let signing_input = format!(
            "{}.{}",
            b64url(header.to_string().as_bytes()),
            b64url(claims.to_string().as_bytes())
        );
        let signature = self
            .pair
            .sign(&self.rng, signing_input.as_bytes())
            .expect("sign");
        format!("{signing_input}.{}", b64url(signature.as_ref()))
    }

    fn token_with(
        &self,
        sub: &str,
        aud: Value,
        iat: Option<u64>,
        nbf: Option<u64>,
        exp: u64,
    ) -> String {
        let mut claims = json!({ "iss": self.issuer, "sub": sub, "aud": aud, "exp": exp });
        if let Some(iat) = iat {
            claims["iat"] = json!(iat);
        }
        if let Some(nbf) = nbf {
            claims["nbf"] = json!(nbf);
        }
        self.sign(&claims)
    }

    fn token(&self, sub: &str) -> String {
        self.token_with(sub, json!(AUD), Some(IAT), None, FAR)
    }
}

/// A static JWKS naming every key of `idps`.
fn jwks(idps: &[&Idp]) -> String {
    json!({ "keys": idps.iter().map(|idp| idp.jwk()).collect::<Vec<_>>() }).to_string()
}

/// Every credential the sessions present, signed by the generated keys.
struct Tokens {
    /// `IDP_A` / `alice`.
    alice: String,
    /// `IDP_A` / `bob`.
    bob: String,
    /// `IDP_B` / `alice`: the same `sub` as Alice, another issuer, so another person.
    mallory: String,
    /// Alice's claims, `exp` really in the past.
    expired: String,
    /// Alice's claims, `nbf` really in the future.
    not_yet: String,
    /// Alice's claims, an audience the daemon is not configured for.
    wrong_audience: String,
    /// Alice's claims under the trusted `kid`, signed by a key nobody trusts.
    rogue: String,
    /// Alice, `aud` = `["other", AUD]`: the configured audience is the SECOND entry.
    multi_audience: String,
}

impl Tokens {
    fn new(a: &Idp, b: &Idp, rogue: &Idp) -> Self {
        Self {
            alice: a.token("alice"),
            bob: a.token("bob"),
            mallory: b.token("alice"),
            expired: a.token_with("alice", json!(AUD), Some(IAT), None, LONG_PAST),
            not_yet: a.token_with("alice", json!(AUD), Some(IAT), Some(FAR - 100), FAR),
            wrong_audience: a.token_with("alice", json!("someone-else"), Some(IAT), None, FAR),
            rogue: rogue.token("alice"),
            multi_audience: a.token_with("alice", json!(["other", AUD]), Some(IAT), None, FAR),
        }
    }

    fn all(&self) -> Vec<&str> {
        vec![
            &self.alice,
            &self.bob,
            &self.mallory,
            &self.expired,
            &self.not_yet,
            &self.wrong_audience,
            &self.rogue,
            &self.multi_audience,
        ]
    }
}

/// How the daemon's SSO is composed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Posture {
    /// Configured and healthy: every request needs one valid assertion.
    On,
    /// Explicitly off: only the labelled `single-bearer` exists.
    Off,
    /// Configured but the verifier cannot be consulted.
    Down,
}

fn runtime_verifier(
    config: EnterpriseConfig,
    port: Option<Arc<dyn IdentityAssertionPort>>,
) -> Arc<dyn OperatorVerifier> {
    Arc::new(RuntimeVerifier(Arc::new(EnterpriseRuntime::from_ports(
        config, port, None, None, None, None, None, 0,
    ))))
}

/// One single-issuer verifier per identity provider: each issuer is bound to ITS OWN key set
/// (a pooled static JWKS cannot say which issuer owns which `kid`, so the verifier refuses more
/// than one issuer). A token is accepted when the verifier of the issuer that signed it accepts
/// it; otherwise the first verifier's refusal stands.
struct PerIssuer(Vec<OidcVerifier>);

impl PerIssuer {
    fn new(idps: &[&Idp]) -> Self {
        Self(
            idps.iter()
                .map(|idp| {
                    OidcVerifier::from_static_jwks(
                        &jwks(&[idp]),
                        &[OidcAlgorithm::Es256],
                        &[idp.issuer],
                        AUD,
                    )
                    .expect("the single-issuer key set builds")
                })
                .collect(),
        )
    }
}

impl IdentityAssertionPort for PerIssuer {
    fn verify(
        &self,
        assertion: &str,
    ) -> Result<maos_domain::ports::AuthenticatedPrincipal, maos_domain::ports::IdentityError> {
        let mut first = None;
        for verifier in &self.0 {
            match verifier.verify(assertion) {
                Ok(principal) => return Ok(principal),
                Err(error) => {
                    first.get_or_insert(error);
                }
            }
        }
        Err(first.expect("at least one issuer is configured"))
    }

    fn is_healthy(&self) -> bool {
        !self.0.is_empty() && self.0.iter().all(IdentityAssertionPort::is_healthy)
    }
}

fn sso_verifier(idps: &[&Idp]) -> Arc<dyn OperatorVerifier> {
    runtime_verifier(
        EnterpriseConfig::empty().with_sso_available(),
        Some(Arc::new(PerIssuer::new(idps)) as Arc<dyn IdentityAssertionPort>),
    )
}

/// A token signed by issuer A's key that CLAIMS issuer B is refused: a signature from one
/// issuer proves nothing about another's identity (no pooled key set to borrow). The honest
/// tokens of both issuers still verify, as their own issuers.
///
/// **Plant (one site):** `crates/maos-sso/src/lib.rs`, in `from_static_jwks`, the anchor
/// `        if rules.trusted_issuers.len() > 1 {` → `if false {`. Red: the final assertion (the
/// pooled two-issuer key set builds again).
#[test]
fn a_token_signed_by_one_issuers_key_claiming_another_issuer_is_refused() {
    let idp_a = Idp::new(IDP_A, "ka");
    let idp_b = Idp::new(IDP_B, "kb");
    let port = PerIssuer::new(&[&idp_a, &idp_b]);
    assert!(port.verify(&idp_a.token("alice")).is_ok());
    assert!(port.verify(&idp_b.token("alice")).is_ok());
    let forged = idp_a.sign(&json!({
        "iss": IDP_B, "sub": "alice", "aud": AUD, "exp": FAR, "iat": IAT
    }));
    assert!(port.verify(&forged).is_err(), "A's key never speaks for B");
    // The pooled shape is what made that forgery verify: it is no longer constructible.
    assert!(OidcVerifier::from_static_jwks(
        &jwks(&[&idp_a, &idp_b]),
        &[OidcAlgorithm::Es256],
        &[IDP_A, IDP_B],
        AUD,
    )
    .is_err());
}

/// `permit(...)` lines for `(actor, action, resource)` triples.
fn permits(triples: &[(&OperatorPrincipal, &str, &str)]) -> String {
    triples
        .iter()
        .map(|(actor, action, resource)| permit(actor, action, resource))
        .collect()
}

const SPIRIT_TARGET: &str = "spirit:hello-spirit";

/// What `maosctl` did.
struct Run {
    argv: Vec<String>,
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    fn text(&self) -> String {
        format!(
            "argv {:?}\nstdout: {}\nstderr: {}",
            self.argv, self.stdout, self.stderr
        )
    }

    fn ok(&self) -> &Self {
        assert_eq!(self.code, 0, "{}", self.text());
        self
    }

    fn exit(&self, code: i32) -> &Self {
        assert_eq!(self.code, code, "{}", self.text());
        self
    }
}

/// The newest source mtime under the crates `maosctl` is built from.
fn newest_source_mtime() -> std::time::SystemTime {
    fn walk(dir: &Path, newest: &mut std::time::SystemTime) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, newest);
            } else if let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) {
                *newest = (*newest).max(modified);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut newest = std::time::UNIX_EPOCH;
    for krate in ["maos-cli", "maos-domain"] {
        walk(&root.join(krate).join("src"), &mut newest);
        if let Ok(modified) =
            fs::metadata(root.join(krate).join("Cargo.toml")).and_then(|meta| meta.modified())
        {
            newest = newest.max(modified);
        }
    }
    newest
}

/// The `maosctl` this exit drives: the sibling of the `maos` cargo built for this run. It is
/// never silently stale: the file must exist and be NEWER than every source of `maos-cli` and
/// `maos-domain`, else the run stops with a typed message naming the build to run. (The proof
/// contract forbids a default-run test from spawning `cargo`, so provisioning is the CI/job
/// step `cargo build --locked -p maos-cli --bin maosctl`; this is the gate that proves it ran
/// against THIS revision.)
fn maosctl() -> PathBuf {
    static CHECKED: std::sync::OnceLock<Result<PathBuf, String>> = std::sync::OnceLock::new();
    CHECKED
        .get_or_init(|| {
            let path = PathBuf::from(env!("CARGO_BIN_EXE_maos")).with_file_name("maosctl");
            let built = fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .map_err(|_| {
                    format!(
                        "maosctl_missing: {} — run `cargo build --locked -p maos-cli --bin maosctl`",
                        path.display()
                    )
                })?;
            if built < newest_source_mtime() {
                return Err(format!(
                    "maosctl_stale: {} is older than the maos-cli/maos-domain sources — run \
                     `cargo build --locked -p maos-cli --bin maosctl`",
                    path.display()
                ));
            }
            Ok(path)
        })
        .clone()
        .unwrap_or_else(|message| panic!("{message}"))
}

/// One daemon (production listener + door + admission) with a real verifier and its tokens.
struct Plane {
    // The rig (listener, door, stores) drops first.
    rig: Rig,
    t: Tokens,
    verifier_in_use: Arc<dyn OperatorVerifier>,
    files: tempfile::TempDir,
    n: AtomicUsize,
}

impl std::ops::Deref for Plane {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Plane {
    fn new(posture: Posture, policy: String) -> Self {
        let idp_a = Idp::new(IDP_A, "ka");
        let idp_b = Idp::new(IDP_B, "kb");
        let rogue = Idp::new(IDP_A, "ka");
        let t = Tokens::new(&idp_a, &idp_b, &rogue);
        let verifier = match posture {
            Posture::On => sso_verifier(&[&idp_a, &idp_b]),
            Posture::Off => runtime_verifier(EnterpriseConfig::empty(), None),
            Posture::Down => runtime_verifier(EnterpriseConfig::empty().with_sso_down(), None),
        };
        let verifier_in_use = Arc::clone(&verifier);
        let rig = rig_with_verifier(
            Setup {
                sso_on: posture != Posture::Off,
                policy: Some(policy),
                admission: true,
            },
            verifier,
        );
        // The daemon composition names its audit store for the read paths (`/v1/agents`).
        rig.door
            .set_audit_store_path(rig.world.dir.path().join("transparency.sqlite"));
        Self {
            rig,
            t,
            verifier_in_use,
            files: tempfile::tempdir().expect("cli scratch"),
            n: AtomicUsize::new(0),
        }
    }

    fn sso(policy: String) -> Self {
        Self::new(Posture::On, policy)
    }

    /// Write `jwt` to a fresh protected file and return its path.
    fn assertion_file(&self, jwt: &str) -> PathBuf {
        let path = self.files.path().join(format!(
            "assertion-{}.jwt",
            self.n.fetch_add(1, Ordering::SeqCst)
        ));
        fs::write(&path, jwt).expect("write the assertion file");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("protect it");
        path
    }

    /// The shipped `maosctl`, pointed at this daemon, presenting `bearer` and the assertion in
    /// `assertion_file` (if any). The assertion value never enters argv.
    fn ctl_with(&self, assertion_file: Option<&Path>, bearer: &str, args: &[&str]) -> Run {
        let home = self.files.path().join("home");
        fs::create_dir_all(&home).expect("home");
        let mut command = Command::new(maosctl());
        command
            .env_clear()
            .env("HOME", &home)
            .env("MAOS_HOME", &home)
            .env("XDG_DATA_HOME", home.join("xdg"))
            .env(
                "MAOS_OPERATOR_HTTP_ENDPOINT",
                format!("tcp://{}", self.rig.addr()),
            )
            .env("MAOS_OPERATOR_BEARER_TOKEN", bearer);
        if let Some(path) = assertion_file {
            command.env("MAOS_OPERATOR_ASSERTION_FILE", path);
        }
        command.args(args);
        let output = command.output().expect("run maosctl");
        Run {
            argv: args.iter().map(|arg| (*arg).to_owned()).collect(),
            code: output.status.code().expect("maosctl exited by signal"),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// `maosctl` as the holder of `jwt` (`None`: bearer only).
    fn ctl(&self, jwt: Option<&str>, args: &[&str]) -> Run {
        let file = jwt.map(|jwt| self.assertion_file(jwt));
        self.ctl_with(file.as_deref(), TOKEN, args)
    }

    /// Every durable byte: rows as text, plus the raw store files (journal, WAL).
    fn durable_haystacks(&self) -> Vec<Vec<u8>> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        walk(&path, out);
                    } else {
                        out.push(path);
                    }
                }
            }
        }
        let mut files = Vec::new();
        walk(self.rig.world.dir.path(), &mut files);
        let mut hay: Vec<Vec<u8>> = files
            .iter()
            .filter_map(|path| fs::read(path).ok())
            .collect();
        hay.push(self.rig.everything().into_bytes());
        hay
    }

    /// The bearer and every assertion (and each of its three segments) must be absent from the
    /// CLI's stdout/stderr/argv and from every durable byte.
    fn assert_no_secrets(&self, runs: &[&Run], replies: &[&Reply]) {
        let mut secrets: Vec<String> = vec![TOKEN.to_owned()];
        for jwt in self.t.all() {
            secrets.push(jwt.to_owned());
            secrets.extend(jwt.split('.').map(str::to_owned));
        }
        let mut hay: Vec<Vec<u8>> = self.durable_haystacks();
        for run in runs {
            hay.push(run.text().into_bytes());
        }
        for reply in replies {
            hay.push(format!("{:?} {}", reply.headers, reply.body).into_bytes());
        }
        for secret in &secrets {
            for (index, bytes) in hay.iter().enumerate() {
                assert!(
                    !bytes
                        .windows(secret.len())
                        .any(|window| window == secret.as_bytes()),
                    "a credential ({} bytes) surfaced in haystack #{index}",
                    secret.len()
                );
            }
        }
    }
}

/// A raw wire request as `who` (a JWT, or `None`), bearer-correct.
fn post_as(plane: &Plane, path: &str, who: Option<&str>, body: &str) -> Reply {
    call(&plane.rig, "POST", path, who, body)
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC1 — verified identity on every request; attribution joins after interleaving
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC1 — Alice and Bob sign independent assertions; the real `maosctl` reads (GET) and mutates
/// (POST) through the real listener, strictly interleaved and then truly concurrent on ONE
/// target. Completion receipts and Approval Decision Log rows carry each verified identity,
/// verb, target, intent, outcome and one join key per request; the secrets are in no output.
///
/// **Plant (one site):** `crates/maos-domain/src/ports/operator_principal.rs`, in
/// `OperatorDecisionRecord::to_approval_decision`, the anchor
/// `            actor: self.actor.key(),\n            target: self.target.clone(),` → replace
/// `self.actor.key()` with `"director".to_owned()`. Red: this test (the row/receipt identity
/// join fails although every HTTP exchange succeeds). Second plant, worker handoff:
/// `crates/maos-bin/src/operator_door.rs`, the anchor `            actor: admitted.principal().key(),`
/// → `actor: "director".to_owned(),`. Red: this test (the receipt names `director`).
#[test]
fn ac1_alice_and_bob_are_attributed_on_get_and_post_through_the_real_cli() {
    let p = Plane::sso(permits(&[
        (&alice(), "spirit.pause", SPIRIT_TARGET),
        (&alice(), "spirit.resume", SPIRIT_TARGET),
        (&bob(), "spirit.pause", SPIRIT_TARGET),
        (&bob(), "spirit.resume", SPIRIT_TARGET),
    ]));
    let mut runs = Vec::new();

    // GET: the daemon labels each verified operator on the wire; the CLI GET succeeds. (The CLI
    // does NOT print a human label: its header parser admits only `is_ascii_graphic` bytes and
    // the daemon's label `subject (issuer)` contains a space — production defect reported with
    // this suite, `maos-cli/src/door_client.rs` Response::parse vs `maos-control` `operator_label`.)
    let mut replies = Vec::new();
    for (jwt, who) in [(&p.t.alice, alice()), (&p.t.bob, bob())] {
        let reply = call(&p, "GET", "/v1/agents", Some(jwt), "");
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(
            reply.header("X-Maos-Operator"),
            Some(who.display().as_str())
        );
        replies.push(reply);
        let run = p.ctl(Some(jwt), &["agents"]);
        run.ok();
        assert!(run.stdout.contains(SPIRIT), "{}", run.text());
        runs.push(run);
    }

    // POST, strictly interleaved on one target.
    let steps = [
        ("alice", "pause"),
        ("bob", "resume"),
        ("bob", "pause"),
        ("alice", "resume"),
    ];
    let mut expected = Vec::new();
    for (who, verb) in steps {
        let (jwt, actor) = if who == "alice" {
            (&p.t.alice, alice())
        } else {
            (&p.t.bob, bob())
        };
        let before = p.decisions().len();
        let run = p.ctl(Some(jwt), &[verb, SPIRIT]);
        run.ok();
        runs.push(run);
        let decisions = p.decisions();
        assert_eq!(decisions.len(), before + 1, "one admission row per request");
        expected.push((
            actor,
            format!("spirit.{verb}"),
            decisions.last().unwrap().clone(),
        ));
    }
    assert_eq!(p.lifecycle(), "Running");

    // Truly concurrent on the same target: two operators, two rows, two keys, two receipts.
    let before = p.decisions().len();
    let (a_run, b_run) = std::thread::scope(|scope| {
        let a = scope.spawn(|| p.ctl(Some(&p.t.alice), &["pause", SPIRIT]));
        let b = scope.spawn(|| p.ctl(Some(&p.t.bob), &["pause", SPIRIT]));
        (a.join().unwrap(), b.join().unwrap())
    });
    for run in [&a_run, &b_run] {
        assert!(matches!(run.code, 0 | 1), "{}", run.text());
    }
    let racing: Vec<_> = p.decisions().split_off(before);
    assert_eq!(racing.len(), 2);
    assert_ne!(racing[0].join_key, racing[1].join_key);
    assert_ne!(racing[0].actor, racing[1].actor);
    for record in racing {
        let actor = if record.actor == alice().projection() {
            alice()
        } else {
            bob()
        };
        expected.push((actor, "spirit.pause".to_owned(), record));
    }
    runs.push(a_run);
    runs.push(b_run);

    let keys: std::collections::HashSet<_> = expected
        .iter()
        .map(|(_, _, record)| record.join_key.clone())
        .collect();
    assert_eq!(
        keys.len(),
        expected.len(),
        "one distinct join key per request"
    );
    for (actor, action, record) in &expected {
        assert_eq!(record.actor, actor.projection());
        assert_eq!(&record.action, action);
        assert_eq!(record.target, SPIRIT_TARGET);
        assert_eq!(record.intent, format!("operator.{action}"));
        assert_eq!(record.stage, DecisionStage::PolicyAdmission);
        assert!(record.allowed);
        let (intent, receipt) = p
            .completion_of(&record.join_key)
            .expect("a completion receipt joins on the decision's key");
        assert!(intent.contains(&record.join_key), "{intent}");
        assert_eq!(
            receipt["actor"],
            actor.key(),
            "the receipt names the SAME identity"
        );
        assert_eq!(receipt["action"], record.action);
        assert_eq!(receipt["target"], record.target);
    }
    let refs: Vec<&Run> = runs.iter().collect();
    let reply_refs: Vec<&Reply> = replies.iter().collect();
    p.assert_no_secrets(&refs, &reply_refs);
}

/// AC1 — a request with a missing, expired, not-yet-valid, wrong-audience or unverifiable
/// assertion is refused on GET and on POST (through the CLI), with no bearer fallback, no
/// submission and no row; a bad bearer with a valid assertion is refused too; configured-down
/// SSO is a retryable 503 that reveals no identity. The valid control passes.
///
/// **Plant (one site):** `crates/maos-bin/src/operator_wiring.rs`, in
/// `OperatorAdmission::authenticate`, the anchor `            None if self.verifier.sso_configured() => Err(AuthnFailure::Invalid),` →
/// `None => Ok(OperatorPrincipal::single_bearer(bearer)),` (bearer fallback). Red: this test
/// (the absent-assertion rows are no longer 401).
#[test]
fn ac1_missing_expired_and_unverifiable_assertions_are_refused_on_get_and_post() {
    let p = Plane::sso(permits(&[(&alice(), "spirit.pause", SPIRIT_TARGET)]));
    let mut runs = Vec::new();
    let t = &p.t;
    let cases: [(&str, Option<&str>); 6] = [
        ("absent", None),
        ("expired", Some(&t.expired)),
        ("not yet valid", Some(&t.not_yet)),
        ("wrong audience", Some(&t.wrong_audience)),
        ("signed by an untrusted key", Some(&t.rogue)),
        ("garbage", Some("not.a.jwt")),
    ];
    for (label, jwt) in cases {
        for args in [&["agents"][..], &["pause", SPIRIT][..]] {
            let run = p.ctl(jwt, args);
            run.exit(77);
            assert!(run.stderr.contains("HTTP 401"), "{label}: {}", run.text());
            assert!(
                !run.stderr.contains("single-bearer"),
                "{label}: no bearer fallback"
            );
            runs.push(run);
        }
    }
    // A bad bearer is refused even with a perfectly valid assertion.
    let file = p.assertion_file(&t.alice);
    for args in [&["agents"][..], &["pause", SPIRIT][..]] {
        let run = p.ctl_with(Some(&file), "not-the-door-bearer", args);
        run.exit(77);
        runs.push(run);
    }
    assert_nothing_happened(&p, "every refused credential");

    // The valid control: the same request as Alice is admitted.
    p.ctl(Some(&t.alice), &["pause", SPIRIT]).ok();
    assert_eq!(p.lifecycle(), "Paused");
    assert_eq!(p.submits(), 1);
    let refs: Vec<&Run> = runs.iter().collect();
    p.assert_no_secrets(&refs, &[]);
}

/// AC1 — a verifier that cannot be consulted (SSO configured, provider down) is the typed
/// retryable 503 on GET and POST, never a bearer downgrade and never a name.
///
/// **Plant (one site):** `crates/maos-bin/src/operator_wiring.rs`, in `RuntimeVerifier::verify`,
/// the arm `                _ => VerifierFailure::Unavailable,` → `_ => VerifierFailure::Invalid,`.
/// Red: this test (503 becomes 401).
#[test]
fn ac1_a_down_verifier_is_unavailable_on_get_and_post_and_never_a_bearer_downgrade() {
    let p = Plane::new(
        Posture::Down,
        permits(&[(&bearer_principal(), "spirit.pause", SPIRIT_TARGET)]),
    );
    let alice_jwt = p.t.alice.clone();
    for (method, path) in [
        ("GET", "/v1/agents".to_owned()),
        ("POST", format!("/v1/spirits/{SPIRIT}/pause")),
    ] {
        let reply = call(&p, method, &path, Some(&alice_jwt), "");
        assert_eq!(reply.status, 503, "{method} {path}: {}", reply.body);
        assert_eq!(reply.error(), "operator_unavailable");
        assert!(!reply.body.contains("alice"), "identity-free");
        // No assertion at all: still not the single bearer (SSO is configured, not off).
        let reply = call(&p, method, &path, None, "");
        assert_eq!(reply.status, 401, "{method} {path}");
        assert!(reply.header("X-Maos-Operator").is_none());
    }
    assert_nothing_happened(&p, "a down verifier");
}

/// AC1 — the matched audience is the configured one even when it is the SECOND `aud` entry, and
/// the daemon exposes no policy-visible attribute when none is allowlisted.
///
/// **Plant (one site):** `crates/maos-sso/src/lib.rs`, `Claims::into_principal` call site
/// `claims.into_principal(&self.expected_audience)` → pass `&claims.aud[0].clone()`. Red: this test
/// (the verified audience becomes `other`).
#[test]
fn ac1_a_multi_audience_assertion_authenticates_under_the_matched_audience() {
    let p = Plane::sso(permits(&[(&alice(), "spirit.pause", SPIRIT_TARGET)]));
    // The verifier's PROJECTED audience is the configured one, not the first `aud` entry.
    let idp = Idp::new(IDP_A, "ka");
    let verified = sso_verifier(&[&idp])
        .verify(
            &idp.token_with("alice", json!(["other", AUD]), Some(IAT), None, FAR),
            &[],
        )
        .expect("verifies")
        .expect("a principal");
    assert_eq!(verified.audience(), Some(AUD));
    assert_eq!(verified.validity().expect("validity").audience(), AUD);
    let reply = call(&p, "GET", "/v1/agents", Some(&p.t.multi_audience), "");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        reply.header("X-Maos-Operator"),
        Some(alice().display().as_str())
    );
    let reply = call(
        &p,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/pause"),
        Some(&p.t.multi_audience),
        "",
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    let record = p.decisions().pop().expect("the admission row");
    assert_eq!(record.actor, alice().projection());
}

/// A directed-task pump over the rig's REAL Transparency Log whose turn records the assertion it
/// was handed (the mint identity) and answers at once.
#[derive(Default)]
struct RecordingTurns {
    assertions: std::sync::Mutex<Vec<Option<String>>>,
}

impl maos_bin::directed_task::TaskRunner for RecordingTurns {
    fn run(
        &self,
        _task_id: [u8; 16],
        _text: &str,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, maos_bin::directed_task::RunFailure> {
        self.assertions
            .lock()
            .unwrap()
            .push(assertion.map(|a| a.expose().to_owned()));
        Ok("the answer".into())
    }
}

struct VerifierCheck(Arc<dyn OperatorVerifier>);

impl maos_bin::directed_task::AssertionCheck for VerifierCheck {
    fn check(
        &self,
        assertion: &maos_control::Assertion,
    ) -> Result<(), maos_bin::directed_task::AssertionRefused> {
        match self.0.verify(assertion.expose(), &[]) {
            Ok(Some(_)) => Ok(()),
            _ => Err(maos_bin::directed_task::AssertionRefused),
        }
    }
}

fn install_recording_tasks(p: &Plane) -> (maos_bin::directed_task::TaskLog, Arc<RecordingTurns>) {
    let log = maos_bin::directed_task::TaskLog::new(Arc::clone(&p.world.transparency_log));
    let host = Arc::new(LogHost {
        log: maos_bin::directed_task::TaskLog::new(Arc::clone(&p.world.transparency_log)),
    });
    let tasks = maos_bin::directed_task::DirectedTasks::new(
        host,
        ask_task_host_24_1::store_for_log(&p.world.transparency_log),
        maos_bin::directed_task::TaskLimits::default(),
    );
    // The carried assertion is verified at accept by the SAME production verifier.
    tasks.set_assertion_check(Arc::new(VerifierCheck(Arc::clone(&p.verifier_in_use))));
    let turns = Arc::new(RecordingTurns::default());
    tasks.register(SPIRIT, turns.clone());
    p.door.set_directed_tasks(tasks);
    (log, turns)
}

/// AC1 — ask attribution agrees: the assertion the CLI carries in the ask body is the one the
/// request authenticated with; the decision row names that actor. A second, different assertion
/// is refused by the CLI itself (ambiguity), and a different body assertion is refused by the
/// daemon, in both cases before any admission row or submission.
///
/// **Plant (one site):** `crates/maos-bin/src/operator_door.rs`, the anchor
/// `            actor: admitted.principal().key(),` → `actor: "director".to_owned(),`. Red: this test.
#[test]
fn ac1_ask_attribution_agrees_with_the_authenticated_operator() {
    let p = Plane::sso(permits(&[(&alice(), "task.ask", SPIRIT_TARGET)]));
    let (log, turns) = install_recording_tasks(&p);
    let alice_file = p.assertion_file(&p.t.alice);
    let bob_file = p.assertion_file(&p.t.bob);
    let flag = alice_file.to_string_lossy().into_owned();
    let mut runs = Vec::new();

    // The CLI refuses two different assertions before it dials anything.
    let ambiguous = p.ctl_with(
        Some(&bob_file),
        TOKEN,
        &["ask", SPIRIT, "do it", "--assertion-file", &flag],
    );
    assert_ne!(ambiguous.code, 0, "{}", ambiguous.text());
    assert!(
        ambiguous.stderr.contains("name different assertions"),
        "{}",
        ambiguous.text()
    );
    assert_nothing_happened(&p, "an ambiguous ask identity");
    runs.push(ambiguous);

    // A body assertion that is not the authenticated one is refused by the daemon.
    let reply = post_as(
        &p,
        &format!("/v1/spirits/{SPIRIT}/ask"),
        Some(&p.t.alice),
        &json!({ "text": "do it", "assertion": p.t.bob }).to_string(),
    );
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (400, "operator_assertion_mismatch")
    );
    assert_nothing_happened(&p, "a mismatched body assertion");

    // Header-only ask (no body assertion): admitted, ACCEPTED, RUN and minted under the verified
    // header identity, never an ambient one. Then the agreeing flag+env ask does the same.
    let mut operations = Vec::new();
    for with_flag in [false, true] {
        let before = p.decisions().len();
        let mut args = vec!["ask", SPIRIT, "do it", "--wait=30"];
        if with_flag {
            args.extend(["--assertion-file", flag.as_str()]);
        }
        let run = p.ctl_with(Some(&alice_file), TOKEN, &args);
        run.ok();
        let shown: Value = serde_json::from_str(run.stdout.trim()).expect("task show object");
        assert_eq!(shown["state"], "completed", "{}", run.text());
        let task_id = shown["task_id"].as_str().expect("task id").to_owned();
        let decisions = p.decisions();
        assert_eq!(decisions.len(), before + 1, "{}", run.text());
        let row = decisions.last().unwrap().clone();
        assert_eq!(row.actor, alice().projection());
        assert_eq!(row.action, "task.ask");
        assert_eq!(row.target, SPIRIT_TARGET);
        assert!(row.allowed);
        // The task record's actor is the verified identity, and the completion receipt joins on
        // the decision's operation id.
        let record = log
            .read_back(&task_id)
            .expect("the log reads")
            .expect("the durable task record");
        assert_eq!(record.actor, alice().key());
        let (_, receipt) = p
            .completion_of(&row.join_key)
            .expect("the joined completion row");
        assert_eq!(receipt["actor"], alice().key());
        assert_eq!(receipt["operation_id"], row.join_key.as_str());
        operations.push(row.join_key);
        runs.push(run);
    }
    assert_ne!(operations[0], operations[1]);
    // The mint identity: the assertion the task's turn was handed is the verified header's
    // (alice's), both times; `None` would be the daemon's ambient `MAOS_SSO_ASSERTION`.
    let minted = turns.assertions.lock().unwrap().clone();
    assert_eq!(
        minted,
        vec![Some(p.t.alice.clone()), Some(p.t.alice.clone())],
        "a header-only ask never mints under an ambient assertion"
    );
    let refs: Vec<&Run> = runs.iter().collect();
    p.assert_no_secrets(&refs, &[&reply]);
}

/// AC1 — real HTTP framing and content against the production listener, with REAL signed
/// assertions: duplicate (identical and conflicting, mixed-case) bearer and assertion headers,
/// an assertion-looking body line, contradictory length/framing, and an escaped credential
/// canary in a rejected JSON body are refused with zero submissions and no raw or decoded canary
/// anywhere; the same request, well framed, is admitted.
///
/// **Plant (one site):** `crates/maos-control/src/lib.rs`, the anchor
/// `    if assertions.next().is_some() {\n        return Err(Response::new(401, UNAUTHORIZED_BODY));\n    }`
/// → delete the `if` block (duplicate-assertion rejection). Red: this test (the duplicate
/// assertion rows return 200).
#[test]
fn ac1_framing_and_credential_placement_are_refused_before_dispatch() {
    const PAYLOAD_B64: &str =
        "eyJzdWIiOiJjYW5hcnktc3ViamVjdC05ZjNhIiwiaXNzIjoiaHR0cHM6Ly9ldmlsLmV4YW1wbGUifQ";
    const HEADER_B64: &str = "eyJhbGciOiJub25lIiwia2lkIjoiY2FuYXJ5LWtpZC03NyJ9";
    let canary_jwt = format!("{HEADER_B64}.{PAYLOAD_B64}.c2lnbmF0dXJl");

    let p = Plane::sso(permits(&[(&alice(), "spirit.pause", SPIRIT_TARGET)]));
    let alice_jwt = p.t.alice.clone();
    let bob_jwt = p.t.bob.clone();
    let bearer = bearer_header();
    let wrong = "Bearer not-the-bearer";
    let path = format!("/v1/spirits/{SPIRIT}/pause");
    let zero = ("Content-Length", "0");
    let mut replies: Vec<Reply> = Vec::new();
    let mut send = |headers: &[(&str, &str)], body: &str| {
        let reply = send_raw(p.addr(), &request("POST", &path, headers, body));
        replies.push(Reply {
            status: reply.status,
            headers: reply.headers.clone(),
            body: reply.body.clone(),
        });
        reply
    };

    // Missing / wrong bearer, and a bearer-looking BODY line: no authentication by body.
    for headers in [
        vec![("X-Maos-Operator-Assertion", alice_jwt.as_str()), zero],
        vec![
            ("Authorization", wrong),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
            zero,
        ],
    ] {
        assert_eq!(send(&headers, "").status, 401, "{headers:?}");
    }
    let body_line =
        format!("Authorization: Bearer {TOKEN}\r\nX-Maos-Operator-Assertion: {alice_jwt}\r\n");
    let length = body_line.len().to_string();
    assert_eq!(
        send(&[("Content-Length", length.as_str())], &body_line).status,
        401,
        "a bearer in the BODY authenticates nothing"
    );

    // Duplicate credential headers: identical and conflicting, mixed case.
    let duplicates: [Vec<(&str, &str)>; 5] = [
        vec![
            ("Authorization", bearer.as_str()),
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
        ],
        vec![
            ("Authorization", bearer.as_str()),
            ("authorization", wrong),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
        ],
        vec![
            ("AUTHORIZATION", wrong),
            ("authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
        ],
        vec![
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
            ("x-maos-operator-assertion", alice_jwt.as_str()),
        ],
        vec![
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
            ("X-MAOS-OPERATOR-ASSERTION", bob_jwt.as_str()),
        ],
    ];
    for mut headers in duplicates {
        headers.push(zero);
        let reply = send(&headers, "");
        assert_eq!(reply.status, 401, "{headers:?}");
        assert!(!reply.body.contains("alice"), "no identity in a refusal");
    }

    // Contradictory length / framing on an otherwise valid, permitted request.
    for extra in [
        vec![("Content-Length", "0"), ("Content-Length", "5")],
        vec![("Content-Length", "0"), ("content-length", "0")],
        vec![("Transfer-Encoding", "chunked"), ("Content-Length", "0")],
    ] {
        let mut headers = vec![
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
        ];
        headers.extend(extra.iter().copied());
        assert_eq!(send(&headers, "").status, 400, "{extra:?}");
    }
    let reply = send(
        &[
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", alice_jwt.as_str()),
            ("Content-Length", "40"),
        ],
        "{}",
    );
    assert_ne!(reply.status, 200, "a body shorter than its Content-Length");

    // An escaped credential canary in a rejected JSON body (and as a header), as Alice and as
    // the wrong issuer: refused or ignored, never echoed raw or decoded.
    let escaped =
        format!(r#"{{"actor":"{canary_jwt}","assertion":"\u0063anary\n{canary_jwt}","text":"x"}}"#);
    let escaped_len = escaped.len().to_string();
    let reply = send(
        &[
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", canary_jwt.as_str()),
            ("Content-Length", "0"),
        ],
        "",
    );
    assert_eq!(reply.status, 401);
    let reply = send(
        &[
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", p.t.mallory.as_str()),
            ("Content-Length", escaped_len.as_str()),
        ],
        &escaped,
    );
    assert_eq!(reply.status, 403, "{}", reply.body);
    drop(send);

    assert_eq!(p.submits(), 0, "no framing refusal reached submit");
    assert_eq!(p.lifecycle(), "Running");
    assert!(p.completions().is_empty(), "no receipt");
    // The ONE admission row is Mallory's journaled denial (a verified, unauthorized identity).
    let decisions = p.decisions();
    assert_eq!(decisions.len(), 1);
    assert!(!decisions[0].allowed);

    // The same request, well framed, is admitted: the refusals above were about framing.
    let reply = post_as(&p, &path, Some(&alice_jwt), "");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(p.lifecycle(), "Paused");
    assert_eq!(p.submits(), 1);

    let mut all: Vec<&Reply> = replies.iter().collect();
    all.push(&reply);
    p.assert_no_secrets(&[], &all);
    for secret in [
        canary_jwt.as_str(),
        PAYLOAD_B64,
        HEADER_B64,
        "canary-subject-9f3a",
        "canary-kid-77",
    ] {
        for reply in &all {
            let hay = format!("{:?} {}", reply.headers, reply.body);
            assert!(!hay.contains(secret), "{secret:?} surfaced in {hay:?}");
        }
        assert!(
            !p.everything().contains(secret),
            "{secret:?} surfaced in a durable row"
        );
    }
}

/// AC1 — receiver freshness. A real assertion is verified by the production verifier (the
/// configured audience matched as the SECOND `aud` entry, no policy-visible attribute), then
/// delegated to a peer under the controlled clock. The receiver is parked at a barrier; only
/// ITS clock is advanced to `expires_at`; released, it refuses with the typed expiry, the
/// original actor and correlation, and zero governed calls. One second earlier the same
/// delegation is admissible. Wrong recipient, a missing expiry, `nbf`/`iat` in the receiver's
/// future, a delegation deadline earlier than the assertion's, and a `SingleBearer` (no
/// validity) are refused at either time.
///
/// **Plant (one site):** `crates/maos-domain/src/ports/operator_principal.rs`, in
/// `verify_delegated_validity`, the anchor
/// `    if now >= validity.expires_at {\n        return Err(DelegatedValidityError::Expired);\n    }` →
/// `if false && now >= validity.expires_at {`. Red: this test (the boundary case admits).
#[test]
fn ac1_receiver_freshness_boundary_uses_the_receivers_clock_and_the_earlier_deadline() {
    let idp = Idp::new(IDP_A, "ka");
    let verifier = sso_verifier(&[&idp]);
    let with_nbf = idp.token_with(
        "alice",
        json!(["other", AUD]),
        Some(IAT),
        Some(IAT + 10),
        FAR,
    );
    let no_dates = idp.token_with("alice", json!(AUD), None, None, FAR);
    let future_iat = idp.token_with("alice", json!(AUD), Some(FAR - 50), None, FAR);

    let verified = |jwt: &str| -> OperatorPrincipal {
        verifier
            .verify(jwt, &[])
            .expect("verifies")
            .expect("SSO on yields a principal")
    };
    let principal = verified(&with_nbf);
    let validity = principal.validity().expect("verifier-owned validity");
    assert_eq!(
        validity.audience(),
        AUD,
        "the MATCHED audience, not `other`"
    );
    assert_eq!(validity.expires_at().secs(), FAR);
    assert_eq!(validity.not_before().map(|d| d.secs()), Some(IAT + 10));
    assert!(
        principal.attributes().expect("human").is_empty(),
        "no policy-visible attribute without an allowlist"
    );
    assert_eq!(principal.key(), alice().key());

    let date = |secs: u64| UtcNumericDate::from_secs(secs).expect("date");
    let bind = |recipient: &str, deadline: Option<u64>| DelegationBinding {
        recipient: recipient.to_owned(),
        expires_at: deadline.map(date),
    };
    // The sender may not extend the assertion: the earlier deadline wins.
    let capped = capped_delegation_deadline(validity, date(FAR + 500));
    assert_eq!(capped.secs(), FAR);
    let capped_earlier = capped_delegation_deadline(validity, date(FAR - 300));
    assert_eq!(capped_earlier.secs(), FAR - 300);

    // Sender at controlled time: admitted. Receiver parked at a barrier; only ITS clock moves.
    let sender_now = FAR - 1_000;
    assert_eq!(
        verify_delegated_validity(
            &principal,
            &bind("peer-b", Some(capped.secs())),
            "peer-b",
            date(sender_now)
        ),
        Ok(())
    );
    let receiver_clock = Arc::new(AtomicU64::new(sender_now));
    let governed = Arc::new(AtomicUsize::new(0));
    let (release, parked) = mpsc::channel::<()>();
    let receiver = {
        let (clock, governed, principal) = (
            Arc::clone(&receiver_clock),
            Arc::clone(&governed),
            principal.clone(),
        );
        let binding = bind("peer-b", Some(capped.secs()));
        let correlation = "op-corr-24".to_owned();
        std::thread::spawn(move || {
            parked.recv().expect("the barrier is released");
            let result = verify_delegated_validity(
                &principal,
                &binding,
                "peer-b",
                date(clock.load(Ordering::SeqCst)),
            );
            if result.is_ok() {
                governed.fetch_add(1, Ordering::SeqCst);
            }
            (result, principal.key(), correlation)
        })
    };
    receiver_clock.store(FAR, Ordering::SeqCst);
    release.send(()).expect("release the receiver");
    let (result, actor, correlation) = receiver.join().expect("receiver");
    assert_eq!(result, Err(DelegatedValidityError::Expired));
    assert_eq!(actor, alice().key(), "the ORIGINAL actor");
    assert_eq!(correlation, "op-corr-24", "the original correlation");
    assert_eq!(
        governed.load(Ordering::SeqCst),
        0,
        "zero governed calls at expiry"
    );

    // Immediately before the earlier deadline the same otherwise-valid delegation is admissible.
    let binding = bind("peer-b", Some(capped.secs()));
    assert_eq!(
        verify_delegated_validity(&principal, &binding, "peer-b", date(FAR - 1)),
        Ok(())
    );
    // The delegation's own, earlier deadline governs when it is the earlier one.
    let early = bind("peer-b", Some(capped_earlier.secs()));
    assert_eq!(
        verify_delegated_validity(&principal, &early, "peer-b", date(FAR - 301)),
        Ok(())
    );
    assert_eq!(
        verify_delegated_validity(&principal, &early, "peer-b", date(FAR - 300)),
        Err(DelegatedValidityError::DelegationExpired)
    );

    // Refusals at BOTH times.
    let bearer = bearer_principal();
    for now in [FAR - 1, FAR] {
        assert_eq!(
            verify_delegated_validity(&principal, &binding, "peer-c", date(now)),
            Err(DelegatedValidityError::WrongRecipient),
            "now={now}"
        );
        assert_eq!(
            verify_delegated_validity(&principal, &bind("peer-b", None), "peer-b", date(now)),
            Err(DelegatedValidityError::MissingExpiry),
            "now={now}"
        );
        assert_eq!(
            verify_delegated_validity(&bearer, &binding, "peer-b", date(now)),
            Err(DelegatedValidityError::NoDelegatedAuthority),
            "a shared bearer carries no validity; now={now}"
        );
    }
    // `nbf` and `iat` are checked against the RECEIVER's clock.
    assert_eq!(
        verify_delegated_validity(&principal, &binding, "peer-b", date(IAT + 9)),
        Err(DelegatedValidityError::NotYetValid)
    );
    let issued_later = verified(&future_iat);
    assert_eq!(
        verify_delegated_validity(&issued_later, &binding, "peer-b", date(FAR - 51)),
        Err(DelegatedValidityError::IssuedInFuture)
    );
    // A token without `iat`/`nbf` still has its mandatory `exp`.
    let undated = verified(&no_dates);
    assert_eq!(
        verify_delegated_validity(&undated, &binding, "peer-b", date(FAR - 1)),
        Ok(())
    );
    assert_eq!(
        verify_delegated_validity(&undated, &binding, "peer-b", date(FAR)),
        Err(DelegatedValidityError::Expired)
    );
}

fn enqueue_request(who: &str) -> Vec<u8> {
    let bearer = bearer_header();
    let body = r#"{"text":"take note"}"#;
    let length = body.len().to_string();
    request(
        "POST",
        &format!("/v1/orchestrator/{SPIRIT}"),
        &[
            ("Authorization", bearer.as_str()),
            ("X-Maos-Operator-Assertion", who),
            ("Content-Length", length.as_str()),
        ],
        body,
    )
}

fn enqueue_plane() -> Plane {
    Plane::sso(permits(&[(
        &alice(),
        "orchestrator.enqueue",
        SPIRIT_TARGET,
    )]))
}

/// AC1/AC2 — disconnect BEFORE the worker starts: the admission is durable and attributed to
/// the original actor; a closed socket alone withdraws nothing; the route budget then withdraws
/// the queued command (server-side `SpiritBusy`, captured at the production boundary); zero
/// effects, no started completion, no retry, no second submission.
///
/// **Plant:** the plan names none specific to this negative (its fault is a withdrawn command
/// that nonetheless runs, which shows here as `pending == 1` or a started completion); the
/// handoff plant of `ac1_alice_and_bob_*` is exercised by `ac1_a_disconnect_after_*`.
#[test]
fn ac1_a_disconnect_before_the_worker_starts_leaves_a_withdrawn_command() {
    let p = enqueue_plane();
    p.probe.before_start.arm();
    let client = TcpStream::connect(p.addr()).expect("connect");
    let mut writer = &client;
    writer
        .write_all(&enqueue_request(&p.t.alice))
        .expect("write");
    p.probe.before_start.wait_entered();
    let decisions = p.decisions();
    assert_eq!(decisions.len(), 1);
    let operation = decisions[0].join_key.clone();
    assert_eq!(
        decisions[0].actor,
        alice().projection(),
        "attributed to the original actor"
    );
    drop(client);
    assert!(
        p.door
            .observed_outcomes()
            .iter()
            .all(|(id, _)| id != &operation),
        "a closed socket is not a withdrawal"
    );
    assert_eq!(p.outcome_of(&operation), SubmitOutcome::SpiritBusy);
    p.probe.before_start.release();
    p.drain();
    assert_eq!(
        p.pending(),
        0,
        "zero effects: the withdrawn command never ran"
    );
    assert!(
        p.completion_of(&operation).is_none(),
        "no started completion"
    );
    assert_eq!(p.decisions().len(), 1, "no retry, no second admission");
    assert_eq!(p.submits(), 1, "no second submission");
}

/// AC1/AC2 — disconnect AFTER the worker starts: the server-side outcome is
/// `HandlerStillRunning` with the original operation id; releasing the gate yields exactly one
/// effect and one eventual completion naming the original operator; no retry.
///
/// **Plant (one site):** as the previous test (receipt actor at worker handoff). Red: this test
/// (the eventual completion names `director`).
#[test]
fn ac1_a_disconnect_after_the_worker_starts_completes_once_with_the_original_actor() {
    let p = enqueue_plane();
    p.probe.after_start.arm();
    let client = TcpStream::connect(p.addr()).expect("connect");
    let mut writer = &client;
    writer
        .write_all(&enqueue_request(&p.t.alice))
        .expect("write");
    p.probe.after_start.wait_entered();
    let operation = p.decisions()[0].join_key.clone();
    drop(client);
    assert_eq!(
        p.outcome_of(&operation),
        SubmitOutcome::HandlerStillRunning {
            operation_id: operation.clone()
        }
    );
    assert_eq!(p.pending(), 0, "the handler has not run yet");
    p.probe.after_start.release();
    p.drain();
    assert_eq!(p.pending(), 1, "exactly one effect, despite the disconnect");
    let (intent, receipt) = p
        .completion_of(&operation)
        .expect("one eventual completion");
    assert!(intent.ends_with(":completed"), "{intent}");
    assert_eq!(receipt["actor"], alice().key(), "the ORIGINAL actor");
    assert_eq!(p.completions().len(), 1);
    assert_eq!(p.submits(), 1, "no automatic retry");
    assert_eq!(p.decisions().len(), 1);
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC2 — Cedar authorization: exact triple, zero effect, attributable denial
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC2 — holding two dimensions fixed and changing the third (verb, target, actor), only the
/// permitted triple reaches submit. Each denial is the fixed typed 403, exactly one attributable
/// denial row (no operation, no receipt) and zero effects; the CLI exits 77 naming
/// `operator_forbidden`.
///
/// **Plant (one site):** `crates/maos-bin/src/operator_wiring.rs`, in `OperatorAdmission::new`,
/// the anchor `            let id = target.id();\n            let query = OperatorPolicyQuery {` →
/// `let id = String::from("hello-spirit");` (the allowed resource substituted at request
/// construction). Red: this test (the other-target denial reaches submit and lacks its 403).
#[test]
fn ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect() {
    let p = Plane::sso(permits(&[(&alice(), "spirit.pause", SPIRIT_TARGET)]));
    let pause_url = format!("/v1/spirits/{SPIRIT}/pause");

    let reply = post_as(&p, &pause_url, Some(&p.t.alice), "");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(p.submits(), 1);

    // Verb changes (actor and target held).
    for url in [
        format!("/v1/spirits/{SPIRIT}/resume"),
        format!("/v1/spirits/{SPIRIT}/unload"),
    ] {
        let denied = post_as(&p, &url, Some(&p.t.alice), "");
        assert_eq!(denied.status, 403, "{url}");
        assert_eq!(
            denied.body, r#"{"error":"operator_forbidden"}"#,
            "fixed body"
        );
    }
    // Target changes (actor and verb held).
    let denied = post_as(&p, "/v1/spirits/another-spirit/pause", Some(&p.t.alice), "");
    assert_eq!(denied.status, 403);
    // Actor changes (verb and target held): Bob, and Mallory (Alice's `sub`, another issuer).
    for jwt in [&p.t.bob, &p.t.mallory] {
        let denied = post_as(&p, &pause_url, Some(jwt), "");
        assert_eq!(denied.status, 403);
        assert_eq!(denied.body, r#"{"error":"operator_forbidden"}"#);
    }
    // The same denial through the real CLI.
    let run = p.ctl(Some(&p.t.bob), &["pause", SPIRIT]);
    run.exit(77);
    assert!(run.stderr.contains("operator_forbidden"), "{}", run.text());

    assert_eq!(p.submits(), 1, "no denial reached submit");
    assert_eq!(p.lifecycle(), "Paused", "no denial changed the Spirit");
    let decisions = p.decisions();
    let denials: Vec<_> = decisions.iter().filter(|record| !record.allowed).collect();
    assert_eq!(denials.len(), 6, "exactly one attributable row per denial");
    assert_eq!(decisions.iter().filter(|record| record.allowed).count(), 1);
    let actors: Vec<_> = denials.iter().map(|record| record.actor.clone()).collect();
    assert_eq!(
        actors.iter().filter(|a| **a == bob().projection()).count(),
        2
    );
    assert_eq!(
        actors
            .iter()
            .filter(|a| **a == mallory().projection())
            .count(),
        1
    );
    assert_eq!(
        actors
            .iter()
            .filter(|a| **a == alice().projection())
            .count(),
        3
    );
    for denial in denials {
        assert!(
            p.completion_of(&denial.join_key).is_none(),
            "no operation behind a denial"
        );
    }
    assert_eq!(p.completions().len(), 1, "one started command, one receipt");
}

/// AC2 — an unauthorized pick is the same typed 403 whether the Butler is missing, not a
/// Butler, unbound or busy (no existence or lane-state disclosure, the Butler never reached,
/// no pick intent row); an authorized pick keeps every 404/409 `pick_*` code in order.
///
/// **Plant (one site):** the same as the AC2 triple test (the allowed resource substituted at
/// request construction): the unauthorized pick on `ghost` would then match Alice's permit and
/// reach the Butler seam. Red: this test (the first four assertions).
#[test]
fn ac2_unauthorized_pick_is_the_same_403_and_an_authorized_pick_keeps_its_codes() {
    // Alice may pick ONLY on hello-spirit, Bob ONLY on ghost: each is unauthorized on the other
    // target, so substituting one resource id for the other changes an asserted outcome.
    let p = Plane::sso(permits(&[
        (&alice(), "butler.option_pick", SPIRIT_TARGET),
        (&bob(), "butler.option_pick", "spirit:ghost"),
    ]));
    let body = r#"{"pick":1,"work_mode":"focus"}"#;
    let pick = |spirit: &str, jwt: &str| {
        call(
            &p,
            "POST",
            &format!("/v1/spirits/{spirit}/pick"),
            Some(jwt),
            body,
        )
    };

    let bob_jwt = p.t.bob.clone();
    let alice_jwt = p.t.alice.clone();
    // Alice on the missing `ghost`; Bob on hello-spirit as not-a-butler, unbound, busy.
    let missing = pick("ghost", &alice_jwt);
    let not_a_butler = pick(SPIRIT, &bob_jwt);
    p.ops.live_butler.store(true, Ordering::SeqCst);
    let unbound = pick(SPIRIT, &bob_jwt);
    *p.ops.principal.lock().unwrap() = Some("butler-principal".into());
    let busy = pick(SPIRIT, &bob_jwt);
    for reply in [&missing, &not_a_butler, &unbound, &busy] {
        assert_eq!(reply.status, 403);
        assert_eq!(reply.body, r#"{"error":"operator_forbidden"}"#);
    }
    assert_eq!(
        p.ops.picks.load(Ordering::SeqCst),
        0,
        "the Butler was never reached"
    );
    assert_eq!(p.submits(), 0);
    assert_eq!(
        p.approvals()
            .iter()
            .filter(|row| row.capability == "butler.pick")
            .count(),
        0,
        "no pick intent row for a denied pick"
    );
    let denials = p.decisions();
    assert_eq!(denials.len(), 4);
    assert!(denials.iter().all(|d| !d.allowed));
    assert_eq!(denials[0].actor, alice().projection());
    assert!(denials[1..].iter().all(|d| d.actor == bob().projection()));

    // Bob, permitted on ghost alone, gets the authorized code there.
    p.ops.live_butler.store(false, Ordering::SeqCst);
    *p.ops.principal.lock().unwrap() = None;
    let reply = pick("ghost", &bob_jwt);
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (404, "spirit_not_loaded")
    );

    // Authorized: every existing code survives, in its own order.
    p.ops.live_butler.store(false, Ordering::SeqCst);
    *p.ops.principal.lock().unwrap() = None;
    let reply = pick(SPIRIT, &alice_jwt);
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (404, "butler_not_found")
    );
    p.ops.live_butler.store(true, Ordering::SeqCst);
    let reply = pick(SPIRIT, &alice_jwt);
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (409, "principal_unbound")
    );
    assert_eq!(
        p.ops.picks.load(Ordering::SeqCst),
        0,
        "unbound: before any Butler write"
    );
    *p.ops.principal.lock().unwrap() = Some("butler-principal".into());
    let reply = pick(SPIRIT, &alice_jwt);
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (409, "pick_lane_busy")
    );
    assert_eq!(p.ops.picks.load(Ordering::SeqCst), 1);
    let intents: Vec<_> = p
        .approvals()
        .into_iter()
        .filter(|row| row.capability == "butler.pick")
        .collect();
    assert_eq!(intents.len(), 1);
    assert_eq!(
        intents[0].actor,
        alice().key(),
        "attributed to the verified actor, never `director`"
    );
}

/// AC2 — audit faults, pre-submit. Barrier AT the mandatory decision append, inject a write
/// failure for an otherwise permitted request and, separately, a policy-denied one: typed audit
/// failure (500 `operator_audit_failed`, the attempted operation id; never a success and never a
/// journaled 403), the original actor at the attempted append, zero submissions and effects.
///
/// **Plant (one site):** `crates/maos-bin/src/operator_door.rs`, in `admit`, the anchor
/// `                    .write_decision(principal, *action, target, correlation, true)\n                    .is_err()`
/// → `.is_err() && false` (ignore the pre-submit append failure). Red: this test (the permitted
/// case reaches submit and answers 200).
#[test]
fn ac2_a_failing_decision_append_blocks_submit_for_a_permitted_and_a_denied_request() {
    let p = Plane::sso(permits(&[(&alice(), "spirit.pause", SPIRIT_TARGET)]));
    let alice_jwt = p.t.alice.clone();
    let mallory_jwt = p.t.mallory.clone();
    for (jwt, actor) in [(alice_jwt, alice()), (mallory_jwt, mallory())] {
        p.probe.seen.lock().unwrap().clear();
        p.probe.decision.arm();
        let addr = p.addr();
        let client = std::thread::spawn(move || {
            let bearer = bearer_header();
            send_raw(
                addr,
                &request(
                    "POST",
                    &format!("/v1/spirits/{SPIRIT}/pause"),
                    &[
                        ("Authorization", bearer.as_str()),
                        ("X-Maos-Operator-Assertion", jwt.as_str()),
                        ("Content-Length", "0"),
                    ],
                    "",
                ),
            )
        });
        p.probe.decision.wait_entered();
        assert_nothing_happened(&p, "while the decision append is parked");
        let attempted = p
            .probe
            .seen
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("record");
        assert_eq!(
            attempted.actor,
            actor.projection(),
            "original actor at the append"
        );
        p.probe.fail_decision.store(true, Ordering::SeqCst);
        p.probe.decision.release();
        let reply = client.join().unwrap();
        assert_eq!(reply.status, 500, "{}", reply.body);
        assert_eq!(reply.error(), "operator_audit_failed");
        assert_eq!(reply.json()["operation_id"], attempted.join_key);
        assert_nothing_happened(&p, "a failed decision append");
        p.probe.fail_decision.store(false, Ordering::SeqCst);
        *p.probe.decision.state.lock().unwrap() = (false, false, false);
    }
}

/// AC2 — audit faults, post-effect. A real effect, a barrier before the completion append, a
/// failed write: exactly one effect, durable admission with the original actor, typed
/// incomplete-receipt failure with the SAME id (`receipt: missing`, `effect: attempted`), no
/// success receipt and no retry; an unaffected operation still completes.
///
/// **Plant (one site):** `crates/maos-bin/src/operator_door.rs`, in `append_completion`, the
/// anchor `                .map_err(|error| error.to_string())??;` → `.map_err(|error| error.to_string())?.ok();`
/// (ignore the post-effect receipt failure). Red: this test (the reply is 200).
#[test]
fn ac2_a_failing_completion_append_after_the_effect_is_a_typed_incomplete_receipt() {
    let p = Plane::sso(permits(&[
        (&alice(), "spirit.pause", SPIRIT_TARGET),
        (&alice(), "spirit.resume", SPIRIT_TARGET),
    ]));
    p.probe.completion.arm();
    p.probe.fail_completion.store(true, Ordering::SeqCst);
    let addr = p.addr();
    let jwt = p.t.alice.clone();
    let client = std::thread::spawn(move || {
        let bearer = bearer_header();
        send_raw(
            addr,
            &request(
                "POST",
                &format!("/v1/spirits/{SPIRIT}/pause"),
                &[
                    ("Authorization", bearer.as_str()),
                    ("X-Maos-Operator-Assertion", jwt.as_str()),
                    ("Content-Length", "0"),
                ],
                "",
            ),
        )
    });
    p.probe.completion.wait_entered();
    assert_eq!(p.lifecycle(), "Paused", "the effect precedes the receipt");
    let admitted = p.decisions();
    assert_eq!(admitted.len(), 1, "durable admission is already on disk");
    assert_eq!(admitted[0].actor, alice().projection());
    p.probe.completion.release();
    let reply = client.join().unwrap();
    assert_eq!(reply.status, 500, "{}", reply.body);
    let body = reply.json();
    assert_eq!(body["error"], "operator_audit_failed");
    assert_eq!(body["operation_id"], admitted[0].join_key, "the same id");
    assert_eq!(body["receipt"], "missing");
    assert_eq!(body["effect"], "attempted");
    assert_eq!(p.submits(), 1);
    assert_eq!(p.lifecycle(), "Paused");
    assert_eq!(p.decisions().len(), 1);
    assert!(p.completions().is_empty(), "the receipt really is missing");

    p.probe.fail_completion.store(false, Ordering::SeqCst);
    let reply = resume(&p, Some(&p.t.alice));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(p.lifecycle(), "Running");
    assert_eq!(p.completions().len(), 1);
    assert_eq!(p.submits(), 2);
}

/// Production admission for a request that is not a door `OperatorCommand`: the SAME Cedar
/// engine adapter `OperatorAdmission::new` and `operator_oneshot::admit` build, over a real
/// policy text.
fn production_authorizer(policy_text: &str) -> OperatorAuthorizer {
    let policy = Arc::new(OperatorPolicy::with_policy(policy_text).expect("a valid Cedar policy"));
    let engine =
        move |principal: &OperatorPrincipal, action: OperatorAction, target: &OperatorTarget| {
            let id = target.id();
            let query = OperatorPolicyQuery {
                action: action.key(),
                resource_kind: target.kind(),
                resource_id: &id,
            };
            match policy.evaluate(principal, &query) {
                OperatorVerdict::Permit => PolicyOutcome::Permit,
                OperatorVerdict::Deny => PolicyOutcome::Deny,
                OperatorVerdict::Unavailable => PolicyOutcome::Unavailable,
            }
        };
    OperatorAuthorizer::new(Arc::new(engine), "op-plane-24").expect("prefix")
}

/// AC2/AC3 — shared-bearer eligibility. For each human-only action (24.3 approve; 24.6 raise
/// and override) a Cedar policy EXPLICITLY permits the shared bearer and a policy rule: through
/// `authorize_action` each is the typed `operator_human_only` deny identifying the actor kind
/// and no effect runs; the same permit admits a verified human; other local verbs stay eligible
/// for the shared bearer under their own permit.
///
/// **Reach:** no door route maps to these three actions until 24.3/24.6, so this goes through
/// the production admission path (`OperatorAuthorizer::authorize_action` over the real Cedar
/// engine adapter), not over the wire. The wire-level shared-bearer deny of an ordinary verb is
/// `ac3_*`; the durable human-only denial row is asserted by the consuming stories.
///
/// **Plant (one site):** `crates/maos-control/src/operator_authz.rs`, in `authorize_action`, the
/// anchor `        if !action.eligible(actor) {` → `if !action.eligible(actor) && action != OperatorAction::Approve {`.
/// Red: this test (the `Approve` rows admit the shared bearer).
#[test]
fn ac2_ac3_a_policy_permitted_shared_bearer_is_denied_the_human_only_actions() {
    let human = alice();
    let bearer = bearer_principal();
    let rule = OperatorPrincipal::policy_rule(
        TrustedRuleLoader::installed()
            .admit_rule("rule-nightly")
            .expect("rule"),
    );
    let targets = [
        (
            OperatorAction::Approve,
            OperatorTarget::approval("ap-1").expect("target"),
        ),
        (
            OperatorAction::BudgetRaise,
            OperatorTarget::budget("hello-spirit").expect("target"),
        ),
        (
            OperatorAction::BudgetOverride,
            OperatorTarget::budget("hello-spirit").expect("target"),
        ),
    ];
    let mut policy = String::new();
    for (action, target) in &targets {
        let resource = format!("{}:{}", target.kind(), target.id());
        for actor in [&human, &bearer, &rule] {
            policy.push_str(&permit(actor, action.key(), &resource));
        }
    }
    policy.push_str(&permit(&bearer, "spirit.pause", SPIRIT_TARGET));
    let authorizer = production_authorizer(&policy);

    let effects = AtomicUsize::new(0);
    let effect = |admission: &Admission| {
        if matches!(admission, Admission::Permit { .. }) {
            effects.fetch_add(1, Ordering::SeqCst);
        }
    };
    for (action, target) in &targets {
        assert!(action.human_only(), "{action:?}");
        for (actor, kind) in [
            (&bearer, OperatorActorKind::SingleBearer),
            (&rule, OperatorActorKind::PolicyRule),
        ] {
            let admission = authorizer.authorize_action(actor, *action, target.clone());
            effect(&admission);
            match admission {
                Admission::Deny {
                    reason,
                    action: denied,
                    ..
                } => {
                    assert_eq!(
                        reason,
                        DenyReason::HumanOnlyAction { actor: kind },
                        "{action:?}"
                    );
                    assert_eq!(reason.code(), "operator_human_only");
                    assert_eq!(denied, *action);
                }
                other => panic!("{action:?} for {kind:?} must be a human-only deny, got {other:?}"),
            }
        }
        // The verified human, under the same permit, is admitted.
        let admission = authorizer.authorize_action(&human, *action, target.clone());
        effect(&admission);
        assert!(
            matches!(admission, Admission::Permit { .. }),
            "{action:?}: {admission:?}"
        );
    }
    assert_eq!(
        effects.load(Ordering::SeqCst),
        3,
        "only the three human admissions ran an effect"
    );

    // An unpermitted human is a plain policy deny, not a human-only deny.
    let stranger = bob();
    let admission =
        authorizer.authorize_action(&stranger, OperatorAction::Approve, targets[0].1.clone());
    assert!(
        matches!(
            admission,
            Admission::Deny {
                reason: DenyReason::NoMatchingPermit,
                ..
            }
        ),
        "{admission:?}"
    );
    // Other local verbs stay eligible for the shared bearer under their own permit.
    let admission = authorizer.authorize_action(
        &bearer,
        OperatorAction::SpiritPause,
        OperatorTarget::spirit("hello-spirit").expect("target"),
    );
    assert!(
        matches!(admission, Admission::Permit { .. }),
        "{admission:?}"
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC3 — SSO explicitly off: the labelled shared bearer
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC3 — with SSO explicitly disabled, two requests with the same valid bearer print exactly
/// `operator: single-bearer` through the real CLI, the decision rows and receipts agree on that
/// one shared actor (no invented name), a ruled deny still denies, an unexpected assertion and a
/// bad bearer cannot enter this mode.
///
/// **Plant (one site):** `crates/maos-cli/src/door_client.rs`, the anchor
/// `        print_operator_label(&response);` → delete the line (suppress the label). Red: this test
/// (the output assertion fails while every row assertion still passes).
#[test]
fn ac3_sso_off_two_requests_with_one_bearer_print_single_bearer_and_receipts_agree() {
    let p = Plane::new(
        Posture::Off,
        permits(&[(&bearer_principal(), "spirit.pause", SPIRIT_TARGET)]),
    );
    let first = p.ctl(None, &["agents"]);
    let second = p.ctl(None, &["pause", SPIRIT]);
    for run in [&first, &second] {
        run.ok();
        assert!(
            run.stderr.contains("operator: single-bearer"),
            "{}",
            run.text()
        );
    }
    // A ruled deny still denies (no `resume` permit), attributed to the shared actor.
    let denied = p.ctl(None, &["resume", SPIRIT]);
    denied.exit(77);
    assert!(
        denied.stderr.contains("operator_forbidden"),
        "{}",
        denied.text()
    );
    assert_eq!(p.lifecycle(), "Paused", "the denied resume did nothing");

    // An assertion while SSO is explicitly off is refused, not ignored; so is a bad bearer.
    let alice_jwt = p.t.alice.clone();
    let unexpected = p.ctl(Some(&alice_jwt), &["agents"]);
    unexpected.exit(77);
    assert!(
        !unexpected.stderr.contains("single-bearer"),
        "{}",
        unexpected.text()
    );
    let file = p.assertion_file(&alice_jwt);
    let bad_bearer = p.ctl_with(None, "not-the-door-bearer", &["pause", SPIRIT]);
    bad_bearer.exit(77);
    let _ = file;

    let decisions = p.decisions();
    assert_eq!(decisions.len(), 2, "one allowed pause, one denied resume");
    assert_eq!(decisions[0].actor, ActorProjection::SingleBearer);
    assert!(decisions[0].allowed);
    assert_eq!(decisions[1].actor, ActorProjection::SingleBearer);
    assert!(!decisions[1].allowed);
    let (_, receipt) = p
        .completion_of(&decisions[0].join_key)
        .expect("the pause receipt");
    assert_eq!(receipt["actor"], bearer_principal().key());
    assert_eq!(receipt["actor"], "operator:single-bearer");
    assert!(p.completion_of(&decisions[1].join_key).is_none());
    p.assert_no_secrets(&[&first, &second, &denied, &unexpected, &bad_bearer], &[]);
}

/// AC3 — configured-but-down SSO cannot enter the single-bearer mode: bearer-only requests are
/// 401 (no label), and the CLI prints no `single-bearer` for it.
///
/// **Plant (one site):** `crates/maos-bin/src/operator_wiring.rs`, the anchor
/// `            None if self.verifier.sso_configured() => Err(AuthnFailure::Invalid),` → fall through to
/// the shared bearer (`None => Ok(OperatorPrincipal::single_bearer(bearer)),`). Red: this test.
#[test]
fn ac3_configured_down_sso_is_not_the_single_bearer_mode() {
    let p = Plane::new(
        Posture::Down,
        permits(&[(&bearer_principal(), "spirit.pause", SPIRIT_TARGET)]),
    );
    for args in [&["agents"][..], &["pause", SPIRIT][..]] {
        let run = p.ctl(None, args);
        run.exit(77);
        assert!(!run.stderr.contains("single-bearer"), "{}", run.text());
    }
    assert_nothing_happened(&p, "bearer-only against configured-down SSO");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC4 — the two real one-shot children behind installer-pinned trust
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// The installer's trust for `child`'s store: SSO ON, issuer `IDP_A`, audience `AUD`, ES256,
/// the keys of `idp`, and `policy` as the Cedar policy.
fn sso_trust(child: &Child, policy: &str, idp: &Idp) -> InstalledTrust {
    let store = child.audit_db().parent().expect("store dir").to_owned();
    fs::create_dir_all(&store).expect("store dir");
    InstalledTrust::install_with_sso(
        child.tmp.path(),
        &store,
        BEARER,
        policy,
        &[IDP_A],
        AUD,
        &jwks(&[idp]),
    )
}

static PROOFS: AtomicUsize = AtomicUsize::new(0);

/// Run the real one-shot `mode` as the holder of `bearer` and the proof `jwt`.
fn run_child(
    child: &Child,
    mode: &str,
    trust: &InstalledTrust,
    bearer: Option<&str>,
    jwt: Option<&str>,
    envs: &[(&str, String)],
) -> Output {
    let mut command = child.command(mode);
    match bearer {
        Some(bearer) => trust.apply(&mut command, bearer),
        None => {
            trust.apply(&mut command, "unused");
            command.env_remove("MAOS_OPERATOR_BEARER_TOKEN");
        }
    }
    if let Some(jwt) = jwt {
        let path = child.tmp.path().join(format!(
            "proof-{}.jwt",
            PROOFS.fetch_add(1, Ordering::SeqCst)
        ));
        fs::write(&path, jwt).expect("write the proof");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("protect it");
        command.env("MAOS_OPERATOR_ASSERTION_FILE", path);
    }
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run the child")
}

/// The operator decision rows in the child's real Approval Decision Log, oldest first.
fn child_decisions(child: &Child) -> Vec<OperatorDecisionRecord> {
    let db = child.audit_db();
    if !db.exists() {
        return Vec::new();
    }
    let conn =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open the child's audit store");
    let mut statement = conn
        .prepare(
            "SELECT actor, target, capability, intent, decision, reasoning \
             FROM approval_decision_log ORDER BY decision_id",
        )
        .expect("prepare");
    statement
        .query_map([], |row| {
            Ok(maos_domain::invariants::i4::ApprovalDecision {
                actor: row.get(0)?,
                target: row.get(1)?,
                capability: row.get(2)?,
                intent: row.get(3)?,
                decision: row.get::<_, i64>(4)? != 0,
                reasoning: row.get(5)?,
            })
        })
        .map(|rows| {
            rows.filter_map(Result::ok)
                .filter_map(|row| OperatorDecisionRecord::from_approval_decision(&row))
                .collect()
        })
        .unwrap_or_default()
}

/// No credential canary in the child's output or any file of its audit directory.
fn assert_child_clean(child: &Child, output: &Output, secrets: &[&str], what: &str) {
    let mut hay = vec![output.stdout.clone(), output.stderr.clone()];
    if let Ok(entries) = fs::read_dir(child.audit_db().parent().expect("audit dir")) {
        for entry in entries.flatten() {
            hay.push(fs::read(entry.path()).unwrap_or_default());
        }
    }
    for secret in secrets.iter().copied().chain([BEARER, BAD_BEARER]) {
        for bytes in &hay {
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes()),
                "{what}: a credential surfaced"
            );
        }
    }
}

/// AC4 — the real `legal-hold-release` child, one target, three identities, installer-pinned SSO
/// trust: absent (no bearer; bearer without proof; wrong bearer; proof signed by an untrusted
/// key) → typed unauthenticated exit, hold unchanged, no row; unauthorized (Bob, authenticated,
/// no permit) → typed forbidden exit, hold unchanged, exactly one attributable denial row;
/// permitted (Alice) → exit 0, the guarded release ran, the allowed row precedes it.
///
/// **Plant (one site):** `crates/maos-bin/src/main.rs`, the `legal-hold-release` arm, the anchor
/// `            ) {\n                refusal.emit_and_exit();\n            }\n            let released =` →
/// replace `refusal.emit_and_exit();` with `let _ = refusal;` (bypass ONLY release admission).
/// Red: this test; the erase test stays green.
#[test]
fn ac4_release_child_absent_unauthorized_and_permitted() {
    let idp = Idp::new(IDP_A, "ka");
    let rogue = Idp::new(IDP_A, "ka");
    let (alice_jwt, bob_jwt, rogue_jwt) =
        (idp.token("alice"), idp.token("bob"), rogue.token("alice"));
    let child = Child::new();
    child.seed_hold();
    let trust = sso_trust(
        &child,
        &permit(
            &alice(),
            "legal_hold.release",
            &format!("legal_hold:{PRINCIPAL}"),
        ),
        &idp,
    );
    let mode = "legal-hold-release";
    let secrets = [alice_jwt.as_str(), bob_jwt.as_str(), rogue_jwt.as_str()];
    let unchanged = |what: &str, rows: usize| {
        assert_eq!(child.holds(), 1, "{what}: the hold is unchanged");
        assert_eq!(child_decisions(&child).len(), rows, "{what}: decision rows");
    };

    // Absent identity, in every way the caller can be unauthenticated.
    let output = run_child(&child, mode, &trust, None, None, &[]);
    assert_typed(
        &output,
        "operator_credentials_missing",
        EXIT_UNAUTHENTICATED,
        "no bearer",
    );
    unchanged("no bearer", 0);
    let output = run_child(&child, mode, &trust, Some(BEARER), None, &[]);
    assert_typed(
        &output,
        "operator_assertion_required",
        EXIT_UNAUTHENTICATED,
        "bearer, no proof",
    );
    unchanged("bearer, no proof", 0);
    let output = run_child(
        &child,
        mode,
        &trust,
        Some(BAD_BEARER),
        Some(&alice_jwt),
        &[],
    );
    assert_typed(
        &output,
        "operator_bearer_invalid",
        EXIT_UNAUTHENTICATED,
        "wrong bearer",
    );
    assert_child_clean(&child, &output, &secrets, "wrong bearer");
    unchanged("wrong bearer", 0);
    let output = run_child(&child, mode, &trust, Some(BEARER), Some(&rogue_jwt), &[]);
    assert_typed(
        &output,
        "operator_assertion_invalid",
        EXIT_UNAUTHENTICATED,
        "untrusted key",
    );
    assert_child_clean(&child, &output, &secrets, "untrusted key");
    unchanged("untrusted key", 0);

    // Unauthorized: authenticated Bob holds no permit.
    let output = run_child(&child, mode, &trust, Some(BEARER), Some(&bob_jwt), &[]);
    assert_typed(
        &output,
        "operator_forbidden",
        EXIT_FORBIDDEN,
        "unauthorized",
    );
    assert_child_clean(&child, &output, &secrets, "unauthorized");
    unchanged("unauthorized", 1);
    let denial = child_decisions(&child).pop().expect("the denial row");
    assert!(!denial.allowed);
    assert_eq!(denial.actor, bob().projection());
    assert_eq!(denial.action, "legal_hold.release");
    // R1 — the stored row carries the SAME durable projection as the door's: never the principal.
    assert_eq!(denial.target, "legal_hold:redacted");
    assert!(!denial.target.contains(PRINCIPAL));

    // Permitted: Alice reaches the guarded release.
    let output = run_child(&child, mode, &trust, Some(BEARER), Some(&alice_jwt), &[]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: Value = serde_json::from_slice(&output.stdout).expect("release receipt");
    assert_eq!(receipt["released"], true);
    assert_eq!(child.holds(), 0, "permitted: the guarded release ran");
    let rows = child_decisions(&child);
    assert_eq!(rows.len(), 2);
    assert!(rows[1].allowed);
    assert_eq!(rows[1].actor, alice().projection());
    for row in &rows {
        assert_eq!(
            row.target, "legal_hold:redacted",
            "permit and deny rows alike"
        );
        assert!(
            !row.target.contains(PRINCIPAL) && !row.join_key.contains(PRINCIPAL),
            "the held principal is in no stored row"
        );
    }
    assert_child_clean(&child, &output, &secrets, "permitted");
}

/// AC4 — the real `collective-erase` child, one target, three identities. Absent and
/// unauthorized are typed refusals BEFORE any backend step (the missing-Postgres prerequisite
/// message never appears); permitted admission passes (its allowed row is durable) and the child
/// stops at the DISTINCT downstream prerequisite (`MAOS_LOOM_POSTGRES` absent: exit 1, not a
/// denial). The backed positive erase is the separate Postgres journey.
///
/// **Plant (one site):** `crates/maos-bin/src/main.rs`, the `collective-erase` arm, the anchor
/// `            ) {\n                refusal.emit_and_exit();\n            }\n            let port = collective_port` →
/// replace `refusal.emit_and_exit();` with `let _ = refusal;` (bypass ONLY erase admission).
/// Red: this test (the unauthorized child reaches the prerequisite); the release test stays green.
#[test]
fn ac4_erase_child_absent_unauthorized_and_permitted() {
    let idp = Idp::new(IDP_A, "ka");
    let rogue = Idp::new(IDP_A, "ka");
    let (alice_jwt, bob_jwt, rogue_jwt) =
        (idp.token("alice"), idp.token("bob"), rogue.token("alice"));
    let target = format!("collective:({TENANT},{PID},default,{KEY})");
    let child = Child::new();
    let trust = sso_trust(&child, &permit(&alice(), "collective.erase", &target), &idp);
    let mode = "collective-erase";
    let secrets = [alice_jwt.as_str(), bob_jwt.as_str(), rogue_jwt.as_str()];
    let prerequisite = "collective erase requires MAOS_LOOM_POSTGRES";

    let output = run_child(&child, mode, &trust, None, None, &[]);
    assert_typed(
        &output,
        "operator_credentials_missing",
        EXIT_UNAUTHENTICATED,
        "no bearer",
    );
    let output = run_child(&child, mode, &trust, Some(BEARER), Some(&rogue_jwt), &[]);
    assert_typed(
        &output,
        "operator_assertion_invalid",
        EXIT_UNAUTHENTICATED,
        "untrusted key",
    );
    assert_child_clean(&child, &output, &secrets, "untrusted key");
    assert_eq!(child_decisions(&child).len(), 0);

    let output = run_child(&child, mode, &trust, Some(BEARER), Some(&bob_jwt), &[]);
    assert_typed(
        &output,
        "operator_forbidden",
        EXIT_FORBIDDEN,
        "unauthorized",
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains(prerequisite),
        "a denied erase stops before any backend step: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_child_clean(&child, &output, &secrets, "unauthorized");
    let rows = child_decisions(&child);
    assert_eq!(rows.len(), 1, "exactly one attributable denial row");
    assert!(!rows[0].allowed);
    assert_eq!(rows[0].actor, bob().projection());
    assert_eq!(rows[0].action, "collective.erase");
    assert_eq!(rows[0].target, target);

    let output = run_child(&child, mode, &trust, Some(BEARER), Some(&alice_jwt), &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(prerequisite),
        "permitted reaches the downstream prerequisite: {stderr}"
    );
    assert!(
        stdout_code(&output).starts_with("<no typed refusal"),
        "not an admission refusal"
    );
    let rows = child_decisions(&child);
    assert_eq!(
        rows.len(),
        2,
        "the permit is durable before the downstream guard"
    );
    assert!(rows[1].allowed);
    assert_eq!(rows[1].actor, alice().projection());
    assert_child_clean(&child, &output, &secrets, "permitted");
}

/// AC4 — against the SAME protected store, each child is launched first with a valid operator
/// proof that the installed policy denies PLUS a caller-selected permissive policy, then with a
/// proof signed only by caller-selected keys / issuer / audience, then through home/config
/// indirection and a replaced trust root. Every caller-selected input is a TRUST refusal (never
/// a downstream backend failure) with zero release/erase and no row; home/config indirection
/// changes nothing (the installed policy still denies). Installed-trust positives are the
/// permitted rows of the two tests above.
///
/// **Plants (independently, one site each):** `crates/maos-bin/src/operator_trust.rs`, delete the
/// entry `    "MAOS_PDP_POLICY_INLINE",` from `OVERRIDE_ENV` (caller policy honored) — red: the
/// policy leg; delete `    "MAOS_SSO_JWKS",` (caller verifier honored) — red: the verifier leg.
#[test]
fn ac4_caller_selected_trust_is_refused_on_both_children_and_indirection_changes_nothing() {
    let idp = Idp::new(IDP_A, "ka");
    let rogue = Idp::new(IDP_A, "ka");
    let (alice_jwt, bob_jwt, rogue_jwt) =
        (idp.token("alice"), idp.token("bob"), rogue.token("alice"));
    for mode in ["legal-hold-release", "collective-erase"] {
        let child = Child::new();
        child.seed_hold();
        let policy = if mode == "legal-hold-release" {
            permit(
                &alice(),
                "legal_hold.release",
                &format!("legal_hold:{PRINCIPAL}"),
            )
        } else {
            permit(
                &alice(),
                "collective.erase",
                &format!("collective:({TENANT},{PID},default,{KEY})"),
            )
        };
        let trust = sso_trust(&child, &policy, &idp);
        let secrets = [alice_jwt.as_str(), bob_jwt.as_str(), rogue_jwt.as_str()];
        let policy_file = child.tmp.path().join("caller-policy.cedar");
        fs::write(&policy_file, PERMISSIVE).expect("caller policy");

        let refused = |output: &Output, what: &str| {
            assert_typed(output, "operator_trust_caller_override", EXIT_TRUST, what);
            assert!(
                !String::from_utf8_lossy(&output.stderr).contains("requires MAOS_LOOM_POSTGRES"),
                "{what}: a trust refusal outranks the backend prerequisite"
            );
            assert_eq!(child.holds(), 1, "{what}: nothing was released");
            assert_eq!(child_decisions(&child).len(), 0, "{what}: no row");
            assert_child_clean(&child, output, &secrets, what);
        };

        // Valid proof, installed policy denies, caller-selected permissive policy.
        for (name, value) in [
            ("MAOS_PDP_POLICY_INLINE", PERMISSIVE.to_owned()),
            ("MAOS_PDP_POLICY", PERMISSIVE.to_owned()),
            ("MAOS_PDP_POLICY_FILE", policy_file.display().to_string()),
        ] {
            let output = run_child(
                &child,
                mode,
                &trust,
                Some(BEARER),
                Some(&bob_jwt),
                &[(name, value)],
            );
            refused(&output, &format!("{mode}: caller policy {name}"));
        }
        // Installed policy permits Alice; her proof is signed only by a caller-selected key and
        // the caller selects the verifier.
        for name in [
            "MAOS_SSO_JWKS",
            "MAOS_SSO_ISSUERS",
            "MAOS_SSO_AUDIENCE",
            "MAOS_SSO_ALGS",
            "MAOS_SSO_DISCOVERY_ISSUER",
        ] {
            let output = run_child(
                &child,
                mode,
                &trust,
                Some(BEARER),
                Some(&rogue_jwt),
                &[(name, "attacker-chosen".to_owned())],
            );
            refused(&output, &format!("{mode}: caller verifier {name}"));
        }
        // Replacing the trust root.
        for name in ["MAOS_OPERATOR_TRUST_DIR", "MAOS_OPERATOR_TRUST_REGISTRY"] {
            let output = run_child(
                &child,
                mode,
                &trust,
                Some(BEARER),
                Some(&bob_jwt),
                &[(name, child.tmp.path().display().to_string())],
            );
            refused(&output, &format!("{mode}: caller trust root {name}"));
        }
        // Config indirection to a permissive, perfectly shaped fake registry changes nothing: the
        // installed policy still decides, and denies Bob.
        let fake_root = child.tmp.path().join("fake-etc");
        let fake = fake_root.join("maos").join("trust");
        fs::create_dir_all(&fake).expect("fake trust");
        fs::write(fake.join("operator.cedar"), PERMISSIVE).expect("fake policy");
        let config_only = [
            ("XDG_CONFIG_DIRS", fake_root.display().to_string()),
            ("XDG_CONFIG_HOME", fake_root.display().to_string()),
        ];
        let output = run_child(
            &child,
            mode,
            &trust,
            Some(BEARER),
            Some(&bob_jwt),
            &config_only,
        );
        assert_typed(
            &output,
            "operator_forbidden",
            EXIT_FORBIDDEN,
            &format!("{mode}: config indirection"),
        );
        assert_eq!(
            child.holds(),
            1,
            "{mode}: config indirection released nothing"
        );
        assert_eq!(child_decisions(&child).len(), 1, "{mode}: one denial row");
        // Home indirection moves the store the child opens: the installer never registered THAT
        // store, so it is a trust refusal, and the registered store is untouched.
        let home = [
            ("MAOS_HOME", fake_root.display().to_string()),
            ("HOME", fake_root.display().to_string()),
        ];
        let output = run_child(&child, mode, &trust, Some(BEARER), Some(&bob_jwt), &home);
        assert_eq!(
            output.status.code(),
            Some(EXIT_TRUST),
            "{mode}: home indirection"
        );
        assert!(
            stdout_code(&output).starts_with("operator_trust_"),
            "{mode}: {}",
            stdout_code(&output)
        );
        assert_eq!(
            child.holds(),
            1,
            "{mode}: home indirection released nothing"
        );
        assert_eq!(
            child_decisions(&child).len(),
            1,
            "{mode}: the registered store is untouched"
        );
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Epic 24 sessions are appended BELOW this line by their stories.
//   24.2 — authenticated reads / inbox            (reuse `Plane`, `Tokens`, `Run`)
//   24.3 — durable approval before mint           (reuse `production_authorizer`, `Plane`)
//   24.4 — bounded `PolicyRule` actor
//   24.5 — Spirit subject / delegated receiver    (reuse the receiver-freshness fixtures)
//   24.6 — budget raise / override
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[path = "operator_plane_24/approval_hold_24_3.rs"]
mod approval_hold_24_3;

#[path = "operator_plane_24/budgets_24_6.rs"]
mod budgets_24_6;

#[cfg(unix)]
#[path = "operator_plane_24/foreign_unload_38.rs"]
mod foreign_unload_38;

#[path = "operator_plane_24/needs_you_24_2.rs"]
mod needs_you_24_2;

#[path = "operator_plane_24/per_spirit_pdp_24_5.rs"]
mod per_spirit_pdp_24_5;

#[path = "operator_plane_24/policy_containment_24_4.rs"]
mod policy_containment_24_4;
