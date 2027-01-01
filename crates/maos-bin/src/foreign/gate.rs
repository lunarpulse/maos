//! The foreign half of the launch gate (Story 38.2): what a `container` or ACP package declares, judged against the
//! operator's grants and the signed image lock, and carried to the launch as one [`ForeignLaunchArtifact`].
//!
//! Nothing here starts, creates or writes anything. The launch consumes the artifact and reads no manifest, lock or
//! pin again.
// maos-control: foreign_admission
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use maos_domain::host_grant::EgressDestination;
use maos_domain::outbound_declaration::{Declarations, Endpoint, OutboundClass, Scheme};
use maos_domain::ports::crypto::CryptoProvider;
use maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation;
use maos_kernel_core::security::sandbox::t3::runtime_detect::ContainerRuntime;
use sha2::{Digest, Sha256};

use super::config::{resolve_root, ForeignGrants};
use crate::budget_gate::{BudgetGate, Standing};

/// The shim this Host mounts into a foreign container, built statically by the build script. Empty when the Host was
/// built where it cannot be.
pub const SHIM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/maos-foreign-shim"));

pub const CODE_AGENTS_OFF: &str = "foreign_agents_off";
pub const CODE_MANIFEST: &str = "foreign_manifest";
pub const CODE_LOCK_UNVERIFIED: &str = "image_lock_unverified";
pub const CODE_PIN_UNLISTED: &str = "image_pin_unlisted";
pub const CODE_RUNTIME: &str = "foreign_runtime_unavailable";
pub const CODE_IMAGE_UNSTAGED: &str = "image_unstaged";
pub const CODE_IMAGE_DIGEST: &str = "image_digest_mismatch";
pub const CODE_IMAGE_ARCH: &str = "image_architecture";
pub const CODE_IMAGE_VOLUME: &str = "image_declares_volume";
pub const CODE_IMAGE_HEALTHCHECK: &str = "image_declares_healthcheck";
pub const CODE_EGRESS_LOOPBACK: &str = "egress_loopback_undeclared";
pub const CODE_ROOT_UNKNOWN: &str = "fs_root_unknown";
pub const CODE_ROOT_PROTECTED: &str = "fs_root_protected";
pub const CODE_ROOT_READ_ONLY: &str = "fs_root_read_only";
pub const CODE_TOOL_UNPRICED: &str = "tool_unpriced";
pub const CODE_SHIM: &str = "foreign_shim_absent";

/// What the gate needs beyond what every package needs. A Host whose `foreign_agents` switch is off has none.
pub struct ForeignDeps<'a> {
    pub grants: &'a ForeignGrants,
    /// The paths a granted root may not reach, judged again here: a link may have moved since configuration load.
    pub protected: Vec<PathBuf>,
    pub declarations: &'a Declarations,
    /// The container runtime, when the Host has one.
    pub runtime: Option<ContainerRuntime>,
    /// The signed image lock and the key that signs it, when the Host names them.
    pub lock: Option<PathBuf>,
    pub anchor: Option<[u8; 32]>,
    /// The Host-supplied shim.
    pub shim: &'static [u8],
}

impl<'a> ForeignDeps<'a> {
    /// The running Host's, or `None` when `foreign_agents` is not `true`.
    #[must_use]
    pub fn of_host(grants: &'a ForeignGrants, declarations: &'a Declarations) -> Option<Self> {
        use maos_kernel_core::security::sandbox::t3::{image_verify, runtime_detect};
        std::env::var(super::config::AGENTS_ENV)
            .is_ok_and(|value| value == "true")
            .then(|| Self {
                grants,
                protected: super::config::host_protected_roots(),
                declarations,
                runtime: runtime_detect::detect_container_runtime().ok(),
                lock: std::env::var_os("MAOS_T3_IMAGE_LOCK_PATH").map(PathBuf::from),
                anchor: image_verify::read_trust_anchor_pub().ok(),
                shim: SHIM,
            })
    }
}

