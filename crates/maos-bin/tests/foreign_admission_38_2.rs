#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 38.2 — `container` and ACP packages at the shared launch gate, through the built `maos preflight`: real
//! signed packages, a signed two-entry image lock, the operator's Host file and a stub container runtime that
//! records every call. Nothing here is ever allowed to create a container.

#[path = "support/foreign_38_2.rs"]
mod foreign;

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

use foreign::{acp, container, Answers, DIGEST, FS, PIN, TOOLS};
use sha2::{Digest, Sha256};

/// The operator's side of a case: what the Host grants and how it is configured.
struct Grant {
    agents_on: bool,
    roots: Option<String>,
    tools: bool,
    declared: Option<&'static str>,
    budget: BudgetGate,
    lock: bool,
    held: bool,
    /// Replace the granted directory by a link to this one after the Host loaded its grants.
    swap_root: Option<PathBuf>,
}

struct Holding(bool);

impl HoldReader for Holding {
    fn is_held(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(self.0)
    }
}

struct Host {
    dir: tempfile::TempDir,
    pins: String,
}

impl Host {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["home/.maos/audit", "stub", "project"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        std::fs::write(dir.path().join("maos-foreign-shim"), b"shim").unwrap();
        let host = Self {
            dir,
            pins: String::new(),
        };
        host.runtime(&Answers::default());
        host.lock(false);
        host
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    fn runtime(&self, answers: &Answers) {
        foreign::stub_runtime(self.dir.path(), answers);
    }

    fn stub(&self) -> ContainerRuntime {
        foreign::stub(self.dir.path())
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.path("stub/calls")).unwrap_or_default()
    }

    fn lock(&self, tamper: bool) {
        foreign::write_lock(self.dir.path(), tamper);
    }

    /// A package of `manifest` signed by the publisher `[seed; 32]`, anchored under `agent` when `anchored`.
    fn package(&mut self, seed: u8, manifest: &str, anchored: bool) -> SignedPackage {
        let package = foreign::sign(&self.path(&format!("work-{seed}")), seed, manifest);
        if anchored {
            self.pins = foreign::pins_json(&package);
        }
        package
    }

    fn installed(&self, package: &SignedPackage) -> Member {
        foreign::install(&self.path("installed"), package)
    }

    fn granted(&self) -> Grant {
        Grant {
            agents_on: true,
            roots: Some(format!(
                "project = {{ path = {:?}, mode = \"rw\" }}",
                self.path("project").display().to_string()
            )),
            tools: true,
            declared: None,
            budget: BudgetGate::new(None, RefusalMode::Warn),
            lock: true,
            held: false,
            swap_root: None,
        }
    }

    /// Run the shared gate list over `package`, as installed boot and `maos preflight` do. No call the stub
    /// records may create a container.
    fn judge(&self, grant: &Grant, package: &SignedPackage) -> Evaluation {
        let member = self.installed(package);
        let _ = std::fs::remove_file(self.path("stub/calls"));
        let table = |text: String| toml::Value::Table(toml::from_str(&text).unwrap());
        let grants = ForeignGrants::admit(
            grant.roots.clone().map(table),
            grant
                .tools
                .then(|| table("echo = { cost = \"free\" }".into())),
            &[],
        )
        .unwrap();
        if let Some(target) = &grant.swap_root {
            std::fs::remove_dir(self.path("project")).unwrap();
            std::os::unix::fs::symlink(target, self.path("project")).unwrap();
        }
        let declarations = match grant.declared {
            Some(text) => Declarations::parse(text).unwrap(),
            None => Declarations::default(),
        };
        let foreign = ForeignDeps {
            grants: &grants,
            protected: Vec::new(),
            declarations: &declarations,
            runtime: Some(self.stub()),
            lock: grant.lock.then(|| self.path("image.lock")),
            anchor: Some(foreign::anchor()),
            shim: self.path("maos-foreign-shim"),
        };
        let pins = PublisherPins::parse(self.pins.as_bytes()).unwrap();
        let crypto = SelectedCrypto {
            name: "ring",
            version: "test",
            defaulted: false,
            provider: Arc::new(RingCryptoProvider),
        };
        let log = TransparencyLogAdapter::open_in_memory(0);
        let holds = Holding(grant.held);
        let yanks = LogYanks::read(&log);
        let revocations = CrlFile::read(&self.path("crl"), None, &RingCryptoProvider);
        let archive = self.path("archive");
        let evaluation = evaluate(
            &member,
            &Deps {
                crypto: &crypto,
                pins: &pins,
                providers: None,
                log: &log,
                known_recipient: &|_| true,
                promotion_bus: true,
                // R2.04: a foreign package needs no engine.
                wasm_engine: false,
                archive_root: &archive,
                budget: &grant.budget,
                holds: &holds,
                yanks: &yanks,
                revocations: &revocations,
                compile: &NoRunner,
                foreign: grant.agents_on.then_some(&foreign),
            },
        );
        let calls = self.calls();
        assert!(
            !calls
                .lines()
                .any(|call| call.starts_with("create") || call.starts_with("run")),
            "admission started a container:\n{calls}"
        );
        evaluation
    }
}

fn accepted(evaluation: Evaluation) -> Box<ForeignLaunchArtifact> {
    let disposition = evaluation.disposition;
    assert_eq!(
        disposition.outcome,
        Outcome::Accepted,
        "{:?}",
        disposition.failures
    );
    assert!(disposition.skipped.is_empty(), "{:?}", disposition.skipped);
    assert!(
        evaluation.launch.is_none(),
        "a foreign form holds no component"
    );
    evaluation
        .foreign
        .expect("an admitted package has its artifact")
}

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
        assert_eq!(artifact.shim, host.path("maos-foreign-shim"));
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
        declared: Some("worker_egress=http://127.0.0.1:8080"),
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
