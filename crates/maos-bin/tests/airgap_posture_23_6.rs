//! Story 23-6 — the enterprise posture without an outbound route (AC1, AC3, AC4).
//!
//! What this file proves, and what it does not:
//!
//! * AC1 (a–c): the daemon boots with static-key SSO, a local at-rest master key and a SIEM file sink
//!   (all local material, generated per run), the posture line says so, an accepted assertion writes
//!   one kind-30 `identity.asserted` row, and an expired or foreign-key assertion writes none and
//!   refuses the mint. In-process, the seal round trip and one SIEM file record are checked through
//!   `EnterpriseRuntime::from_env_with`. CI runs this binary in the profile
//!   `--no-default-features --features network,wasm-host` (no `online-adapters`).
//! * AC3: a data-driven removability matrix. Each row is one online adapter, the variable that would
//!   point it at an endpoint, and the ruled outcome and posture line in the profile without
//!   `online-adapters`, with a loopback fixture listener that must see zero connections. **Each
//!   later adapter story (23-1, 23-3, 23-4, 23-5) adds its own row in its own PR**, with its entry in
//!   `ONLINE_ADAPTERS` (`src/enterprise_identity.rs`) and its variable in `scrubbed_command`. The
//!   zero count is meaningful for the KMS row only: in the default build the same listener is shown
//!   to SEE the KMS probe (the control). The discovery row's count is vacuous (discovery accepts
//!   public `https` only, so an `http` loopback issuer is refused before any socket in every build);
//!   that row is proved by its reason string and posture line. The default-build clause "the variable
//!   unset starts no adapter" is the in-process test `unset_adapter_variables_start_no_adapter`;
//!   "opens no socket" is owned by the namespace witness.
//! * AC4: the posture line lists the compiled and the configured adapters; `--version` carries a
//!   `features:` line that matches the build.
//!
//! Not proved here: that the process opens no socket at all. That is the namespace witness
//! (`tests/air-gap-netns-corroborate.sh`, hosted-only, deferred). The `air-gap` cargo feature is a
//! compile-shape control, not the boundary.
//!
//! Every subprocess runs with a scrubbed environment (an ambient `MAOS_SSO_*`, `MAOS_KMS_*`,
//! `MAOS_SIEM_*`, `MAOS_OTLP_*`, `MAOS_MCP_*`, `MAOS_REGISTRY_URI` or `MAOS_AUDIT_KEY` would flip the
//! posture); the in-process test clears and restores every such variable under one lock. No sleeps:
//! every wait is a channel receive under an outer deadline.

#![cfg(feature = "network")]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use maos_bin::enterprise_identity::{
    append_identity_asserted, configure_kms_from_env, configure_siem_from_env,
    online_adapters_line, AuditFilter, EnterpriseRuntime, SsoDownReason, SsoEnv,
};
use maos_domain::ports::CryptoProvider;
use maos_kernel_core::security::RingCryptoProvider;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};

const ISSUER: &str = "https://idp.airgap.test";
const AUDIENCE: &str = "maos-airgap-posture";
const SUBJECT: &str = "enclave-operator@airgap.test";
const KID: &str = "posture-key-1";
const OUTER_DEADLINE: Duration = Duration::from_secs(120);

/// The compiled-adapter text the boot line must carry in this build shape.
#[cfg(feature = "online-adapters")]
const COMPILED: &str =
    "compiled: kms-endpoint, oidc-discovery, otel-collector, siem-endpoint, mcp-oauth;";
#[cfg(not(feature = "online-adapters"))]
const COMPILED: &str = "compiled: none;";

fn workspace_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after the epoch")
        .as_secs()
}

fn b64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

/// An ES256 key pair generated for this test run; nothing is committed.
struct TestKey {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
}