/// The two foreign package forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForeignForm {
    /// `[class].forms = ["container"]`: ADR-032 frames over the child's stdio.
    Container,
    /// `[cli_wrapper].protocol = "acp"`: the Agent Client Protocol over the child's stdio.
    AcpWorker,
}

/// Which foreign form `root` declares, if any. A malformed declaration of a form is still that form: it is refused
/// by the foreign gate, never read as something else.
#[must_use]
pub fn declared_form(root: &toml::Value) -> Option<ForeignForm> {
    let container = root
        .get("class")
        .and_then(|class| class.get("forms"))
        .and_then(toml::Value::as_array)
        .is_some_and(|forms| forms.iter().any(|form| form.as_str() == Some("container")));
    if container {
        return Some(ForeignForm::Container);
    }
    root.get("cli_wrapper")
        .is_some_and(|wrapper| wrapper.get("protocol").is_some() || wrapper.get("acp").is_some())
        .then_some(ForeignForm::AcpWorker)
}

/// One refusal: its stable code and a detail that names no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignRefusal {
    pub code: &'static str,
    pub detail: String,
}

pub(super) fn refuse(code: &'static str, detail: impl Into<String>) -> ForeignRefusal {
    ForeignRefusal {
        code,
        detail: detail.into(),
    }
}

/// A foreign manifest's own words, before anything on the Host is consulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub form: ForeignForm,
    pub spirit_id: String,
    pub version: String,
    pub image_pin: String,
    pub executable: String,
    pub argv: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub egress: Vec<EgressDestination>,
    pub read_roots: Vec<String>,
    pub write_roots: Vec<String>,
    pub tools: Vec<String>,
    pub models: Vec<String>,
    /// `[budget] time_cap_seconds`, else 30 s.
    pub turn_budget: Duration,
}

/// # Errors
/// [`CODE_MANIFEST`] naming the field.
pub fn declare(root: &toml::Value, form: ForeignForm) -> Result<Declared, ForeignRefusal> {
    let bad = |detail: String| refuse(CODE_MANIFEST, detail);
    closed_sections(root, form)?;
    let turn_budget = turn_budget(root)?;
    crate::admission::caps_required_or_empty(root).map_err(|error| bad(error.to_string()))?;
    match form {
        ForeignForm::Container => declare_container(root),
        ForeignForm::AcpWorker => declare_acp(root),
    }
    .and_then(|mut declared| {
        let schema = match form {
            ForeignForm::Container => declared_schema(root),
            // A schema-3 wrapper is the schema that introduced the model tables' meaning for a Worker.
            ForeignForm::AcpWorker => maos_manifest::CONTAINER_SINCE_SCHEMA,
        };
        let capabilities = maos_manifest::ModelCapabilities::of(root, schema)
            .map_err(|error| bad(error.to_string()))?;
        declared.tools = capabilities.tool_call.map(|t| t.tools).unwrap_or_default();
        declared.turn_budget = turn_budget;
        declared.models = capabilities.inference.map(|i| i.models).unwrap_or_default();
        Ok(declared)
    })
}

/// The sections a foreign manifest may carry. Any other one would be silently ignored by a Host that mediates a
/// foreign agent only at its edges, so it is refused (`contract.yaml` `manifest.unsupported`).
fn closed_sections(root: &toml::Value, form: ForeignForm) -> Result<(), ForeignRefusal> {
    let own: &[&str] = match form {
        ForeignForm::Container => &["class", "container"],
        ForeignForm::AcpWorker => &["cli_wrapper"],
    };
    const SHARED: [&str; 7] = [
        "author",
        "budget",
        "capabilities",
        "output_shape",
        "posture",
        "resources",
        "sandbox",
    ];
    let unknown = root
        .as_table()
        .into_iter()
        .flat_map(|table| table.keys())
        .find(|key| !own.contains(&key.as_str()) && !SHARED.contains(&key.as_str()));
    match unknown {
        Some(key) => Err(refuse(
            CODE_MANIFEST,
            format!("[{key}] is not supported for a foreign agent"),
        )),
        None => Ok(()),
    }
}

