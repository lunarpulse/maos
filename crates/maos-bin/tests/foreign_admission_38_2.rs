#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 38.2 — `container` and ACP packages at the shared launch gate, through the built `maos preflight`: real
//! signed packages, a signed two-entry image lock, the operator's Host file and a stub container runtime that
//! records every call. Nothing here is ever allowed to create a container.

#[path = "support/foreign_38_2.rs"]
mod foreign;
#[path = "support/foreign_host_38.rs"]
mod rig;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use maos_bin::budget_gate::{BudgetGate, RefusalMode, Standing};
use maos_bin::crypto_provider::SelectedCrypto;
use maos_bin::foreign::config::ForeignGrants;
use maos_bin::foreign::gate::{
    check_image_config, ForeignDeps, ForeignForm, ForeignLaunchArtifact, GrantedRoot,
};
use maos_bin::launch_preflight::{
    evaluate, CrlFile, Deps, Evaluation, Gate, HoldReader, LogYanks, Member, NoRunner, Outcome,
};
use maos_bin::publisher_trust::PublisherPins;
use maos_domain::outbound_declaration::Declarations;
use maos_domain::ports::registry::SignedPackage;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::security::sandbox::t3::runtime_detect::ContainerRuntime;
use maos_kernel_core::security::RingCryptoProvider;

use rig::{accepted, Grant, Host};

use foreign::{acp, container, Answers, DIGEST, FS, PIN, TOOLS};
use sha2::{Digest, Sha256};

fn refused(evaluation: &Evaluation, gate: Gate, code: &str) {
    let disposition = &evaluation.disposition;
    assert_eq!(disposition.outcome, Outcome::Refused);
    let first = &disposition.failures[0];
    assert_eq!((first.gate, first.code), (gate, code), "{}", first.detail);
    assert!(
        evaluation.foreign.is_none(),
        "a refused package has no artifact"
    );
}

#[test]
fn both_forms_are_admitted_on_a_signed_non_default_pin_and_carry_one_artifact() {
    let mut host = Host::new();
    let project = host.path("project");
    for (manifest, form) in [
        (
            container(
                PIN,
                "argv = [\"--quiet\"]\nenv = { MODE = \"ci\" }\negress = [\"api.example:443\"]",
                TOOLS,
            ),
            ForeignForm::Container,
        ),
        (acp(PIN, FS), ForeignForm::AcpWorker),
    ] {
        let package = host.package(7, &manifest, true);
        let evaluation = host.judge(&host.granted(), &package);
        assert_eq!(evaluation.disposition.warnings, ["unbudgeted"]);
        let artifact = accepted(evaluation);
        assert_eq!(artifact.form, form);
        assert_eq!(
            (artifact.spirit_id.as_str(), artifact.version.as_str()),
            ("agent", "1.0.0")
        );
        assert_eq!(artifact.publisher, package.publisher_pubkey);
        assert_eq!(
            artifact.manifest_sha256,
            <[u8; 32]>::from(Sha256::digest(manifest.as_bytes()))
        );
        assert_eq!(artifact.image_pin, PIN);
        assert_eq!(artifact.image_sha256, DIGEST);
        assert_eq!(
            artifact.image_reference,
            format!("{PIN}@sha256:{}", hex::encode(DIGEST))
        );
        assert_eq!(artifact.shim, b"shim");
        assert_eq!(
            artifact.shim_sha256,
            <[u8; 32]>::from(Sha256::digest(b"shim"))
        );
        assert_eq!(artifact.budget, Standing::Unbudgeted);
        match form {
            ForeignForm::Container => {
                assert_eq!(artifact.executable, "bin/agent");
                assert_eq!(artifact.argv, ["--quiet"]);
                assert_eq!(artifact.env.get("MODE").map(String::as_str), Some("ci"));
                assert_eq!(artifact.egress.len(), 1);
                assert_eq!(artifact.tools, ["echo"]);
                assert!(artifact.fs_roots.is_empty());
            }
            ForeignForm::AcpWorker => {
                assert_eq!(artifact.executable, "bin/docker-agent");
                assert_eq!(artifact.argv, ["serve", "acp", "agent.yaml"]);
                assert_eq!(
                    artifact.fs_roots,
                    [GrantedRoot {
                        name: "project".into(),
                        path: project.canonicalize().unwrap(),
                        write: true,
                    }]
                );
            }
        }
    }
}