impl TestKey {
    fn generate() -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .expect("generate an ES256 key");
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .expect("load the ES256 key");
        Self { pair, rng }
    }

    /// The static key set holding this key's public half, as `MAOS_SSO_JWKS` takes it.
    fn jwks(&self) -> String {
        let public = self.pair.public_key().as_ref();
        assert_eq!(public.len(), 65, "uncompressed P-256 point");
        format!(
            "{{\"keys\":[{{\"kty\":\"EC\",\"crv\":\"P-256\",\"use\":\"sig\",\"alg\":\"ES256\",\
             \"kid\":\"{KID}\",\"x\":\"{}\",\"y\":\"{}\"}}]}}",
            b64url(&public[1..33]),
            b64url(&public[33..65])
        )
    }

    /// An assertion issued `iat_ago` seconds ago that expires at `now + exp_in` (negative = already
    /// expired). The verifier has zero leeway, so the offsets leave no flake window.
    fn assertion(&self, iat_ago: u64, exp_in: i64) -> String {
        let now = now_secs();
        let exp = now.saturating_add_signed(exp_in);
        let header = format!("{{\"alg\":\"ES256\",\"typ\":\"JWT\",\"kid\":\"{KID}\"}}");
        let claims = format!(
            "{{\"iss\":\"{ISSUER}\",\"aud\":\"{AUDIENCE}\",\"sub\":\"{SUBJECT}\",\
             \"iat\":{},\"exp\":{exp}}}",
            now - iat_ago
        );
        let signing_input = format!(
            "{}.{}",
            b64url(header.as_bytes()),
            b64url(claims.as_bytes())
        );
        let signature = self
            .pair
            .sign(&self.rng, signing_input.as_bytes())
            .expect("sign the assertion");
        format!("{signing_input}.{}", b64url(signature.as_ref()))
    }
}

/// The variables of one posture boot: static-key SSO, local master key, file sink, encrypted-file
/// secret backend.
fn posture_vars(jwks: &str, assertion: &str, sink: &Path) -> Vec<(String, String)> {
    vec![
        ("MAOS_SSO_JWKS".into(), jwks.into()),
        ("MAOS_SSO_ISSUERS".into(), ISSUER.into()),
        ("MAOS_SSO_AUDIENCE".into(), AUDIENCE.into()),
        ("MAOS_SSO_ASSERTION".into(), assertion.into()),
        ("MAOS_KMS_MASTER_KEY".into(), "42".repeat(32)),
        ("MAOS_SIEM_FILE".into(), sink.display().to_string()),
        ("MAOS_SECRETS_BACKEND".into(), "encrypted-file".into()),
    ]
}

/// A `maos` command with a scrubbed environment and a scratch home. Nothing is inherited, so no
/// `MAOS_SSO_*`, `MAOS_KMS_*`, `MAOS_SIEM_*`, `MAOS_OTLP_*`, `MAOS_MCP_*`, `MAOS_REGISTRY_URI` or
/// `MAOS_AUDIT_KEY` of the runner reaches it.
fn scrubbed_command(world: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
    command
        .env_clear()
        .current_dir(workspace_root())
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", world)
        .env("MAOS_HOME", world.join("maos"))
        .env("XDG_DATA_HOME", world.join("xdg-data"))
        .env("XDG_CONFIG_HOME", world.join("xdg-config"))
        .env("MAOS_NOTIFY_DISABLE", "1")
        .env(
            "MAOS_OPERATOR_POLICY_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/operator-permit-all.cedar"
            ),
        )
        .env("MAOS_OLLAMA_URL", "skip")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Run `command` to completion under [`OUTER_DEADLINE`]; a hung boot is killed and fails the test.
fn run_bounded(mut command: Command) -> Output {
    let child = command.spawn().expect("start maos");
    let pid = child.id();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    match receiver.recv_timeout(OUTER_DEADLINE) {
        Ok(output) => output.expect("collect maos output"),
        Err(_) => {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            panic!("maos did not finish within the outer deadline");
        }
    }
}