fn declared_schema(root: &toml::Value) -> u32 {
    root.get("class")
        .and_then(|class| class.get("manifest_schema_version"))
        .and_then(toml::Value::as_integer)
        .and_then(|schema| u32::try_from(schema).ok())
        .unwrap_or(0)
}

fn require_t3(root: &toml::Value) -> Result<(), ForeignRefusal> {
    let tier = root
        .get("sandbox")
        .and_then(|sandbox| sandbox.get("tier"))
        .and_then(toml::Value::as_str);
    if tier == Some("T3") {
        Ok(())
    } else {
        Err(refuse(
            CODE_MANIFEST,
            "sandbox.tier: a foreign agent runs under T3",
        ))
    }
}

fn declare_container(root: &toml::Value) -> Result<Declared, ForeignRefusal> {
    let bad = |detail: String| refuse(CODE_MANIFEST, detail);
    let class = crate::admission::class_identity(root).map_err(|error| bad(error.to_string()))?;
    let section = maos_manifest::ContainerSection::of(root, &class.forms)
        .map_err(|error| bad(error.to_string()))?
        .ok_or_else(|| bad("[container] is required with forms = [\"container\"]".into()))?;
    require_t3(root)?;
    Ok(Declared {
        form: ForeignForm::Container,
        spirit_id: class.name,
        version: class.version,
        image_pin: section.image_pin,
        executable: section.executable,
        argv: section.argv,
        env: section.env,
        egress: section.egress,
        read_roots: Vec::new(),
        write_roots: Vec::new(),
        tools: Vec::new(),
        models: Vec::new(),
        turn_budget: DEFAULT_TURN,
    })
}

fn declare_acp(root: &toml::Value) -> Result<Declared, ForeignRefusal> {
    use maos_kernel_core::security::manifest::CliWrapperConfig;
    let bad = |detail: String| refuse(CODE_MANIFEST, detail);
    let mut section = root
        .get("cli_wrapper")
        .cloned()
        .ok_or_else(|| bad("[cli_wrapper] is absent".into()))?;
    let schema = CliWrapperConfig::take_schema_version(&mut section)
        .map_err(|error| bad(error.to_string()))?;
    let (spirit_id, version) = CliWrapperConfig::take_worker_identity(&mut section, schema)
        .map_err(|error| bad(error.to_string()))?
        .ok_or_else(|| bad("cli_wrapper.class_name is required".into()))?;
    let acp = maos_manifest::AcpSection::take(&mut section, schema)
        .map_err(|error| bad(error.to_string()))?
        .ok_or_else(|| bad("cli_wrapper.protocol = \"acp\" is required".into()))?;
    require_t3(root)?;
    let text = toml::to_string(&section).map_err(|error| bad(error.to_string()))?;
    let wrapper = CliWrapperConfig::from_toml_str(&text).map_err(|error| bad(error.to_string()))?;
    Ok(Declared {
        form: ForeignForm::AcpWorker,
        spirit_id,
        version,
        image_pin: acp.image_pin,
        executable: wrapper.command,
        argv: wrapper.argv_prefix,
        env: acp.env,
        egress: wrapper.egress,
        read_roots: acp.fs.read_roots,
        write_roots: acp.fs.write_roots,
        tools: Vec::new(),
        models: Vec::new(),
        turn_budget: DEFAULT_TURN,
    })
}

/// One root the run may use, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantedRoot {
    pub name: String,
    pub path: PathBuf,
    pub write: bool,
}