#[test]
fn the_switch_the_publisher_and_the_signature_refuse_before_any_later_gate() {
    let mut host = Host::new();
    for manifest in [container(PIN, "", ""), acp(PIN, "")] {
        let package = host.package(7, &manifest, true);
        let off = Grant {
            agents_on: false,
            ..host.granted()
        };
        refused(
            &host.judge(&off, &package),
            Gate::LaunchArtifact,
            "foreign_agents_off",
        );
        assert_eq!(host.calls(), "");

        // Signed again by a key the operator did not anchor: nothing after the pin gate is judged.
        let resigned = host.package(8, &manifest, false);
        let evaluation = host.judge(&host.granted(), &resigned);
        refused(
            &evaluation,
            Gate::PublisherPin,
            "installed_publisher_mismatch",
        );
        assert!(evaluation
            .disposition
            .skipped
            .contains(&Gate::LaunchArtifact));
        assert_eq!(host.calls(), "");

        // A package edited after signing fails its signature, whatever the pins say.
        let mut edited = package.clone();
        edited.manifest_toml.extend_from_slice(b"# edited\n");
        let evaluation = host.judge(&host.granted(), &edited);
        assert_eq!(evaluation.disposition.outcome, Outcome::Refused);
        assert_eq!(
            evaluation.disposition.failures[0].gate,
            Gate::VerifyInstalledLaunch
        );
        assert_eq!(host.calls(), "");
    }
}

#[test]
fn the_image_is_the_named_signed_staged_one_with_no_volume_and_no_health_check() {
    let mut host = Host::new();
    let other = host.package(9, &container("registry.example/agents/other", "", ""), true);
    refused(
        &host.judge(&host.granted(), &other),
        Gate::LaunchArtifact,
        "image_pin_unlisted",
    );
    let package = host.package(7, &container(PIN, "", ""), true);
    let unlocked = Grant {
        lock: false,
        ..host.granted()
    };
    refused(
        &host.judge(&unlocked, &package),
        Gate::LaunchArtifact,
        "image_lock_unverified",
    );
    host.lock(true);
    refused(
        &host.judge(&host.granted(), &package),
        Gate::LaunchArtifact,
        "image_lock_unverified",
    );
    host.lock(false);

    for (answers, code) in [
        (
            Answers {
                rootless: "false",
                ..Answers::default()
            },
            "foreign_runtime_unavailable",
        ),
        (
            Answers {
                staged: "c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8",
                ..Answers::default()
            },
            "image_digest_mismatch",
        ),
        (
            Answers {
                config: r#"{"Volumes":{"/data":{}}}"#,
                ..Answers::default()
            },
            "image_declares_volume",
        ),
        (
            Answers {
                config: r#"{"Healthcheck":{"Test":["CMD","true"]}}"#,
                ..Answers::default()
            },
            "image_declares_healthcheck",
        ),
        (
            Answers {
                health: r#"{"Test":["CMD","true"]}"#,
                ..Answers::default()
            },
            "image_declares_healthcheck",
        ),
    ] {
        host.runtime(&answers);
        refused(
            &host.judge(&host.granted(), &package),
            Gate::LaunchArtifact,
            code,
        );
        // The same judgement again, as the launch makes it just before create.
        if code.starts_with("image_declares") {
            let again = check_image_config(&host.stub(), PIN).unwrap_err();
            assert_eq!(again.code, code);
        }
    }
}

