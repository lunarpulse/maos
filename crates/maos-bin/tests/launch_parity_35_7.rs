#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host", unix))]
#![forbid(unsafe_code)]

//! Story 35.7 (AC18, started here; the full corpus is slice 9) — `maos preflight` and a booted
//! `maos serve` give the same `(outcome, code, warnings)` for each member of one Host file. Each
//! case installs signed packages into a scratch registry root, runs the preflight binary over the
//! Host file, boots a real Host over the same file and reads the `launch.<name>:<outcome>` row
//! boot writes per member. A divergence here is a second implementation of a gate.

#[path = "../../../tests/harness/fixtures.rs"]
mod fixtures;
#[path = "support/launch_host_35_7.rs"]
mod host;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use host::{echo, signed_crl, signed_package};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use maos_registry::install::install_signed_package_offline;

const SHARED_MEMORY: &[u8] = br#"(component (core module (memory 1 1 shared)))"#;

struct Member {
    name: &'static str,
    seed: u8,
    component: Vec<u8>,
    anchored: bool,
    held: bool,
    /// Manifest tables appended after the base manifest.
    extra: &'static str,
    /// The installed component is rewritten after install, so the package no longer verifies.
    tampered: bool,
    /// The signed manifest's own name, when the installed directory is named otherwise.
    signed_as: Option<&'static str>,
}

fn member(name: &'static str, seed: u8, component: Vec<u8>) -> Member {
    Member {
        name,
        seed,
        component,
        anchored: true,
        held: false,
        extra: "",
        tampered: false,
        signed_as: None,
    }
}