/// Everything the launch of one foreign run needs, verified once.
#[derive(Debug, Clone)]
pub struct ForeignLaunchArtifact {
    pub form: ForeignForm,
    pub spirit_id: String,
    pub version: String,
    /// The verified publisher key and the digest of the signed manifest.
    pub publisher: [u8; 32],
    pub manifest_sha256: [u8; 32],
    pub image_pin: String,
    /// The verified lock entry the spawn takes.
    pub image: VerifiedImageAttestation,
    pub image_sha256: [u8; 32],
    /// `repository@sha256:…`.
    pub image_reference: String,
    pub executable: String,
    pub argv: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub egress: Vec<EgressDestination>,
    pub fs_roots: Vec<GrantedRoot>,
    pub tools: Vec<String>,
    pub models: Vec<String>,
    /// The shim to mount and the digest the mounted file must have.
    pub shim: &'static [u8],
    pub shim_sha256: [u8; 32],
    pub budget: Standing,
    /// How long one task's turn may take: the manifest's `[budget] time_cap_seconds`, else 30 s.
    pub turn_budget: Duration,
}

/// The turn of a manifest that names no budget.
const DEFAULT_TURN: Duration = Duration::from_secs(30);

/// `[budget]` of a foreign manifest: how long a task's turn may take, and nothing else. Every other word of the section
/// speaks of a context window the Host does not see.
fn turn_budget(root: &toml::Value) -> Result<Duration, ForeignRefusal> {
    let Some(budget) = root.get("budget") else {
        return Ok(DEFAULT_TURN);
    };
    let only = budget
        .as_table()
        .filter(|table| table.len() == 1)
        .and_then(|table| table.get("time_cap_seconds")?.as_integer())
        .and_then(|seconds| u64::try_from(seconds).ok())
        .filter(|seconds| (1..=86_400).contains(seconds));
    only.map(Duration::from_secs).ok_or_else(|| {
        refuse(
            CODE_MANIFEST,
            "[budget] of a foreign agent takes time_cap_seconds alone, from 1 to 86400",
        )
    })
}

/// Judge `declared` against this Host, in the contract's order: image, capabilities, roots, tools, egress, shim.
///
/// # Errors
/// The first refusal.
pub fn admit(
    declared: Declared,
    manifest_toml: &str,
    publisher: [u8; 32],
    deps: &ForeignDeps<'_>,
    budget: &BudgetGate,
    crypto: &dyn CryptoProvider,
) -> Result<ForeignLaunchArtifact, ForeignRefusal> {
    let image = locked_image(&declared.image_pin, deps, crypto)?;
    let runtime = deps
        .runtime
        .as_ref()
        .ok_or_else(|| refuse(CODE_RUNTIME, "no container runtime is available"))?;
    check_staged_image(runtime, &image)?;
    check_image_config(runtime, &image.reference)?;
    let fs_roots = granted_roots(&declared, deps)?;
    for tool in &declared.tools {
        if !deps.grants.is_free_tool(tool) {
            return Err(refuse(
                CODE_TOOL_UNPRICED,
                format!("tool {tool:?} is not classified cost = \"free\" in [host.foreign_tools]"),
            ));
        }
    }
    check_egress(&declared.egress, deps.declarations)?;
    let shim_sha256 = shim_digest(deps.shim)?;
    Ok(ForeignLaunchArtifact {
        budget: budget.standing(&declared.spirit_id),
        turn_budget: declared.turn_budget,
        form: declared.form,
        spirit_id: declared.spirit_id,
        version: declared.version,
        publisher,
        manifest_sha256: Sha256::digest(manifest_toml.as_bytes()).into(),
        image_pin: declared.image_pin,
        image: image.attestation,
        image_sha256: image.sha256,
        image_reference: image.reference,
        executable: declared.executable,
        argv: declared.argv,
        env: declared.env,
        egress: declared.egress,
        fs_roots,
        tools: declared.tools,
        models: declared.models,
        shim: deps.shim,
        shim_sha256,
    })
}

struct LockedImage {
    attestation: VerifiedImageAttestation,
    sha256: [u8; 32],
    pin_uri: String,
    reference: String,
}