#[test]
fn roots_tools_loopback_and_budget_are_the_operators_to_grant() {
    let mut host = Host::new();
    let worker = host.package(7, &acp(PIN, FS), true);
    let unmapped = Grant {
        roots: None,
        ..host.granted()
    };
    refused(
        &host.judge(&unmapped, &worker),
        Gate::LaunchArtifact,
        "fs_root_unknown",
    );
    let read_only = Grant {
        roots: Some(format!(
            "project = {{ path = {:?}, mode = \"ro\" }}",
            host.path("project").display().to_string()
        )),
        ..host.granted()
    };
    refused(
        &host.judge(&read_only, &worker),
        Gate::LaunchArtifact,
        "fs_root_read_only",
    );

    let tools = host.package(7, &container(PIN, "", TOOLS), true);
    let unpriced = Grant {
        tools: false,
        ..host.granted()
    };
    refused(
        &host.judge(&unpriced, &tools),
        Gate::LaunchArtifact,
        "tool_unpriced",
    );

    let loopback = host.package(
        7,
        &container(PIN, "egress = [\"127.0.0.1:8080\"]", ""),
        true,
    );
    refused(
        &host.judge(&host.granted(), &loopback),
        Gate::LaunchArtifact,
        "egress_loopback_undeclared",
    );
    for spelling in [
        "0.0.0.0",
        "[::]",
        "[::ffff:127.0.0.1]",
        "localhost.",
        "a.localhost",
        "127.1",
    ] {
        let egress = format!("egress = [\"{spelling}:8080\"]");
        let spelled = host.package(7, &container(PIN, &egress, ""), true);
        let code = host.judge(&host.granted(), &spelled).disposition.code;
        assert!(
            matches!(
                code,
                Some("egress_loopback_undeclared" | "foreign_manifest")
            ),
            "{spelling}: {code:?}"
        );
    }
    let declared = Grant {
        declared: Some("worker_egress=http://127.0.0.1:8080".into()),
        ..host.granted()
    };
    accepted(host.judge(&declared, &loopback));

    let package = host.package(7, &container(PIN, "", ""), true);
    let refusing = Grant {
        budget: BudgetGate::new(None, RefusalMode::Refuse),
        ..host.granted()
    };
    refused(
        &host.judge(&refusing, &package),
        Gate::BudgetStanding,
        "budget_absent",
    );
}

/// The built `maos preflight` judges both forms with the same gates: the switch from the Host file, the lock and
/// runtime from its environment.
#[test]
fn preflight_judges_a_foreign_package_through_the_built_binary() {
    let mut host = Host::new();
    for manifest in [container(PIN, "", ""), acp(PIN, "")] {
        let package = host.package(7, &manifest, true);
        let file = host.path("package.json");
        std::fs::write(&file, serde_json::to_vec(&package).unwrap()).unwrap();
        let pins = host.path("pins.json");
        std::fs::write(&pins, &host.pins).unwrap();
        std::fs::set_permissions(&pins, std::fs::Permissions::from_mode(0o600)).unwrap();
        for (body, code) in [
            ("", "foreign_agents_off"),
            ("foreign_agents = true\n", "foreign_runtime_unavailable"),
        ] {
            let report = preflight(&host, body, &pins, &file);
            assert_eq!(report["outcome"], "refused", "{report}");
            assert_eq!(report["code"], code, "{report}");
            assert_eq!(report["failures"][0]["gate"], "launch_artifact", "{report}");
            assert_eq!(report["skipped"], serde_json::json!([]), "{report}");
        }
    }
}

