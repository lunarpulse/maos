#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host", unix))]
#![forbid(unsafe_code)]

//! Story 35.7 (AC18, started here; the full corpus is slice 9) — `maos preflight` and a booted
//! `maos serve` give the same `(outcome, code, warnings)` for each member of one Host file. Each
//! case installs signed packages into a scratch registry root, runs the preflight binary over the
//! Host file, boots a real Host over the same file and reads the `launch.<name>:<outcome>` row
//! boot writes per member. A divergence here is a second implementation of a gate.

#[path = "support/launch_host_35_7.rs"]
mod host;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use host::{echo, signed_package};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_registry::install::install_signed_package_offline;

const SHARED_MEMORY: &[u8] = br#"(component (core module (memory 1 1 shared)))"#;

struct Member {
    name: &'static str,
    seed: u8,
    component: Vec<u8>,
    anchored: bool,
    held: bool,
}

fn member(name: &'static str, seed: u8, component: Vec<u8>) -> Member {
    Member {
        name,
        seed,
        component,
        anchored: true,
        held: false,
    }
}

type Verdict = (String, Option<String>, Vec<String>);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One Host over `cast` (in this order): `(preflight, boot)` verdicts per member.
fn run(cast: &[Member]) -> (Vec<(String, Verdict)>, Vec<(String, Verdict)>) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    for sub in [".maos", ".config/maos"] {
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
        let (pkg, key) = signed_package(
            &dir.path().join("work").join(member.name),
            member.name,
            member.seed,
            "",
            &member.component,
        );
        install_signed_package_offline(&home.join(".maos/registry"), &pkg).unwrap();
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
    let pins_file = dir.path().join("pins.json");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(
            &pins_file,
            format!(r#"{{"version":1,"pins":[{}]}}"#, pins.join(",")),
        )
        .unwrap();
        std::fs::set_permissions(&pins_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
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
        command
    };

    // The verdict preflight gives, before any Host has booted over these files.
    let output = command(&["preflight", "--config", host_file.to_str().unwrap()])
        .output()
        .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "no document ({error}): {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let preflight: Vec<(String, Verdict)> = doc["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["name"].as_str().unwrap().to_owned(), verdict(m)))
        .collect();

    // The Host boots over the same files.
    let init = command(&["init", "--plain"]).output().unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let stderr_path = dir.path().join("serve.stderr");
    let mut serve = command(&["serve", "--config", host_file.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&stderr_path).unwrap())
        .spawn()
        .expect("maos serve");
    let log = home.join(".maos/audit/transparency.sqlite");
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
    let until = Instant::now() + Duration::from_secs(120);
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
    (preflight, boot)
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
fn agree(cast: &[Member]) -> Vec<(String, Verdict)> {
    let (preflight, boot) = run(cast);
    assert_eq!(
        preflight
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        cast.iter().map(|m| m.name).collect::<Vec<_>>(),
        "preflight reports the cast in order"
    );
    assert_eq!(preflight, boot, "preflight and boot disagree");
    preflight
}

fn of<'a>(verdicts: &'a [(String, Verdict)], name: &str) -> &'a Verdict {
    &verdicts.iter().find(|(n, _)| n == name).unwrap().1
}

#[test]
fn an_accepted_member_and_an_unanchored_one_get_the_same_verdict_in_cast_order() {
    let verdicts = agree(&[
        Member {
            anchored: false,
            ..member("unanchored", 0x91, echo())
        },
        member("good", 0x92, echo()),
    ]);
    assert_eq!(
        of(&verdicts, "unanchored"),
        &(
            "refused".to_owned(),
            Some("installed_publisher_unanchored".to_owned()),
            vec!["unbudgeted".to_owned()]
        )
    );
    assert_eq!(
        of(&verdicts, "good"),
        &("accepted".to_owned(), None, vec!["unbudgeted".to_owned()])
    );
}

#[test]
fn a_component_that_does_not_compile_and_a_held_one_get_the_same_verdict() {
    let verdicts = agree(&[
        member("broken", 0x93, SHARED_MEMORY.to_vec()),
        Member {
            held: true,
            ..member("held", 0x94, echo())
        },
        Member {
            held: true,
            ..member("held-broken", 0x95, SHARED_MEMORY.to_vec())
        },
    ]);
    assert_eq!(
        of(&verdicts, "broken").1.as_deref(),
        Some("launch_compile_failed")
    );
    assert_eq!(
        of(&verdicts, "held"),
        &(
            "held".to_owned(),
            Some("launch_held".to_owned()),
            vec!["unbudgeted".to_owned()]
        )
    );
    assert_eq!(of(&verdicts, "held-broken").0, "refused");
}