/// The `MAOS_ONE_SHOT=hello-spirit` boot (replay inference, no key, no network surface of its own):
/// one governed mint at pid 0 that reads `MAOS_SSO_ASSERTION` through `assertion_supply::supply`.
fn one_shot(world: &Path, vars: &[(String, String)]) -> Output {
    let mut command = scrubbed_command(world);
    command
        .env("MAOS_ONE_SHOT", "hello-spirit")
        .env("MAOS_INFERENCE_MODE", "replay")
        .env(
            "MAOS_REPLAY_CASSETTE",
            workspace_root().join("crates/maos-journey-test/cassettes/j0/shell-intro.json"),
        );
    for (name, value) in vars {
        command.env(name, value);
    }
    run_bounded(command)
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The kind-30 rows of the scratch home's Transparency Log (empty when the log was never created).
fn identity_rows(world: &Path) -> Vec<maos_audit::AuditEntry> {
    let db = world.join("maos/audit/transparency.sqlite");
    if !db.exists() {
        return Vec::new();
    }
    maos_audit::query(
        &db,
        AuditFilter {
            kind: Some("identity.asserted".to_owned()),
            ..AuditFilter::default()
        },
    )
    .expect("query the Transparency Log")
}

// ── AC1 (a): the posture boots from local material ──────────────────────────

/// Proven red (recorded, not asserted here): this test's `COMPILED` and the product's list share the
/// `online-adapters` cfg, so this test alone does not go red if the umbrella leaks into the profile;
/// that is caught in the profile CI step by the 23-0 shape pin and by the by-name pin of
/// `every_online_adapter_is_absent_in_the_profile_and_dials_nothing` (which only exists in the
/// profile shape). An assertion signed by a key absent from the JWKS fails the row count below.
#[test]
fn the_posture_boots_from_local_material_and_writes_one_identity_row() {
    let key = TestKey::generate();
    let world = tempfile::tempdir().expect("scratch home");
    let sink = world.path().join("siem.log");
    let assertion = key.assertion(5, 600);
    let vars = posture_vars(&key.jwks(), &assertion, &sink);

    let output = one_shot(world.path(), &vars);
    let stderr = stderr_of(&output);

    assert!(output.status.success(), "boot failed: {stderr}");
    // The line only reports that the variables are present; the next assertions check that nothing
    // is configured-down and that the mint really happened.
    assert!(
        stderr.contains("sso=true, kms=true, siem=true"),
        "the enterprise line must report all three controls: {stderr}"
    );
    assert!(
        !stderr.contains("configured but down"),
        "no subsystem is down: {stderr}"
    );
    assert!(
        stderr.contains("online adapters ") && stderr.contains(COMPILED),
        "the posture line must list the compiled adapters of this build ({COMPILED}): {stderr}"
    );
    assert!(
        stderr.contains("configured: none"),
        "no online-adapter variable is set: {stderr}"
    );
    assert!(
        stderr.contains("registry-fetch=disabled"),
        "no registry URI is set, so registry fetch is off: {stderr}"
    );
    let rows = identity_rows(world.path());
    assert_eq!(rows.len(), 1, "exactly one identity.asserted row: {rows:?}");
    assert_eq!(rows[0].spirit_pid, 0, "the one-shot mints at pid 0");
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains(&assertion)
            && !stderr.contains(&assertion),
        "the assertion that was supplied never reaches stdout or stderr"
    );
}

// ── AC1 (c): a bad assertion is refused and writes nothing ──────────────────

/// Plausible bug: a verification failure falls open to an unauthenticated mint, or the row is written
/// before the verdict. An expired assertion (zero leeway) and one signed by a key that is not in the
/// static set must each refuse the mint, leave no kind-30 row and never run the Spirit.
#[test]
fn an_expired_or_foreign_assertion_is_refused_and_leaves_no_identity_row() {
    let key = TestKey::generate();
    let stranger = TestKey::generate();
    for (label, jwks, assertion) in [
        ("expired", key.jwks(), key.assertion(700, -10)),
        ("foreign key", key.jwks(), stranger.assertion(5, 600)),
    ] {
        let world = tempfile::tempdir().expect("scratch home");
        let sink = world.path().join("siem.log");
        let output = one_shot(world.path(), &posture_vars(&jwks, &assertion, &sink));
        let stderr = stderr_of(&output);
        assert!(
            !output.status.success(),
            "{label}: the mint must be refused, not fall open: {stderr}"
        );
        assert!(
            stderr.contains("failed to issue capability token"),
            "{label}: the refusal is the typed mint error: {stderr}"
        );
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("introduction"),
            "{label}: the Spirit must not have run"
        );
        assert!(
            identity_rows(world.path()).is_empty(),
            "{label}: a refused assertion writes no identity.asserted row"
        );
    }
}