fn preflight(host: &Host, body: &str, pins: &Path, package: &Path) -> serde_json::Value {
    let config = host.path("host.toml");
    std::fs::write(&config, format!("[host]\n{body}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_maos"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", host.path("home"))
        .env("MAOS_HOME", host.path("home/.maos"))
        .env("XDG_DATA_HOME", host.path("home/.local/share"))
        .env("XDG_CONFIG_HOME", host.path("home/.config"))
        .env("MAOS_PUBLISHER_PINS_FILE", pins)
        // No runtime at all: the answer must not depend on what this machine has installed.
        .env("MAOS_T3_RUNTIME", "none")
        .env("MAOS_T3_IMAGE_LOCK_PATH", host.path("image.lock"))
        .env(
            "MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX",
            hex::encode(foreign::anchor()),
        )
        .args(["preflight", "--config"])
        .arg(&config)
        .arg("--package")
        .arg(package)
        .output()
        .expect("maos preflight");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("no report: {}", String::from_utf8_lossy(&output.stderr)));
    report["members"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone()
}

#[test]
fn an_unsupported_section_is_refused_and_a_held_package_has_no_artifact() {
    let mut host = Host::new();
    for manifest in [
        container(PIN, "", "[providers]\nprimary = \"openai\""),
        format!("{}[skills]\nrequired = []\n", acp(PIN, "")),
    ] {
        let package = host.package(7, &manifest, true);
        refused(
            &host.judge(&host.granted(), &package),
            Gate::GateManifest,
            "foreign_manifest",
        );
    }
    let package = host.package(7, &container(PIN, "", ""), true);
    let held = Grant {
        held: true,
        ..host.granted()
    };
    let evaluation = host.judge(&held, &package);
    assert_eq!(evaluation.disposition.outcome, Outcome::Held);
    assert!(
        evaluation.foreign.is_none(),
        "a held package is not launchable"
    );
}

/// A link put where a granted directory was is not the granted directory.
#[test]
fn a_root_that_moved_after_it_was_granted_is_refused() {
    let mut host = Host::new();
    let worker = host.package(7, &acp(PIN, FS), true);
    let elsewhere = host.path("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let moved = Grant {
        swap_root: Some(elsewhere),
        ..host.granted()
    };
    refused(
        &host.judge(&moved, &worker),
        Gate::LaunchArtifact,
        "fs_root_protected",
    );
}

/// The manifest may say how long a turn takes, and nothing else of a budget.
#[test]
fn a_turn_budget_is_the_manifests_to_name_within_a_day() {
    let mut host = Host::new();
    let package = host.package(7, &acp(PIN, FS), true);
    let artifact = accepted(host.judge(&host.granted(), &package));
    assert_eq!(artifact.turn_budget.as_secs(), 30);
    let with = |budget: &str| format!("{}\n[budget]\n{budget}\n", acp(PIN, FS));
    let package = host.package(7, &with("time_cap_seconds = 45"), true);
    let artifact = accepted(host.judge(&host.granted(), &package));
    assert_eq!(artifact.turn_budget.as_secs(), 45);
    for bad in [
        "time_cap_seconds = 0",
        "time_cap_seconds = 86401",
        "time_cap_seconds = \"45\"",
        "time_cap_seconds = 45\ncontext_window_size = 8192",
        "",
    ] {
        let package = host.package(7, &with(bad), true);
        let evaluation = host.judge(&host.granted(), &package);
        assert_eq!(
            evaluation.disposition.code,
            Some("foreign_manifest"),
            "{bad:?}"
        );
    }
}

/// A lock that changes while it is judged cannot give the artifact one image and the launch another: it is read once.
#[test]
fn the_image_lock_is_read_once() {
    let mut host = Host::new();
    let package = host.package(7, &acp(PIN, FS), true);
    let path = host.path("image.lock");
    let signed = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap()
        .success());
    // Each opening of the pipe is given the whole lock once; a second reader is told so by the count.
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counted, pipe) = (Arc::clone(&reads), path.clone());
    std::thread::spawn(move || loop {
        let Ok(mut writer) = std::fs::OpenOptions::new().write(true).open(&pipe) else {
            return;
        };
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _ = std::io::Write::write_all(&mut writer, &signed);
        drop(writer);
        // The reader sees the end before the pipe is opened again.
        std::thread::sleep(std::time::Duration::from_millis(50));
    });
    let artifact = accepted(host.judge(&host.granted(), &package));
    assert_eq!(artifact.image_sha256, DIGEST);
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
}