/// The entry `pin` names in the signed lock. Never the default entry.
fn locked_image(
    pin: &str,
    deps: &ForeignDeps<'_>,
    crypto: &dyn CryptoProvider,
) -> Result<LockedImage, ForeignRefusal> {
    use maos_kernel_core::security::sandbox::t3::image_verify;
    let unverified = |detail: String| refuse(CODE_LOCK_UNVERIFIED, detail);
    let path = deps
        .lock
        .as_ref()
        .ok_or_else(|| unverified("MAOS_T3_IMAGE_LOCK_PATH names no signed image lock".into()))?;
    let anchor = deps.anchor.ok_or_else(|| {
        unverified("MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX holds no trust anchor".into())
    })?;
    // The file is read once. What verifies, what is launched and the digest named for it all come from these bytes.
    let bytes = std::fs::read(path).map_err(|error| unverified(error.kind().to_string()))?;
    let lock = verified_lock(&bytes, &anchor, crypto).map_err(unverified)?;
    let attestation = lock
        .resolve_pin(pin)
        .map_err(|_| refuse(CODE_PIN_UNLISTED, format!("the lock lists no {pin:?}")))?;
    // The verified selection exposes no digest, so these bytes are parsed and their signatures checked again: the
    // digest used here is always a signed one.
    let entries: Vec<maos_domain::sandbox::T3ImageAttestation> =
        serde_json::from_slice(&bytes).map_err(|error| unverified(error.to_string()))?;
    for attestation in &entries {
        image_verify::verify_image_attestation(attestation, &anchor, crypto)
            .map_err(|error| unverified(error.to_string()))?;
    }
    let entry = entries
        .iter()
        .flat_map(|attestation| &attestation.entries)
        .find(|entry| entry.image_uri == pin)
        .ok_or_else(|| refuse(CODE_PIN_UNLISTED, format!("the lock lists no {pin:?}")))?;
    let repository = image_verify::normalize_repository(&entry.image_uri)
        .map_err(|error| unverified(error.to_string()))?;
    Ok(LockedImage {
        sha256: entry.image_sha256,
        pin_uri: entry.image_uri.clone(),
        reference: format!("{repository}@sha256:{}", hex::encode(entry.image_sha256)),
        attestation,
    })
}

/// Verify the lock in `bytes`. The verifier takes a file: it gets one in memory that holds just these bytes.
#[cfg(target_os = "linux")]
fn verified_lock(
    bytes: &[u8],
    anchor: &[u8; 32],
    crypto: &dyn CryptoProvider,
) -> Result<maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageLock, String> {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let held = rustix::fs::memfd_create("maos-image-lock", rustix::fs::MemfdFlags::CLOEXEC)
        .map_err(|error| error.to_string())?;
    let mut held = std::fs::File::from(held);
    held.write_all(bytes).map_err(|error| error.to_string())?;
    let path = PathBuf::from(format!("/proc/self/fd/{}", held.as_raw_fd()));
    maos_kernel_core::security::sandbox::t3::image_lock::load_and_verify_lock_at(
        &path, anchor, crypto,
    )
    .map_err(|error| error.to_string())
}

#[cfg(not(target_os = "linux"))]
fn verified_lock(
    _: &[u8],
    _: &[u8; 32],
    _: &dyn CryptoProvider,
) -> Result<maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageLock, String> {
    Err("foreign agents run on Linux only".into())
}