// ── AC1 (b): the seal round trip and the SIEM file record, in process ───────

static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Holds the process-environment lock, clears every posture variable the runner might carry, and
/// restores them on drop. `EnterpriseRuntime::from_env_with` reads `MAOS_KMS_*`/`MAOS_SIEM_*` from the
/// process, so this test is the only one in the file that touches it.
struct EnvScope {
    _lock: MutexGuard<'static, ()>,
    saved: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    set: Vec<&'static str>,
}

impl EnvScope {
    fn enter(vars: &[(&'static str, String)]) -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prefixes = [
            "MAOS_SSO_",
            "MAOS_KMS_",
            "MAOS_SIEM_",
            "MAOS_OTLP_",
            "MAOS_MCP_",
            "MAOS_REGISTRY_URI",
            "MAOS_AUDIT_KEY",
        ];
        let saved: Vec<_> = std::env::vars_os()
            .filter(|(name, _)| {
                let name = name.to_string_lossy();
                prefixes.iter().any(|prefix| name.starts_with(prefix))
            })
            .collect();
        for (name, _) in &saved {
            std::env::remove_var(name);
        }
        for (name, value) in vars {
            std::env::set_var(name, value);
        }
        Self {
            _lock: lock,
            saved,
            set: vars.iter().map(|(name, _)| *name).collect(),
        }
    }

    /// Set more variables inside the scope already held (restored on drop).
    fn set_more(&mut self, vars: &[(&'static str, String)]) {
        for (name, value) in vars {
            std::env::set_var(name, value);
            self.set.push(name);
        }
    }
}

impl Drop for EnvScope {
    fn drop(&mut self) {
        for name in &self.set {
            std::env::remove_var(name);
        }
        for (name, value) in &self.saved {
            std::env::set_var(name, value);
        }
    }
}

/// Plausible bug: the seal hook passes plaintext through, or opens under a different key; the SIEM
/// forward drops the record or writes nothing to the file. The sealed bytes must differ from the
/// plaintext and open with the same local key; one record must reach the sink file.
#[test]
fn the_local_key_seal_round_trips_and_the_siem_file_receives_a_record() {
    // The 23-4 SIEM forward stamps a monotonic time; the test process must start the clock first.
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    const PLAINTEXT: &[u8] = b"{\"collective\":\"row\",\"canary\":\"airgap-seal-canary-2306\"}";
    let key = TestKey::generate();
    let world = tempfile::tempdir().expect("scratch dir");
    let db = world.path().join("transparency.sqlite");
    let sink = world.path().join("siem.log");
    {
        let conn = rusqlite::Connection::open(&db).expect("open the scratch log");
        conn.execute_batch(
            "CREATE TABLE transparency_log (
                frame_id BLOB NOT NULL PRIMARY KEY, timestamp_ns INTEGER NOT NULL,
                spirit_pid INTEGER NOT NULL, boot_nonce INTEGER NOT NULL, capability_token BLOB,
                kind INTEGER NOT NULL, intent TEXT NOT NULL, payload_redacted BLOB NOT NULL,
                origin INTEGER NOT NULL);",
        )
        .expect("schema");
        conn.close().expect("close");
    }
    append_identity_asserted(
        &db,
        0,
        7,
        SUBJECT,
        ISSUER,
        "provider.infer",
        1_700_000_000_000_000_000,
    )
    .expect("write one identity row");

    let _env = EnvScope::enter(&[
        ("MAOS_KMS_MASTER_KEY", "42".repeat(32)),
        ("MAOS_SIEM_FILE", sink.display().to_string()),
    ]);
    let kms = configure_kms_from_env(&maos_domain::outbound_declaration::Declarations::default())
        .expect("a valid local key selects")
        .expect("a KMS is configured");
    let siem = configure_siem_from_env(&maos_domain::outbound_declaration::Declarations::default())
        .expect("a file sink selects")
        .expect("a SIEM sink is configured");
    let sso = SsoEnv {
        jwks: Some(key.jwks()),
        issuers: Some(ISSUER.to_owned()),
        audience: Some(AUDIENCE.to_owned()),
        ..SsoEnv::default()
    };
    let crypto: Arc<dyn CryptoProvider> = Arc::new(RingCryptoProvider);
    let runtime = EnterpriseRuntime::from_env_with(
        &sso,
        &|| Err(SsoDownReason::DiscoveryUnsupportedBuild),
        crypto,
        db,
        7,
        Some(&kms),
        Some(&siem),
    )
    .expect("the runtime builds from local material");
    assert!(runtime.sso_configured() && runtime.kms_configured() && runtime.siem_configured());
    assert_eq!(
        runtime.sso_down_reason(),
        None,
        "static keys need no discovery"
    );

    let hook = runtime
        .at_rest_seal_hook()
        .expect("a configured KMS always yields the hook production installs");
    let sealed = hook(PLAINTEXT).expect("sealed");
    assert_ne!(sealed, PLAINTEXT);
    assert!(!sealed.windows(PLAINTEXT.len()).any(|w| w == PLAINTEXT));
    assert_eq!(
        maos_secrets::open_at_rest(kms.port().as_ref(), &sealed).expect("opens with the local key"),
        PLAINTEXT
    );

    let forwarded = runtime
        .forward_audit_to_siem()
        .expect("the file sink takes the record");
    assert_eq!(forwarded.delivered, 1);
    let text = std::fs::read_to_string(&sink).expect("the sink file exists");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(lines[0].starts_with("<134>1 "), "RFC 5424 frame: {text}");
    assert!(
        lines[0].contains("|identity.asserted|"),
        "the CEF signature is the row kind: {text}"
    );
}

/// Default-build clause of AC3: with every online-adapter variable unset (a local key and a static
/// key set only), no adapter is started. Observables: the discovery wiring factory handed to the
/// real constructor is never called, and, after the production constructor `from_env` has also run
/// over the process environment (the boot path), no thread named `maos-sso*` (the discovery
/// refresher and fetch threads) exists on Linux. Plausible bugs: the wiring is built whether or not
/// an issuer is set; a refresher thread is spawned whenever the adapter is compiled in. Both are
/// plants of the plan's table. This holds in both build shapes; that nothing opens a socket is the
/// namespace witness's claim, not this test's.
#[test]
fn unset_adapter_variables_start_no_adapter() {
    let key = TestKey::generate();
    let world = tempfile::tempdir().expect("scratch dir");
    let mut env = EnvScope::enter(&[("MAOS_KMS_MASTER_KEY", "42".repeat(32))]);
    let kms = configure_kms_from_env(&maos_domain::outbound_declaration::Declarations::default())
        .expect("a valid local key selects")
        .expect("a KMS is configured");
    let touched = std::sync::atomic::AtomicBool::new(false);
    let sso = SsoEnv {
        jwks: Some(key.jwks()),
        issuers: Some(ISSUER.to_owned()),
        audience: Some(AUDIENCE.to_owned()),
        ..SsoEnv::default()
    };
    let crypto: Arc<dyn CryptoProvider> = Arc::new(RingCryptoProvider);
    let runtime = EnterpriseRuntime::from_env_with(
        &sso,
        &|| {
            touched.store(true, std::sync::atomic::Ordering::SeqCst);
            Err(SsoDownReason::DiscoveryUnsupportedBuild)
        },
        crypto,
        world.path().join("never-written.sqlite"),
        7,
        Some(&kms),
        None,
    )
    .expect("the runtime builds from local material");
    assert!(
        !touched.load(std::sync::atomic::Ordering::SeqCst),
        "the discovery wiring is never built for a static key set"
    );
    assert_eq!(runtime.sso_down_reason(), None);
    // The production constructor over the process environment: the boot path of the build under test.
    env.set_more(&[
        ("MAOS_SSO_JWKS", key.jwks()),
        ("MAOS_SSO_ISSUERS", ISSUER.to_owned()),
        ("MAOS_SSO_AUDIENCE", AUDIENCE.to_owned()),
    ]);
    let booted = EnterpriseRuntime::from_env(
        Arc::new(RingCryptoProvider) as Arc<dyn CryptoProvider>,
        world.path().join("never-written-boot.sqlite"),
        7,
        Some(&kms),
        None,
        &maos_domain::outbound_declaration::Declarations::default(),
    )
    .expect("the boot constructor builds from local material");
    assert!(booted.sso_configured());
    assert_eq!(booted.sso_down_reason(), None);
    #[cfg(target_os = "linux")]
    for entry in std::fs::read_dir("/proc/self/task").expect("list threads") {
        let comm = std::fs::read_to_string(entry.expect("thread entry").path().join("comm"))
            .unwrap_or_default();
        assert!(
            !comm.starts_with("maos-sso"),
            "a discovery thread exists with no issuer configured: {comm}"
        );
    }
}

// ── AC4: posture visibility ─────────────────────────────────────────────────

/// Plausible bug: the line is hard-coded and drifts from the build, or prints a variable's value.
#[test]
fn the_posture_line_lists_compiled_and_configured_adapters_and_never_a_value() {
    let none = online_adapters_line(|_| false);
    assert!(
        none.starts_with("maos: online adapters compiled: "),
        "{none}"
    );
    assert!(none.contains(COMPILED), "{none}");
    assert!(none.ends_with("configured: none"), "{none}");

    let asked = std::cell::RefCell::new(Vec::new());
    let some = online_adapters_line(|name| {
        asked.borrow_mut().push(name.to_owned());
        name == "MAOS_KMS_ENDPOINT"
    });
    assert!(some.ends_with("configured: kms-endpoint"), "{some}");
    assert!(
        asked
            .borrow()
            .iter()
            .any(|name| name == "MAOS_SSO_DISCOVERY_ISSUER"),
        "every adapter's variable is asked about: {:?}",
        asked.borrow()
    );
}

/// `--version` keeps `maos <version>` on line one and names the build's features on line two.
#[test]
fn version_names_the_compiled_features_of_this_build() {
    let world = tempfile::tempdir().expect("scratch home");
    let mut command = scrubbed_command(world.path());
    command.arg("--version");
    let output = run_bounded(command);
    assert!(output.status.success(), "{}", stderr_of(&output));
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some(format!("maos {}", env!("CARGO_PKG_VERSION")).as_str())
    );
    #[cfg(feature = "online-adapters")]
    let expected = "features: network,online-adapters,wasm-host";
    #[cfg(not(feature = "online-adapters"))]
    let expected = "features: network,wasm-host";
    assert_eq!(lines.next(), Some(expected), "{text}");
    assert_eq!(lines.next(), None, "{text}");
}

// ── AC3: the removability matrix ────────────────────────────────────────────

/// How a compiled-out adapter must answer in the profile without `online-adapters` (D-23-6-06 A).
#[cfg(not(feature = "online-adapters"))]
enum Ruled {
    /// The boot is refused, exit 78, with this code on stderr.
    BootRefused(&'static str),
    /// The subsystem is configured-down with this reason on stderr; issuance is denied.
    ConfiguredDown(&'static str),
}

/// One row per landed online adapter. A later adapter story adds its row here.
#[cfg(not(feature = "online-adapters"))]
struct Row {
    adapter: &'static str,
    /// The variables that point the adapter at `endpoint`; the endpoint is substituted.
    vars: &'static [(&'static str, &'static str)],
    ruled: Ruled,
    /// The posture line a refused or down boot must still print.
    line: &'static str,
}

#[cfg(not(feature = "online-adapters"))]
const MATRIX: &[Row] = &[
    Row {
        adapter: "kms-endpoint",
        vars: &[("MAOS_KMS_ENDPOINT", "{endpoint}")],
        ruled: Ruled::BootRefused("kms_endpoint_unsupported_build"),
        line: "compiled: none; configured: kms-endpoint",
    },
    Row {
        adapter: "oidc-discovery",
        vars: &[
            ("MAOS_SSO_DISCOVERY_ISSUER", "{endpoint}"),
            ("MAOS_SSO_ISSUERS", "{endpoint}"),
            ("MAOS_SSO_AUDIENCE", AUDIENCE),
        ],
        ruled: Ruled::ConfiguredDown("sso_discovery_needs_online_adapters"),
        line: "compiled: none; configured: oidc-discovery",
    },
];

/// A loopback listener that counts connections after the fact: a completed handshake waits in the
/// accept queue until it is read, so counting after the process exits is exact and needs no thread.
struct Fixture {
    listener: TcpListener,
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
        listener.set_nonblocking(true).expect("non-blocking");
        Self { listener }
    }

    fn endpoint(&self) -> String {
        format!("http://{}", self.listener.local_addr().expect("address"))
    }

    fn connections(&self) -> usize {
        let mut count = 0;
        while self.listener.accept().is_ok() {
            count += 1;
        }
        count
    }
}

/// Plausible bug: an adapter is compiled outside the umbrella (its feature leaks into `network`), so
/// the variable reaches a socket in the profile, or the refusal changes into a silent no-op. Each row
/// must show its ruled outcome and its posture line, and the fixture listener must see no
/// connection (meaningful for the KMS row; see the module comment for the discovery row).
#[cfg(not(feature = "online-adapters"))]
#[test]
fn every_online_adapter_is_absent_in_the_profile_and_dials_nothing() {
    for row in MATRIX {
        let fixture = Fixture::start();
        let endpoint = fixture.endpoint();
        let world = tempfile::tempdir().expect("scratch home");
        let vars: Vec<(String, String)> = row
            .vars
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.replace("{endpoint}", &endpoint)))
            .collect();
        let output = one_shot(world.path(), &vars);
        let stderr = stderr_of(&output);
        assert!(
            stderr.contains(row.line),
            "{}: the posture line names the configured adapter: {stderr}",
            row.adapter
        );
        match &row.ruled {
            Ruled::BootRefused(code) => {
                assert_eq!(output.status.code(), Some(78), "{}: {stderr}", row.adapter);
                assert!(stderr.contains(code), "{}: {stderr}", row.adapter);
            }
            Ruled::ConfiguredDown(reason) => {
                assert!(!output.status.success(), "{}: {stderr}", row.adapter);
                assert!(stderr.contains(reason), "{}: {stderr}", row.adapter);
                assert!(
                    identity_rows(world.path()).is_empty(),
                    "{}: a down SSO issues no identity row",
                    row.adapter
                );
            }
        }
        assert_eq!(
            fixture.connections(),
            0,
            "{}: the profile must not connect to the endpoint",
            row.adapter
        );
    }
}

/// The control of the matrix, default build only: the same fixture DOES see a connection when the
/// KMS adapter is compiled in and its endpoint is set, so a zero in the profile is not a listener
/// that never worked.
#[cfg(feature = "online-adapters")]
#[test]
fn control_the_fixture_listener_sees_the_default_build_kms_probe() {
    let fixture = Fixture::start();
    let world = tempfile::tempdir().expect("scratch home");
    let vars = vec![
        ("MAOS_KMS_ENDPOINT".to_owned(), fixture.endpoint()),
        // Plain http to a loopback fixture needs the operator's declaration (story 35.2).
        (
            "MAOS_OUTBOUND_PRIVATE".to_owned(),
            format!("kms={}", fixture.endpoint()),
        ),
        ("MAOS_SECRETS_BACKEND".to_owned(), "env".to_owned()),
    ];
    let output = one_shot(world.path(), &vars);
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains(
            "compiled: kms-endpoint, oidc-discovery, otel-collector, siem-endpoint, mcp-oauth; configured: kms-endpoint"
        ),
        "{stderr}"
    );
    assert!(
        fixture.connections() >= 1,
        "the default build probes the endpoint it was given: {stderr}"
    );
}
