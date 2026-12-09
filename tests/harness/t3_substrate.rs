#![allow(dead_code)]

//! Test-only T3 prerequisite. Local absence is named; declared CI capability
//! never becomes a green skip. Production Worker routing is not bypassed.

#[path = "ci.rs"]
mod ci;

pub fn require_t3(subject: &str) -> bool {
    if !cfg!(target_os = "linux") {
        eprintln!("SKIP: T3 {subject}: OCI Worker execution is Linux-only");
        return false;
    }
    // An empty or whitespace-only value is unset (Story 20-12 review).
    let configured = std::env::var("MAOS_T3_RUNTIME")
        .ok()
        .filter(|value| !value.trim().is_empty());
    if ci::skip_unless(
        &format!(
            "T3 {subject}: signed test substrate not provisioned; run \
             scripts/provision_t3_tests.py and source its t3.env"
        ),
        configured.is_some(),
    ) {
        return false;
    }
    assert!(
        matches!(configured.as_deref(), Some("podman" | "docker")),
        "declared-capable T3 {subject}: MAOS_T3_RUNTIME must select the provisioned runtime"
    );
    let anchor = maos_kernel_core::security::sandbox::t3::image_verify::read_trust_anchor_pub()
        .unwrap_or_else(|error| panic!("declared-capable T3 {subject}: {error}"));
    maos_kernel_core::security::sandbox::t3::image_lock::load_and_verify_lock(
        &anchor,
        &maos_kernel_core::security::crypto::RingCryptoProvider,
    )
    .and_then(|lock| lock.default_entry())
    .unwrap_or_else(|error| panic!("declared-capable T3 {subject}: {error}"));
    true
}

/// Keep auth/control state isolated while using the image store actually
/// provisioned by this CI run. Only the public storage configuration is linked.
pub fn isolated_runtime_home(home: &std::path::Path) -> &std::path::Path {
    #[cfg(target_os = "linux")]
    if std::env::var("MAOS_T3_RUNTIME").as_deref() == Ok("podman") {
        let lock =
            std::env::var_os("MAOS_T3_IMAGE_LOCK_PATH").expect("provisioned T3 image lock path");
        let source = std::path::PathBuf::from(lock)
            .with_file_name("storage.conf")
            .canonicalize()
            .expect("provisioned public Podman storage configuration");
        let directory = home.join(".config/containers");
        std::fs::create_dir_all(&directory).expect("isolated OCI configuration directory");
        let target = directory.join("storage.conf");
        match std::os::unix::fs::symlink(&source, &target) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                assert_eq!(
                    std::fs::read_link(&target).expect("existing fixture storage configuration"),
                    source,
                    "fixture HOME must reuse only this run's provisioned OCI store"
                );
            }
            Err(error) => panic!("isolate provisioned OCI storage: {error}"),
        }
    }
    home
}

/// Process-wide `(fixture home, claimed pool root)` pairs: commands for one
/// home in this test process reuse its pool (audit, purge); distinct homes
/// never share one.
#[cfg(target_os = "linux")]
static CLAIMED_POOLS: std::sync::Mutex<Vec<(std::path::PathBuf, std::path::PathBuf)>> =
    std::sync::Mutex::new(Vec::new());

const QUOTA_POOLS_ENV: &str = "MAOS_TEST_QUOTA_POOLS";
const WORKSPACES_ROOT_ENV: &str = "MAOS_WORKER_WORKSPACES_ROOT";
const WORKSPACE_LIMIT_ENV: &str = "MAOS_WORKER_WORKSPACE_LIMIT_BYTES";
const WORKSPACE_LIMIT_BYTES: &str = "1048576";

/// The quota pool root (`$MAOS_TEST_QUOTA_POOLS/pools/<pool>`) reserved for
/// `home`, claiming one on first use. `None` only when signed T3 is not
/// declared (`MAOS_T3_RUNTIME` empty or unset): the local, unprovisioned
/// context. A declared T3 with no available pool panics with setup steps.
///
/// A claim is an atomic `create_new` of `$MAOS_TEST_QUOTA_POOLS/claims/<pool>`.
/// An existing claim, whoever made it, makes that pool unavailable; claims are
/// never reclaimed or removed here, so a reservation lasts the whole job.
pub fn workspace_pool(home: &std::path::Path) -> Option<std::path::PathBuf> {
    workspace_pool_for(home, 1)
}

