use maos_domain::{
    invariants::i9::SandboxTier,
    ports::crypto::CryptoProvider,
    sandbox::{ContainerRuntimeKind, ImageAttestationId, T3ImageAttestation, T3ImageEntry},
};
use maos_kernel_core::security::{
    crypto::RingCryptoProvider,
    sandbox::{
        t3::{
            argv::build_runtime_argv,
            image_lock::{load_and_verify_lock_at, VerifiedImageAttestation},
            runtime_detect::ContainerRuntime,
        },
        SandboxSpec,
    },
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The pure builder only needs a path; it never inspects the directory.
fn state_dir() -> (TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state");
    (temp, path)
}

fn verified_image() -> VerifiedImageAttestation {
    // Public deterministic test seed, following security::crypto's convention.
    let seed = [0u8; 32];
    let keypair = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let public: [u8; 32] = keypair.public_key().as_ref().try_into().unwrap();
    let entries =
        vec![T3ImageEntry::new("registry.example/maos", [0x11; 32], "unit image", true).unwrap()];
    let signature = RingCryptoProvider
        .sign_capability_token(&seed, &serde_json::to_vec(&entries).unwrap())
        .unwrap();
    let attestation = T3ImageAttestation::new(
        ImageAttestationId([1; 32]),
        1,
        1,
        entries,
        signature.try_into().unwrap(),
        public,
    )
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let lock = directory.path().join("t3-image.lock");
    std::fs::write(&lock, serde_json::to_vec(&vec![attestation]).unwrap()).unwrap();
    load_and_verify_lock_at(&lock, &public, &RingCryptoProvider)
        .unwrap()
        .default_entry()
        .unwrap()
}

fn argv(env: &[(String, String)]) -> Result<Vec<String>, maos_domain::sandbox::T3Error> {
    resource_argv(env, &SandboxSpec::new_for_test(SandboxTier::T3))
}

fn resource_argv(
    env: &[(String, String)],
    spec: &SandboxSpec,
) -> Result<Vec<String>, maos_domain::sandbox::T3Error> {
    let (_temp, directory) = state_dir();
    runtime_argv(env, spec, &directory, None)
}

fn runtime_argv(
    env: &[(String, String)],
    spec: &SandboxSpec,
    state: &Path,
    workspace: Option<&Path>,
) -> Result<Vec<String>, maos_domain::sandbox::T3Error> {
    let runtime = ContainerRuntime {
        kind: ContainerRuntimeKind::Podman,
        path: "/usr/bin/podman".into(),
        version: "unit".into(),
    };
    build_runtime_argv(
        &runtime,
        &verified_image(),
        spec,
        Path::new("/fixture"),
        &[],
        "worker",
        1,
        "worker-unit",
        state,
        Some(Path::new("/run/egress.sock")),
        workspace,
        env,
    )
}

/// Story 25.3 — every create shape pulls nothing: exactly one `--pull=never`
/// sits between `create` and the digest-qualified image, with no competing
/// pull policy, for each runtime kind, resource, workspace and env variant.
#[test]
fn every_create_shape_carries_exactly_one_never_pull_policy() {
    let (_temp, state) = state_dir();
    let mut capped = SandboxSpec::new_for_test(SandboxTier::T3);
    capped.resolved_caps.fd_max = Some(31);
    let plain = SandboxSpec::new_for_test(SandboxTier::T3);
    let env = [("SCOPED_TEST_VALUE".to_string(), "value".to_string())];
    let workspace = Path::new("/data/maos/workspaces/maos-worker-1");
    for kind in [ContainerRuntimeKind::Podman, ContainerRuntimeKind::Docker] {
        for (spec, workspace, env) in [
            (&plain, None, &env[..0]),
            (&capped, None, &env[..0]),
            (&plain, Some(workspace), &env[..]),
            (&capped, Some(workspace), &env[..]),
        ] {
            let runtime = ContainerRuntime {
                kind,
                path: "/usr/bin/runtime".into(),
                version: "unit".into(),
            };
            let args = build_runtime_argv(
                &runtime,
                &verified_image(),
                spec,
                Path::new("/fixture"),
                &[],
                "worker",
                1,
                "worker-unit",
                &state,
                Some(Path::new("/run/egress.sock")),
                workspace,
                env,
            )
            .unwrap();
            let create = args.iter().position(|a| a == "create").expect("create");
            let image = args
                .iter()
                .position(|a| a.contains("@sha256:"))
                .expect("digest operand");
            let policies: Vec<_> = args[create..image]
                .iter()
                .filter(|a| a.starts_with("--pull"))
                .collect();
            assert_eq!(policies, ["--pull=never"], "{args:?}");
        }
    }
}

/// Story 19-3 AC2.1 (D-19-3-01 A) — a Worker workspace is a read-write,
/// `:U`-chowned bind at `/workspace` and the payload's working directory,
/// inserted right after the egress socket and before the environment names;
/// nothing else in the argv moves.
#[test]
fn a_workspace_mounts_read_write_at_slash_workspace_as_the_working_directory() {
    let (_temp, state) = state_dir();
    let spec = SandboxSpec::new_for_test(SandboxTier::T3);
    let env = [("SCOPED_TEST_VALUE".to_string(), "value".to_string())];
    let workspace = Path::new("/data/maos/workspaces/maos-worker-1");
    let without = runtime_argv(&env, &spec, &state, None).unwrap();
    let with = runtime_argv(&env, &spec, &state, Some(workspace)).unwrap();
    let socket = without
        .iter()
        .position(|arg| arg == "--volume=/run/egress.sock:/proxy/egress.sock:rw")
        .expect("egress socket mount");
    let mut expected = without.clone();
    expected.splice(
        socket + 1..socket + 1,
        [
            "--volume=/data/maos/workspaces/maos-worker-1:/workspace:rw,U".to_string(),
            "--workdir=/workspace".to_string(),
        ],
    );
    assert_eq!(
        with, expected,
        "the workspace adds exactly the mount and the workdir"
    );
}

/// Story 19-3 AC2.1 — `None` keeps the pre-workspace argv: no mount, no
/// working directory (every non-Worker `spawn_t3` caller).
#[test]
fn no_workspace_adds_no_mount_and_no_working_directory() {
    let args = argv(&[]).unwrap();
    assert!(
        args.iter()
            .all(|arg| !arg.contains("/workspace") && !arg.starts_with("--workdir")),
        "a workspace-less spawn must not mount or chdir: {args:?}"
    );
}

#[test]
fn worker_environment_values_never_enter_runtime_arguments() {
    let secret = "PUBLIC_SCOPED_SENTINEL_17_1_NOT_FOR_ARGV";
    let args = argv(&[("CODEX_API_KEY".into(), secret.into())]).unwrap();
    assert!(
        args.iter().all(|arg| !arg.contains(secret)),
        "runtime argv exposed an environment value"
    );
}

#[test]
fn malformed_environment_names_are_refused_without_echoing_values() {
    let secret = "PUBLIC_SCOPED_SENTINEL_17_1_NOT_FOR_ERRORS";
    for name in ["", "CODEX_API_KEY=embedded", "CODEX_API_KEY\0suffix"] {
        let error = argv(&[(name.into(), secret.into())]).unwrap_err();
        assert!(
            !error.to_string().contains(secret),
            "refusal exposed an environment value"
        );
    }
}

#[test]
fn duplicate_environment_names_are_refused() {
    // Duplicate `--env` options resolve runtime-dependent (last-wins), which
    // would make the container environment non-enumerable.
    let error = argv(&[
        ("SCOPED_TEST_VALUE".into(), "first".into()),
        ("SCOPED_TEST_VALUE".into(), "second".into()),
    ])
    .unwrap_err();
    assert!(error.to_string().contains("duplicate"));
}

#[test]
fn cpu_percentage_is_a_fractional_core_not_a_core_count() {
    for (percentage, cores) in [(10, 0.10), (100, 1.0)] {
        let mut spec = SandboxSpec::new_for_test(SandboxTier::T3);
        spec.resolved_caps.cpu_max_pct = Some(percentage);
        let args = resource_argv(&[], &spec).unwrap();
        let actual: f64 = args
            .iter()
            .find_map(|arg| arg.strip_prefix("--cpus="))
            .expect("CPU limit")
            .parse()
            .unwrap();
        assert_eq!(
            actual, cores,
            "CPU percentages must not multiply the budget by 100"
        );
    }
}

#[test]
fn fd_and_pid_budgets_are_independent_including_omission() {
    for (fd, pids) in [(Some(31), Some(7)), (Some(31), None), (None, Some(7))] {
        let mut spec = SandboxSpec::new_for_test(SandboxTier::T3);
        spec.resolved_caps.fd_max = fd;
        spec.resolved_caps.pids_max = pids;
        let args = resource_argv(&[], &spec).unwrap();
        let actual_pids: u32 = args
            .iter()
            .find_map(|arg| arg.strip_prefix("--pids-limit="))
            .expect("PID limit")
            .parse()
            .unwrap();
        assert_eq!(
            actual_pids,
            pids.unwrap_or(64),
            "FD requests cannot change the task budget"
        );
        let nofile = args
            .iter()
            .find_map(|arg| arg.strip_prefix("--ulimit=nofile="));
        match fd {
            Some(limit) => {
                let (soft, hard) = nofile
                    .expect("FD cap must constrain both limits")
                    .split_once(':')
                    .unwrap();
                assert_eq!(soft.parse::<u32>().unwrap(), limit);
                assert_eq!(hard.parse::<u32>().unwrap(), limit);
            }
            None => assert!(nofile.is_none(), "omission must not invent an FD cap"),
        }
    }
}