/// What the Host's environment and stores hold besides the cast.
#[derive(Default)]
struct World {
    /// Extra environment for both `maos preflight` and `maos serve`.
    vars: Vec<(&'static str, String)>,
    /// The signed revocation list written to the CRL directory.
    crl: Option<Vec<u8>>,
    /// `registry-yank-policy` rows written to the Host's log before either command runs:
    /// `(spirit, outcome)`.
    yanks: Vec<(&'static str, &'static str)>,
    /// An archived predecessor (version 0.9.0) of these members.
    archived: Vec<&'static str>,
    /// A budget policy naming exactly these Spirits, with `MAOS_BUDGET_REFUSAL=refuse`.
    budgeted: Option<Vec<&'static str>>,
}

type Verdict = (String, Option<String>, Vec<String>);

/// Both sides of one Host: what `maos preflight` printed and what the booted Host recorded.
struct Observed {
    preflight: Vec<(String, Verdict)>,
    /// `(gate, code)` per failing gate, by member (preflight only: boot records the first).
    failures: std::collections::BTreeMap<String, Vec<(String, String)>>,
    boot: Vec<(String, Verdict)>,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn installed_dir(home: &Path, name: &str) -> PathBuf {
    let versions = home.join(".maos/registry/installed").join(name);
    std::fs::read_dir(&versions)
        .unwrap()
        .next()
        .expect("an installed version")
        .unwrap()
        .path()
}

/// One Host over `cast` (in this order) and `world`.
fn run(cast: &[Member], world: &World) -> Observed {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    for sub in [".maos", ".config/maos", ".maos/audit"] {
        std::fs::create_dir_all(home.join(sub)).unwrap();
    }
    std::fs::write(
        home.join(".config/maos/operator.toml"),
        "[registry]\ndevelopment_http = true\n",
    )
    .unwrap();
    let mut pins = Vec::new();
    let mut holds = Vec::new();
    for member in cast {
        let signed_name = member.signed_as.unwrap_or(member.name);
        let (pkg, key) = signed_package(
            &dir.path().join("work").join(member.name),
            signed_name,
            member.seed,
            member.extra,
            &member.component,
        );
        install_signed_package_offline(&home.join(".maos/registry"), &pkg).unwrap();
        if member.signed_as.is_some() {
            std::fs::rename(
                home.join(".maos/registry/installed").join(signed_name),
                home.join(".maos/registry/installed").join(member.name),
            )
            .unwrap();
            // The inventory knows the package by its installed name.
            let index_path = home.join(".maos/registry/installed-index.json");
            let mut index: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
            let relative = index
                .as_object_mut()
                .unwrap()
                .remove(signed_name)
                .unwrap()
                .as_str()
                .unwrap()
                .replacen(signed_name, member.name, 1);
            index[member.name] = relative.into();
            std::fs::write(&index_path, serde_json::to_vec(&index).unwrap()).unwrap();
        }
        if member.tampered {
            std::fs::write(
                installed_dir(&home, member.name).join("dist/spirit.wasm"),
                b"tampered",
            )
            .unwrap();
        }
        if member.anchored {
            pins.push(format!(
                r#"{{"kind":"spirit","name":"{}","keys":[{{"algorithm":"ed25519","public_key":"{key}"}}]}}"#,
                member.name
            ));
        }
        if member.held {
            holds.push(
                serde_json::json!({"spirit_id": member.name, "version": "1.0.0",
                "origin": "test", "cause": "hold", "publisher": null}),
            );
        }
    }
    if !holds.is_empty() {
        std::fs::create_dir_all(home.join(".maos/quarantine")).unwrap();
        std::fs::write(
            home.join(".maos/quarantine/holds.json"),
            serde_json::json!({"schema_version": 1, "holds": holds}).to_string(),
        )
        .unwrap();
    }
    let archive = dir.path().join("archive");
    std::fs::create_dir_all(&archive).unwrap();
    for name in &world.archived {
        let predecessor = archive.join(name).join("0.9.0");
        std::fs::create_dir_all(&predecessor).unwrap();
        std::fs::write(
            predecessor.join("manifest.toml"),
            host::manifest(name, "").replace("version = \"1.0.0\"", "version = \"0.9.0\""),
        )
        .unwrap();
    }
    let crl_dir = dir.path().join("crl");
    std::fs::create_dir_all(&crl_dir).unwrap();
    if let Some(crl) = &world.crl {
        std::fs::write(crl_dir.join("latest.signed.json"), crl).unwrap();
    }
    let mut vars: Vec<(&str, String)> = world.vars.clone();
    if let Some(budgeted) = &world.budgeted {
        let budgets: Vec<String> = budgeted
            .iter()
            .map(|name| format!(r#"{{"spirit":"{name}","limit_micro_usd":1}}"#))
            .collect();
        let policy = dir.path().join("budget.json");
        std::fs::write(
            &policy,
            format!(
                r#"{{"version":1,"delta_ms":1000,"max_admissions":1,"max_outstanding":1,
                    "max_attempt_micro_usd":1,"prices":[],"budgets":[{}]}}"#,
                budgets.join(",")
            ),
        )
        .unwrap();
        std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o600)).unwrap();
        vars.push(("MAOS_BUDGET_POLICY_FILE", policy.display().to_string()));
        vars.push(("MAOS_BUDGET_REFUSAL", "refuse".into()));
    }
    let pins_file = dir.path().join("pins.json");
    std::fs::write(
        &pins_file,
        format!(r#"{{"version":1,"pins":[{}]}}"#, pins.join(",")),
    )
    .unwrap();
    std::fs::set_permissions(&pins_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let spirits: String = cast
        .iter()
        .map(|member| format!("\n[[host.spirits]]\ninstalled = '{}'\n", member.name))
        .collect();
    let host_file = dir.path().join("host.toml");
    std::fs::write(
        &host_file,
        format!("[host]\ninference_mode = 'replay'\n{spirits}"),
    )
    .unwrap();

    let command = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
        command
            .args(args)
            .env("HOME", &home)
            .env("MAOS_HOME", home.join(".maos"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("MAOS_ARCHIVE_DIR", &archive)
            .env("MAOS_CRL_PATH", &crl_dir)
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env("MAOS_REGISTRY_URI", "")
            .env("MAOS_REGISTRY_YANK_POLL_INTERVAL_S", "300")
            .env("MAOS_YANK_POLICY", "warn")
            .env("MAOS_PUBLISHER_PINS_FILE", &pins_file)
            .env(
                "MAOS_REPLAY_CASSETTE",
                root().join("crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json"),
            )
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/operator-permit-all.cedar"
                ),
            )
            .env_remove("MAOS_LOOM_POSTGRES")
            .env_remove("MAOS_LOOM_HOME_TEAM");
        for (key, value) in &vars {
            command.env(key, value);
        }
        command
    };

    let init = command(&["init", "--plain"]).output().unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let log = home.join(".maos/audit/transparency.sqlite");
    if !world.yanks.is_empty() {
        // What the yank runtime recorded before the effect, written the runtime's way.
        let writer = TransparencyLogAdapter::open(&log, 1).unwrap();
        for (name, outcome) in &world.yanks {
            let payload = serde_json::json!({
                "spirit_id": name, "version": "1.0.0", "origin": "Registry",
                "publisher": "00", "cause": "test", "outcome": outcome,
            });
            let _ = writer.insert_frame_event(
                FrameKind::SpiritRevoked,
                0,
                None,
                "registry-yank-policy",
                payload.to_string().as_bytes(),
                maos_domain::invariants::i3::FrameOrigin::Kernel,
            );
        }
    }

    // The verdict preflight gives, before the Host boots over these files.
    let output = command(&["preflight", "--config", host_file.to_str().unwrap()])
        .output()
        .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "no document ({error}): {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let members = doc["members"].as_array().unwrap();
    let preflight: Vec<(String, Verdict)> = members
        .iter()
        .map(|m| (m["name"].as_str().unwrap().to_owned(), verdict(m)))
        .collect();
    let failures = members
        .iter()
        .map(|m| {
            (
                m["name"].as_str().unwrap().to_owned(),
                m["failures"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| {
                        (
                            f["gate"].as_str().unwrap().to_owned(),
                            f["code"].as_str().unwrap().to_owned(),
                        )
                    })
                    .collect(),
            )
        })
        .collect();

    // The Host boots over the same files.
    let stderr_path = dir.path().join("serve.stderr");
    let mut serve = command(&["serve", "--config", host_file.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&stderr_path).unwrap())
        .spawn()
        .expect("maos serve");
    let rows = || -> Vec<(String, Verdict)> {
        let Ok(log) = TransparencyLogAdapter::open_read_only(&log) else {
            return Vec::new();
        };
        let Ok(rows) = log.query_frames(FrameFilter::default()) else {
            return Vec::new();
        };
        rows.into_iter()
            .filter(|row| row.intent.starts_with("launch."))
            .map(|row| {
                let payload: serde_json::Value =
                    serde_json::from_slice(&row.payload_redacted).unwrap();
                (
                    payload["member"].as_str().unwrap().to_owned(),
                    verdict(&payload),
                )
            })
            .collect()
    };
    let until = Instant::now() + Duration::from_secs(240);
    let boot = loop {
        let seen = rows();
        if seen.len() >= cast.len() {
            break seen;
        }
        if Instant::now() >= until
            || serve
                .try_wait()
                .unwrap()
                .is_some_and(|_| rows().len() < cast.len())
        {
            let seen = rows();
            if seen.len() >= cast.len() {
                break seen;
            }
            let _ = serve.kill();
            let _ = serve.wait();
            panic!(
                "boot wrote {} of {} member rows:\n{}",
                seen.len(),
                cast.len(),
                std::fs::read_to_string(&stderr_path).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let _ = serve.kill();
    let _ = serve.wait();
    Observed {
        preflight,
        failures,
        boot,
    }
}

fn verdict(m: &serde_json::Value) -> Verdict {
    (
        m["outcome"].as_str().unwrap().to_owned(),
        m["code"].as_str().map(str::to_owned),
        m["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w.as_str().unwrap().to_owned())
            .collect(),
    )
}

/// `(outcome, code, warnings)` agree for every member, in the same order.
fn agree(cast: &[Member], world: &World) -> Observed {
    let observed = run(cast, world);
    assert_eq!(
        observed
            .preflight
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        cast.iter().map(|m| m.name).collect::<Vec<_>>(),
        "preflight reports the cast in order"
    );
    assert_eq!(
        observed.preflight, observed.boot,
        "preflight and boot disagree"
    );
    observed
}

fn of<'a>(verdicts: &'a [(String, Verdict)], name: &str) -> &'a Verdict {
    &verdicts.iter().find(|(n, _)| n == name).unwrap().1
}

/// `(outcome, code)` of `name`, after checking that both sides gave it the same verdict.
fn judged<'a>(observed: &'a Observed, name: &str) -> (&'a str, Option<&'a str>, &'a [String]) {
    let verdict = of(&observed.preflight, name);
    (verdict.0.as_str(), verdict.1.as_deref(), &verdict.2)
}

fn refused(observed: &Observed, name: &str, code: &str) {
    let (outcome, got, _) = judged(observed, name);
    assert_eq!((outcome, got), ("refused", Some(code)), "{name}");
}

#[test]
fn an_accepted_member_and_an_unanchored_one_get_the_same_verdict_in_cast_order() {
    let observed = agree(
        &[
            Member {
                anchored: false,
                ..member("unanchored", 0x91, echo())
            },
            member("good", 0x92, echo()),
        ],
        &World::default(),
    );
    refused(&observed, "unanchored", "installed_publisher_unanchored");
    assert_eq!(
        of(&observed.preflight, "good"),
        &("accepted".to_owned(), None, vec!["unbudgeted".to_owned()])
    );
}

#[test]
fn a_component_that_does_not_compile_and_a_held_one_get_the_same_verdict() {
    let observed = agree(
        &[
            member("broken", 0x93, SHARED_MEMORY.to_vec()),
            Member {
                held: true,
                ..member("held", 0x94, echo())
            },
            Member {
                held: true,
                ..member("held-broken", 0x95, SHARED_MEMORY.to_vec())
            },
        ],
        &World::default(),
    );
    refused(&observed, "broken", "launch_compile_failed");
    assert_eq!(
        of(&observed.preflight, "held"),
        &(
            "held".to_owned(),
            Some("launch_held".to_owned()),
            vec!["unbudgeted".to_owned()]
        )
    );
    assert_eq!(judged(&observed, "held-broken").0, "refused");
}

/// The runner's own compile of the same bytes (`maos-wasm-runner --compile-check`) refuses what
/// the list refused as `launch_compile_failed`, and accepts what the list accepted.
#[test]
fn the_runners_own_compile_of_the_same_bytes_agrees_with_the_compile_gate() {
    let runner = fixtures::fixture("maos-wasm-runner");
    let dir = tempfile::tempdir().unwrap();
    let exit = |bytes: &[u8]| {
        let path = dir.path().join("component.wasm");
        std::fs::write(&path, bytes).unwrap();
        Command::new(&runner)
            .args(["--compile-check", "--component"])
            .arg(&path)
            .stdin(Stdio::null())
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(exit(&echo()), Some(0));
    assert_eq!(exit(SHARED_MEMORY), Some(3));
}

/// One refusal per gate that can refuse an installed member of a Host file, a recorded `warn`
/// yank, a revoked identity and the two-failure order: preflight and a booted `maos serve` give
/// each the same `(outcome, code, warnings)`.
#[test]
fn every_refusing_gate_gives_preflight_and_boot_the_same_verdict() {
    let (crl, anchor) = signed_crl("revoked", ">=1.0.0,<2.0.0");
    let old_ollama = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(b"http://localhost:11434"))
    };
    let provider_pin = format!(
        "[capabilities.required.provider]\ncomplete = [\"ollama\"]\n\
         [providers.primary]\nid = \"ollama\"\nprovider_endpoint_pin = \"{old_ollama}\"\n"
    );
    let cast = [
        Member {
            tampered: true,
            ..member("tampered", 0xa1, echo())
        },
        Member {
            anchored: false,
            ..member("unanchored", 0xa2, echo())
        },
        Member {
            extra: "[hot_swap]\nstate_schema_version = \"not-a-number\"\n",
            ..member("bad-manifest", 0xa3, echo())
        },
        Member {
            signed_as: Some("signed-name"),
            ..member("installed-name", 0xa4, echo())
        },
        Member {
            extra: Box::leak(provider_pin.into_boxed_str()),
            ..member("pin-mismatch", 0xa5, echo())
        },
        Member {
            extra: "[skills]\nuses = [\"missing-35-7-witness\"]\n",
            ..member("skills", 0xa6, echo())
        },
        Member {
            extra: "[consent.recall]\nnobody-installed = \"header_only\"\n",
            ..member("consent-unknown", 0xa7, echo())
        },
        Member {
            // An installed package counts as known, failing or not (D-35.7-03 A).
            extra: "[consent.recall]\nunanchored = \"header_only\"\n",
            ..member("consent-installed", 0xa8, echo())
        },
        Member {
            extra: "[hot_swap]\nstate_schema_version = 65536\n",
            ..member("migrator", 0xa9, echo())
        },
        Member {
            extra: "[model_provenance]\ncovered_model_id = \"m\"\n\
                    training_data_lineage = [\"org.example.corpus\"]\n\
                    last_eval_timestamp = \"2020-01-01T00:00:00Z\"\n",
            ..member("provenance", 0xaa, echo())
        },
        member("compile", 0xab, SHARED_MEMORY.to_vec()),
        Member {
            anchored: false,
            ..member("two-failures", 0xac, SHARED_MEMORY.to_vec())
        },
        member("revoked", 0xad, echo()),
        member("yank-revoke", 0xae, echo()),
        member("yank-warn", 0xaf, echo()),
        member("good", 0xb0, echo()),
    ];
    let world = World {
        vars: vec![
            ("MAOS_CRL_TRUST_ANCHOR_PUB_HEX", anchor),
            ("MAOS_MODEL_PROVENANCE_MAX_AGE_SECS", "60".into()),
        ],
        crl: Some(crl),
        yanks: vec![
            ("yank-revoke", "auto-revoke-requested"),
            ("yank-warn", "warned"),
        ],
        archived: vec!["migrator"],
        budgeted: None,
    };
    let observed = agree(&cast, &world);
    // One refusal per gate the Host file can reach, each by the gate's own function. (The launch
    // artifact gate's name check is shadowed by the verification of the installed package, and
    // the promotion-bus and no-engine refusals are conditions of the Host's wiring, not of a
    // package: those two are driven in process by `claim.hole5.launch_parity` and the list's own
    // tests, not by this corpus.)
    for (name, gate, code) in [
        ("tampered", "verify_installed_launch", "admission_refused"),
        (
            "installed-name",
            "verify_installed_launch",
            "admission_refused",
        ),
        (
            "unanchored",
            "publisher_pin",
            "installed_publisher_unanchored",
        ),
        ("bad-manifest", "gate_manifest", "manifest_section_invalid"),
        ("pin-mismatch", "provider_pins", "endpoint_pin_mismatch"),
        ("skills", "declared_skills", "skill_unavailable"),
        (
            "consent-unknown",
            "consent_recipients",
            "consent_recipient_unknown",
        ),
        (
            "migrator",
            "archived_predecessor_migrator",
            "migrator_missing",
        ),
        ("provenance", "model_provenance", "model_provenance_refused"),
        ("revoked", "yank_disposition", "launch_revoked"),
        ("yank-revoke", "yank_disposition", "launch_revoked"),
        ("compile", "runner_compile", "launch_compile_failed"),
    ] {
        refused(&observed, name, code);
        assert_eq!(
            observed.failures[name].first(),
            Some(&(gate.to_owned(), code.to_owned())),
            "{name}"
        );
    }
    // Two independent failures: both listed, in list order, the first giving the code.
    refused(&observed, "two-failures", "installed_publisher_unanchored");
    assert_eq!(
        observed.failures["two-failures"],
        [
            (
                "publisher_pin".to_owned(),
                "installed_publisher_unanchored".to_owned()
            ),
            (
                "runner_compile".to_owned(),
                "launch_compile_failed".to_owned()
            ),
        ]
    );
    // An installed package that fails its own gates still makes its name a known recipient.
    assert_eq!(judged(&observed, "consent-installed").0, "accepted");
    // A recorded `warn` yank boots with its warning.
    let (outcome, code, warnings) = judged(&observed, "yank-warn");
    assert_eq!((outcome, code), ("accepted", None));
    assert!(warnings.iter().any(|w| w == "yanked"), "{warnings:?}");
    assert_eq!(judged(&observed, "good").0, "accepted");
}

/// An unbudgeted Spirit under `refuse` is refused `budget_absent` by both; a budgeted one boots.
#[test]
fn an_unbudgeted_member_under_refuse_gets_the_same_verdict() {
    let observed = agree(
        &[
            member("budgeted", 0xb1, echo()),
            member("unbudgeted", 0xb2, echo()),
        ],
        &World {
            budgeted: Some(vec!["budgeted"]),
            ..World::default()
        },
    );
    assert_eq!(
        of(&observed.preflight, "budgeted"),
        &("accepted".to_owned(), None, vec![])
    );
    refused(&observed, "unbudgeted", "budget_absent");
}