fn workspace_pool_for(home: &std::path::Path, minimum_slots: usize) -> Option<std::path::PathBuf> {
    let declared = std::env::var("MAOS_T3_RUNTIME")
        .ok()
        .is_some_and(|value| !value.trim().is_empty());
    if !declared || !cfg!(target_os = "linux") {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        let mut claimed = CLAIMED_POOLS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, pool)) = claimed.iter().find(|(owner, _)| owner == home) {
            assert!(
                minimum_slots <= 8 || pool.file_name().is_some_and(|name| name == "dense"),
                "fixture {} already claimed a pool too small for {minimum_slots} slots",
                home.display(),
            );
            return Some(pool.clone());
        }
        let pool = claim_pool(home, minimum_slots);
        claimed.push((home.to_path_buf(), pool.clone()));
        Some(pool)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (home, minimum_slots);
        None
    }
}

#[cfg(target_os = "linux")]
fn setup_failure(home: &std::path::Path, problem: &str) -> ! {
    panic!(
        "declared-capable T3 quota pool for {}: {problem}. Provision the XFS quota \
         fixture so that ${QUOTA_POOLS_ENV} is an absolute directory holding \
         pools/<pool>/ (each with quota-inventory and slots/) and a writable claims/ \
         directory, export it to the test run, and provide at least one unclaimed pool \
         for every fixture home this job runs",
        home.display()
    )
}

#[cfg(target_os = "linux")]
fn claim_pool(home: &std::path::Path, minimum_slots: usize) -> std::path::PathBuf {
    use std::io::Write as _;
    let base = std::env::var_os(QUOTA_POOLS_ENV)
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| setup_failure(home, &format!("{QUOTA_POOLS_ENV} is not set")));
    if !base.is_absolute() {
        setup_failure(home, &format!("{QUOTA_POOLS_ENV} is not absolute"));
    }
    let claims = base.join("claims");
    if let Err(error) = std::fs::create_dir_all(&claims) {
        setup_failure(
            home,
            &format!("claims directory {} is unusable: {error}", claims.display()),
        );
    }
    assert!(
        (1..=64).contains(&minimum_slots),
        "fixture {} requests {minimum_slots} quota slots; at most 64 are provisioned",
        home.display(),
    );
    let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(base.join("pools"))
        .unwrap_or_else(|error| {
            setup_failure(
                home,
                &format!("cannot list {}/pools: {error}", base.display()),
            )
        })
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.file_name())
        .filter(|name| (name == "dense") == (minimum_slots > 8))
        .collect();
    names.sort();
    for name in names {
        let claim = claims.join(&name);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&claim);
        // Any failure (taken, unwritable) leaves this pool unavailable.
        let Ok(mut file) = file else { continue };
        let _ = writeln!(file, "pid={} home={}", std::process::id(), home.display());
        return base.join("pools").join(name);
    }
    setup_failure(
        home,
        &format!("no unclaimed pool remains under {}/pools", base.display()),
    )
}

/// Point a Worker command at the quota pool reserved for `home`. The values go
/// to `command` only (no process env mutation); a caller's explicit override
/// for a refusal test must be set after this call. Without declared T3 this is
/// a no-op.
pub fn configure_workspace(command: &mut std::process::Command, home: &std::path::Path) {
    configure_workspace_with_slots(command, home, 1);
}

pub fn configure_workspace_with_slots(
    command: &mut std::process::Command,
    home: &std::path::Path,
    minimum_slots: usize,
) {
    if let Some(pool) = workspace_pool_for(home, minimum_slots) {
        command
            .env(WORKSPACES_ROOT_ENV, pool)
            .env(WORKSPACE_LIMIT_ENV, WORKSPACE_LIMIT_BYTES);
    }
}