/// A rootless runtime holds the pinned digest, built for this architecture.
#[cfg(target_os = "linux")]
fn check_staged_image(
    runtime: &ContainerRuntime,
    image: &LockedImage,
) -> Result<(), ForeignRefusal> {
    use maos_kernel_core::security::sandbox::t3::image_verify::inspect_image_sha;
    let rootless = run(
        runtime,
        &["info", "--format", "{{.Host.Security.Rootless}}"],
    )
    .is_some_and(|out| out.trim() == "true");
    if !rootless {
        return Err(refuse(
            CODE_RUNTIME,
            "the container runtime is not rootless",
        ));
    }
    let staged = inspect_image_sha(runtime, &image.pin_uri)
        .map_err(|error| refuse(CODE_IMAGE_UNSTAGED, error.to_string()))?;
    if staged != image.sha256 {
        return Err(refuse(
            CODE_IMAGE_DIGEST,
            format!(
                "the staged image of {:?} is not the locked digest",
                image.pin_uri
            ),
        ));
    }
    let architecture = run(
        runtime,
        &[
            "image",
            "inspect",
            "--format",
            "{{.Architecture}}",
            &image.reference,
        ],
    )
    .ok_or_else(|| refuse(CODE_IMAGE_UNSTAGED, "the pinned digest is not staged"))?;
    let host = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    if architecture.trim() != host {
        return Err(refuse(
            CODE_IMAGE_ARCH,
            format!("the image is {}, this Host is {host}", architecture.trim()),
        ));
    }
    Ok(())
}

/// The image declares no volume and no health check. Judged at admission and again just before create: T3's argv
/// overrides neither.
///
/// # Errors
/// [`CODE_IMAGE_VOLUME`], [`CODE_IMAGE_HEALTHCHECK`], or why the configuration could not be read.
#[cfg(target_os = "linux")]
pub fn check_image_config(
    runtime: &ContainerRuntime,
    reference: &str,
) -> Result<(), ForeignRefusal> {
    let text = run(
        runtime,
        &[
            "image",
            "inspect",
            "--format",
            "{{json .Config}}",
            reference,
        ],
    )
    .ok_or_else(|| refuse(CODE_IMAGE_UNSTAGED, "the pinned digest is not staged"))?;
    let config: serde_json::Value = serde_json::from_str(text.trim())
        .map_err(|_| refuse(CODE_RUNTIME, "the image configuration is not JSON"))?;
    let config = match config {
        serde_json::Value::Object(map) => map,
        serde_json::Value::Null => serde_json::Map::new(),
        _ => {
            return Err(refuse(
                CODE_RUNTIME,
                "the image configuration is not a table",
            ))
        }
    };
    let declares = |key: &str| config.get(key).is_some_and(|value| !value.is_null());
    if declares("Volumes") {
        return Err(refuse(CODE_IMAGE_VOLUME, "the image declares a volume"));
    }
    // Podman reports an image's HEALTHCHECK beside `Config`, not inside it (the OCI image configuration has no such
    // field), so the whole inspect document is read too.
    let whole = run(
        runtime,
        &["image", "inspect", "--format", "{{json .}}", reference],
    )
    .ok_or_else(|| refuse(CODE_RUNTIME, "the image could not be inspected"))?;
    let whole: serde_json::Map<String, serde_json::Value> = serde_json::from_str(whole.trim())
        .map_err(|_| refuse(CODE_RUNTIME, "the image inspection is not a JSON object"))?;
    let beside = whole
        .iter()
        .any(|(key, value)| key.eq_ignore_ascii_case("healthcheck") && !value.is_null());
    if declares("Healthcheck") || beside {
        return Err(refuse(
            CODE_IMAGE_HEALTHCHECK,
            "the image declares a health check",
        ));
    }
    Ok(())
}

/// The stdout of one bounded runtime call that exited 0.
#[cfg(target_os = "linux")]
fn run(runtime: &ContainerRuntime, args: &[&str]) -> Option<String> {
    use maos_kernel_core::security::sandbox::t3::spawn::{
        invoke_bounded, Invocation, CLIENT_DEADLINE,
    };
    match invoke_bounded(
        &runtime.path,
        args,
        &[],
        std::time::Instant::now() + CLIENT_DEADLINE,
    ) {
        Invocation::Exited {
            status,
            stdout,
            stdout_complete: true,
            ..
        } if status.success() => String::from_utf8(stdout).ok(),
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn check_staged_image(_: &ContainerRuntime, _: &LockedImage) -> Result<(), ForeignRefusal> {
    Err(refuse(CODE_RUNTIME, "foreign agents run on Linux only"))
}

/// Foreign agents run on Linux only.
///
/// # Errors
/// Always [`CODE_RUNTIME`].
#[cfg(not(target_os = "linux"))]
pub fn check_image_config(_: &ContainerRuntime, _: &str) -> Result<(), ForeignRefusal> {
    Err(refuse(CODE_RUNTIME, "foreign agents run on Linux only"))
}

fn granted_roots(
    declared: &Declared,
    deps: &ForeignDeps<'_>,
) -> Result<Vec<GrantedRoot>, ForeignRefusal> {
    let mut granted: BTreeMap<&str, GrantedRoot> = BTreeMap::new();
    let named = declared
        .read_roots
        .iter()
        .map(|name| (name, false))
        .chain(declared.write_roots.iter().map(|name| (name, true)));
    for (name, write) in named {
        let root = deps.grants.root(name).ok_or_else(|| {
            refuse(
                CODE_ROOT_UNKNOWN,
                format!("[host.foreign_fs_roots] maps no {name:?}"),
            )
        })?;
        if write && !root.writable {
            return Err(refuse(
                CODE_ROOT_READ_ONLY,
                format!("root {name:?} is mapped read-only and the manifest writes it"),
            ));
        }
        let protected: Vec<PathBuf> = deps
            .protected
            .iter()
            .chain(deps.grants.protected())
            .cloned()
            .collect();
        let path = resolve_root(&root.path, &protected)
            .map_err(|why| refuse(CODE_ROOT_PROTECTED, format!("root {name:?}: {why}")))?;
        if path != root.path {
            return Err(refuse(
                CODE_ROOT_PROTECTED,
                format!("root {name:?} no longer names the directory the operator granted"),
            ));
        }
        granted.insert(
            name,
            GrantedRoot {
                name: name.clone(),
                path,
                write,
            },
        );
    }
    Ok(granted.into_values().collect())
}

/// Whether `host` names this machine: a loopback or unspecified address in any spelling a URL parser accepts
/// (IPv4-mapped included), a `localhost` name, or a host that does not parse at all.
fn is_this_machine(host: &str) -> bool {
    // The domain's canonical spelling: `127.1` is `127.0.0.1`, a name is lower case.
    let Some(endpoint) = Endpoint::of_host_port(Scheme::Http, host, 1) else {
        return true;
    };
    let name = endpoint
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    match name.parse::<IpAddr>() {
        Ok(ip) => {
            let ip = ip.to_canonical();
            ip.is_loopback() || ip.is_unspecified()
        }
        Err(_) => name == "localhost" || name.ends_with(".localhost"),
    }
}

/// A loopback destination is the Host's own machine: it needs the operator's `outbound_private` declaration.
fn check_egress(
    egress: &[EgressDestination],
    declarations: &Declarations,
) -> Result<(), ForeignRefusal> {
    for destination in egress {
        let loopback = is_this_machine(&destination.host);
        let declared = || {
            [Scheme::Http, Scheme::Https].into_iter().any(|scheme| {
                Endpoint::of_host_port(scheme, &destination.host, destination.port).is_some_and(
                    |endpoint| declarations.declares(OutboundClass::WorkerEgress, &endpoint),
                )
            })
        };
        if loopback && !declared() {
            return Err(refuse(
                CODE_EGRESS_LOOPBACK,
                format!("{destination} is loopback and outbound_private declares no worker_egress for it"),
            ));
        }
    }
    Ok(())
}

/// The digest of the shim the launch mounts.
fn shim_digest(shim: &[u8]) -> Result<[u8; 32], ForeignRefusal> {
    if shim.is_empty() {
        return Err(refuse(
            CODE_SHIM,
            "this Host was built without the foreign shim (it needs a static libc on Linux)",
        ));
    }
    Ok(Sha256::digest(shim).into())
}
