#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host", unix))]
#![forbid(unsafe_code)]

//! Story 35.8 — `maos preflight --config <host.toml> --upgrade` through the built binary: every
//! refusal v1.2.0 will give a Host, listed with its fix before the binaries are switched.
//!
//! The hosted vendors are always configured endpoints, so every report resolves their names
//! through the operating system's resolver (D-35.8-04 A). A case that judges a whole report
//! needs those names to resolve: where they do not it prints `SKIP: no DNS for hosted vendor
//! names` and returns, and on a runner that declares CI (`tests/harness/ci.rs`) it runs on and
//! fails its own assertions instead. Findings and exit codes are always asserted unfiltered.

#[path = "../../../tests/harness/ci.rs"]
mod ci;
#[path = "support/launch_host_35_7.rs"]
mod host;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use host::{echo, signed_package};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_registry::install::install_signed_package_offline;

/// A scratch Host: home, data root, registry root, pins file, budget policy, grants and a
/// `codex` stand-in on `PATH`. A live log writer stays open beside every run.
struct Scratch {
    dir: tempfile::TempDir,
    pins: Vec<(String, String)>,
    vars: Vec<(String, String)>,
    _log: TransparencyLogAdapter,
}

impl Scratch {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for sub in [
            "home/.maos/audit",
            "home/.maos/registry",
            "home/.config/maos",
            "crl",
            "archive",
            "bin",
        ] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        std::fs::write(
            dir.path().join("home/.config/maos/operator.toml"),
            "[registry]\ndevelopment_http = true\n",
        )
        .unwrap();
        let stand_in = dir.path().join("bin/codex");
        std::fs::write(&stand_in, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o755)).unwrap();
        let log = TransparencyLogAdapter::open(
            &dir.path().join("home/.maos/audit/transparency.sqlite"),
            1,
        )
        .unwrap();
        Self {
            dir,
            pins: Vec::new(),
            vars: Vec::new(),
            _log: log,
        }
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    fn set(&mut self, name: &str, value: impl Into<String>) {
        self.vars.retain(|(existing, _)| existing != name);
        self.vars.push((name.to_owned(), value.into()));
    }

    fn write_private(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path
    }

    /// Install `name` into the Host's registry root; returns the publisher's hex key.
    fn install(&mut self, name: &str, seed: u8, extra: &str, anchored: bool) -> String {
        let (pkg, key) = signed_package(
            &self.path(&format!("work/{name}")),
            name,
            seed,
            extra,
            &echo(),
        );
        install_signed_package_offline(&self.path("home/.maos/registry"), &pkg)
            .expect("the Host installs it");
        if anchored {
            self.anchor(name, &key);
        }
        key
    }

    fn anchor(&mut self, name: &str, key: &str) {
        self.pins.push((name.to_owned(), key.to_owned()));
    }

    fn pins_file(&self) -> PathBuf {
        let pins: Vec<String> = self
            .pins
            .iter()
            .map(|(name, key)| {
                format!(
                    r#"{{"kind":"spirit","name":"{name}","keys":[{{"algorithm":"ed25519","public_key":"{key}"}}]}}"#
                )
            })
            .collect();
        self.write_private(
            "pins.json",
            &format!(r#"{{"version":1,"pins":[{}]}}"#, pins.join(",")),
        )
    }

    /// A budget policy naming `budgeted` (limit 1) and pricing `prices`
    /// (`provider`, `model`, `max_output_tokens`).
    fn policy(&mut self, budgeted: &[&str], prices: &[(&str, &str, Option<u64>)]) {
        let budgets: Vec<String> = budgeted
            .iter()
            .map(|name| format!(r#"{{"spirit":"{name}","limit_micro_usd":1000000}}"#))
            .collect();
        let prices: Vec<String> = prices
            .iter()
            .map(|(provider, model, cap)| {
                let cap = cap.map_or(String::new(), |cap| format!(r#","max_output_tokens":{cap}"#));
                format!(
                    r#"{{"provider":"{provider}","model":"{model}","in_micro_per_1k":10,"out_micro_per_1k":20,"max_input_tokens":4000{cap}}}"#
                )
            })
            .collect();
        let path = self.write_private(
            "budget.json",
            &format!(
                r#"{{"version":1,"delta_ms":1000,"max_admissions":4,"max_outstanding":4,
                    "max_attempt_micro_usd":100000000,"prices":[{}],"budgets":[{}]}}"#,
                prices.join(","),
                budgets.join(",")
            ),
        );
        self.set("MAOS_BUDGET_POLICY_FILE", path.display().to_string());
    }

    /// A Worker manifest (schema 2, class `class_name`, command `codex`, asking for OpenAI) the
    /// cohort daemon config names as its `worker_manifest`; `grants` is the host grants file.
    fn worker(&mut self, class_name: &str, binding: Option<&str>, egress: &[&str]) -> PathBuf {
        let manifest = self.path("worker.toml");
        std::fs::write(
            &manifest,
            format!(
                "[cli_wrapper]\nmanifest_schema_version = 2\nclass_name = \"{class_name}\"\n\
                 class_version = \"1.0.0\"\ncommand = \"codex\"\nargv_prefix = []\n\
                 output_shape_version = \"1.0.0\"\nskill_bundle = [\"maos-bridge\"]\n\
                 recovery_policy = \"respawn_fresh\"\negress = {egress:?}\n\
                 [cli_wrapper.posture]\nstdio_shape = \"ndjson_over_stdio\"\n\
                 control_channel = \"signals\"\nshutdown_signal = \"SIGTERM\"\n\
                 [sandbox]\ntier = \"T3\"\n[author]\nname = \"OpenAI\"\n"
            ),
        )
        .unwrap();
        let models = binding.map_or(String::new(), |model| {
            format!("[grant.egress_models]\nopenai = \"{model}\"\n")
        });
        let grants = self.path("grants.toml");
        std::fs::write(
            &grants,
            format!(
                "[[grant]]\nattested_image = \"codex\"\nsigning_key_id = \"OpenAI\"\n\
                 permitted_tier = \"T3\"\npermitted_egress_destinations = {egress:?}\n{models}"
            ),
        )
        .unwrap();
        self.set("MAOS_HOST_GRANTS", grants.display().to_string());
        manifest
    }

    /// The cohort daemon config naming `manifest` as the Worker this Host runs for a peer.
    fn cohort(&mut self, manifest: &Path) {
        let config = self.path("cohort.toml");
        std::fs::write(
            &config,
            format!("worker_manifest = \"{}\"\n", manifest.display()),
        )
        .unwrap();
        self.set("MAOS_COHORT_DAEMON_CONFIG", config.display().to_string());
    }

    fn host_file(&self, installed: &[&str], manifests: &[&Path]) -> PathBuf {
        let mut spirits: String = installed
            .iter()
            .map(|name| format!("\n[[host.spirits]]\ninstalled = '{name}'\n"))
            .collect();
        for manifest in manifests {
            spirits.push_str(&format!(
                "\n[[host.spirits]]\nmanifest = '{}'\n",
                manifest.display()
            ));
        }
        let path = self.path("host.toml");
        std::fs::write(
            &path,
            format!("[host]\ninference_mode = 'replay'\n{spirits}"),
        )
        .unwrap();
        path
    }

    /// `maos <verb> ...` over this Host: a clean environment plus what the case set.
    fn command(&self, verb: &str, with_cohort: bool) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
        let path = format!(
            "{}:{}",
            self.path("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        command
            .arg(verb)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env("MAOS_HOME", self.path("home/.maos"))
            .env("XDG_DATA_HOME", self.path("home/.local/share"))
            .env("XDG_CONFIG_HOME", self.path("home/.config"))
            .env("MAOS_PUBLISHER_PINS_FILE", self.pins_file())
            .env("MAOS_CRL_PATH", self.path("crl"))
            .env("MAOS_ARCHIVE_DIR", self.path("archive"))
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env("MAOS_REGISTRY_URI", "")
            .env("MAOS_YANK_POLICY", "warn")
            .env("MAOS_REGISTRY_YANK_POLL_INTERVAL_S", "300")
            .env(
                "MAOS_REPLAY_CASSETTE",
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../maos-journey-test/cassettes/j-butler/on-idle-halt.json"),
            )
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/operator-permit-all.cedar"
                ),
            );
        for (name, value) in &self.vars {
            if with_cohort || name != "MAOS_COHORT_DAEMON_CONFIG" {
                command.env(name, value);
            }
        }
        command
    }

    fn upgrade(&self, host_file: &Path) -> Output {
        self.command("preflight", true)
            .arg("--config")
            .arg(host_file)
            .arg("--upgrade")
            .output()
            .expect("maos preflight --upgrade")
    }

    fn tree(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            entries.sort();
            for path in entries {
                // The live log changes under its writer; every other file must not.
                if path.extension().is_some_and(|ext| {
                    ext == "sqlite" || ext == "sqlite-wal" || ext == "sqlite-shm"
                }) {
                    continue;
                }
                if path.is_dir() {
                    walk(base, &path, out);
                } else {
                    out.push((
                        path.strip_prefix(base).unwrap().display().to_string(),
                        std::fs::read(&path).unwrap(),
                    ));
                }
            }
        }
        let mut out = Vec::new();
        walk(self.dir.path(), &self.path("home"), &mut out);
        out
    }
}

/// The report, without its `policy` findings: this fixture installs no policy tool, so every run here would carry
/// `policy_check_unavailable` (tested in `policy_gate`).
fn document(output: &Output) -> serde_json::Value {
    let mut report: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "no document ({error}): {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
    if let Some(findings) = report["findings"].as_array_mut() {
        findings.retain(|finding| finding["section"] != "policy");
    }
    report
}

/// `(section, subject, code, severity)` of each finding, unfiltered.
fn findings(doc: &serde_json::Value) -> Vec<(String, String, String, String)> {
    doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| {
            let text = |key: &str| finding[key].as_str().unwrap().to_owned();
            (
                text("section"),
                text("subject"),
                text("code"),
                text("severity"),
            )
        })
        .collect()
}

/// Whether the four hosted vendor names resolve here; a case that judges a whole report returns
/// early (a visible `SKIP:`) when they do not, unless the runner declares CI.
fn no_dns() -> bool {
    use std::net::ToSocketAddrs;
    let resolves = [
        "api.anthropic.com",
        "api.openai.com",
        "generativelanguage.googleapis.com",
        "api.moonshot.ai",
    ]
    .iter()
    .all(|name| {
        (*name, 443)
            .to_socket_addrs()
            .is_ok_and(|mut found| found.next().is_some())
    });
    ci::skip_unless("no DNS for hosted vendor names", resolves)
}

fn row(
    section: &str,
    subject: &str,
    code: &str,
    severity: &str,
) -> (String, String, String, String) {
    (section.into(), subject.into(), code.into(), severity.into())
}

fn fix<'a>(doc: &'a serde_json::Value, code: &str) -> &'a str {
    doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["code"] == code)
        .unwrap_or_else(|| panic!("no finding {code} in {}", doc["findings"]))["fix"]
        .as_str()
        .unwrap()
}

fn codes(doc: &serde_json::Value) -> Vec<String> {
    findings(doc)
        .into_iter()
        .map(|(_, _, code, _)| code)
        .collect()
}

/// The exit code the rule gives: 1 with a failure or a hold, 0 otherwise.
fn assert_exit(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// AC1 / D-35.8-17 — `--upgrade` with `--installed` or `--package` is a usage error, exit 2, and
/// no document; a bad Host file is exit 78 with the code `maos serve` gives.
#[test]
fn upgrade_takes_neither_member_selector_and_a_bad_host_file_is_refused_as_serve_refuses_it() {
    let s = Scratch::new();
    let host_file = s.host_file(&[], &[]);
    for selector in [["--installed", "a"], ["--package", "p.json"]] {
        let output = s
            .command("preflight", true)
            .arg("--config")
            .arg(&host_file)
            .arg("--upgrade")
            .args(selector)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{selector:?}");
        assert!(output.stdout.is_empty(), "no document for a usage error");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("--upgrade"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let bad = s.path("bad.toml");
    std::fs::write(&bad, "[host]\nnot_a_key = 1\n").unwrap();
    let preflight = s.upgrade(&bad);
    let serve = s
        .command("serve", false)
        .arg("--config")
        .arg(&bad)
        .output()
        .unwrap();
    assert_eq!(preflight.status.code(), Some(78));
    assert_eq!(serve.status.code(), Some(78));
    let code = |output: &Output| {
        String::from_utf8_lossy(&output.stderr)
            .split_whitespace()
            .find(|word| word.starts_with("host_config_"))
            .map(|word| word.trim_end_matches(':').to_owned())
    };
    assert!(code(&preflight).is_some());
    assert_eq!(code(&preflight), code(&serve));
}

/// AC2 — the report changes no file under the data root or registry root, beside a live log.
#[test]
fn the_report_writes_nothing_under_the_data_root_or_registry_root() {
    let mut s = Scratch::new();
    s.install("good", 0x81, "", true);
    let manifest = s.worker("reviewer-cli", Some("gpt-test"), &["api.openai.com:443"]);
    s.cohort(&manifest);
    s.policy(&["good", "reviewer-cli"], &[("openai", "gpt-test", None)]);
    let host_file = s.host_file(&["good"], &[]);
    let before = s.tree();
    assert!(!before.is_empty());
    let output = s.upgrade(&host_file);
    assert_eq!(document(&output)["schema"], "maos.preflight-upgrade.v1");
    assert_eq!(
        s.tree(),
        before,
        "data root and registry root byte-identical"
    );
}

/// AC17 (and AC3, AC4, AC10, AC13, AC16) — the fixture Host gets exactly its three findings, the
/// three fixes are applied, the second report is clean, and a booted Host accepts the same cast.
#[test]
fn the_fixture_host_gets_each_finding_then_a_clean_report_and_boot_agrees() {
    if no_dns() {
        return;
    }
    let mut s = Scratch::new();
    let key = s.install("good", 0x81, "", false);
    let manifest = s.worker("reviewer-cli", Some("gpt-test"), &["api.openai.com:443"]);
    s.cohort(&manifest);
    s.policy(&["good", "reviewer-cli"], &[("openai", "gpt-test", None)]);
    let host_file = s.host_file(&["good"], &[]);

    let first = s.upgrade(&host_file);
    let doc = document(&first);
    assert_eq!(doc["schema"], "maos.preflight-upgrade.v1");
    assert!(doc["authority"].as_str().unwrap().contains("authoritative"));
    assert!(doc["authority"].as_str().unwrap().contains("resolution"));
    let expected = vec![
        // Nothing on this Host uses Ollama: boot only logs the missing registration (R9).
        row(
            "endpoints",
            "provider http://127.0.0.1:11434",
            "provider_endpoint_undeclared",
            "warning",
        ),
        row(
            "members",
            "good",
            "installed_publisher_unanchored",
            "failure",
        ),
        row(
            "workers",
            "reviewer-cli",
            "budget_output_cap_unbounded",
            "warning",
        ),
    ];
    assert_eq!(findings(&doc), expected, "{}", doc["findings"]);
    assert_eq!(first.status.code(), Some(1));
    assert!(fix(&doc, "provider_endpoint_undeclared").contains("provider=http://127.0.0.1:11434"));
    let pin = fix(&doc, "installed_publisher_unanchored");
    assert!(
        pin.contains(&key) && pin.contains(r#""name":"good""#),
        "{pin}"
    );
    assert!(pin.contains("confirm"), "{pin}");
    let cap = fix(&doc, "budget_output_cap_unbounded");
    assert!(
        cap.contains("max_output_tokens") && cap.contains("gpt-test"),
        "{cap}"
    );
    assert_eq!(doc["members"][0]["name"], "good");
    assert_eq!(doc["members"][0]["code"], "installed_publisher_unanchored");

    // The three fixes.
    s.anchor("good", &key);
    s.set("MAOS_OUTBOUND_PRIVATE", "provider=http://127.0.0.1:11434");
    s.policy(
        &["good", "reviewer-cli"],
        &[("openai", "gpt-test", Some(512))],
    );
    let second = s.upgrade(&host_file);
    let doc = document(&second);
    assert!(findings(&doc).is_empty(), "{}", doc["findings"]);
    assert_exit(&second, 0);
    assert_eq!(doc["members"][0]["outcome"], "accepted");
    assert_eq!(doc["workers"][0]["bindings"][0]["output_cap"], true);

    // A booted Host over the same file accepts the same cast and registers Ollama.
    let init = s.command("init", false).arg("--plain").output().unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let stderr_path = s.path("serve.stderr");
    let mut serve = s
        .command("serve", false)
        .arg("--config")
        .arg(&host_file)
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&stderr_path).unwrap())
        .spawn()
        .expect("maos serve");
    let log_path = s.path("home/.maos/audit/transparency.sqlite");
    let until = Instant::now() + Duration::from_secs(240);
    let outcome = loop {
        let rows = TransparencyLogAdapter::open_read_only(&log_path)
            .ok()
            .and_then(|log| log.query_frames(FrameFilter::default()).ok())
            .unwrap_or_default();
        let launched = rows.iter().find(|row| row.intent == "launch.good:accepted");
        if launched.is_some() {
            break rows
                .iter()
                .map(|row| row.intent.clone())
                .collect::<Vec<_>>();
        }
        if Instant::now() >= until || serve.try_wait().unwrap().is_some() {
            let _ = serve.kill();
            let _ = serve.wait();
            panic!(
                "boot did not accept the member:\n{}",
                std::fs::read_to_string(&stderr_path).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let _ = serve.kill();
    let _ = serve.wait();
    assert!(
        !outcome
            .iter()
            .any(|intent| intent.contains("provider_endpoint_undeclared")),
        "boot registered Ollama as the report said it would: {outcome:?}"
    );
}

/// AC5, AC6 — a manifest cast member is judged in boot order after the installed ones, and a pin
/// computed over the old Ollama default is refused with the pin over the new default as its fix.
#[test]
fn a_manifest_member_with_the_old_default_pin_gets_the_recomputed_pin() {
    if no_dns() {
        return;
    }
    use sha2::{Digest, Sha256};
    let mut s = Scratch::new();
    s.install("good", 0x81, "", true);
    s.set("MAOS_OUTBOUND_PRIVATE", "provider=http://127.0.0.1:11434");
    s.policy(&["good", "legacy"], &[]);
    let old = hex::encode(Sha256::digest(b"http://localhost:11434"));
    let new = hex::encode(Sha256::digest(b"http://127.0.0.1:11434"));
    let manifest = s.path("legacy.toml");
    std::fs::write(
        &manifest,
        host::manifest(
            "legacy",
            &format!(
                "[capabilities.required.provider]\ncomplete = [\"ollama\"]\n\
                 [providers.primary]\nid = \"ollama\"\nprovider_endpoint_pin = \"{old}\"\n"
            ),
        ),
    )
    .unwrap();
    let host_file = s.host_file(&["good"], &[&manifest]);
    let output = s.upgrade(&host_file);
    let doc = document(&output);
    let names: Vec<&str> = doc["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| member["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["good", manifest.to_str().unwrap()],
        "installed, then manifest"
    );
    let legacy = &doc["members"][1];
    assert_eq!(legacy["source"], "manifest");
    assert_eq!(legacy["outcome"], "refused");
    assert_eq!(legacy["code"], "endpoint_pin_mismatch");
    assert_eq!(codes(&doc), ["endpoint_pin_mismatch"]);
    let line = fix(&doc, "endpoint_pin_mismatch");
    assert!(line.contains(&new) && !line.contains(&old), "{line}");
    assert!(line.contains("http://127.0.0.1:11434"), "{line}");
    assert_exit(&output, 1);
}

/// R8 — with an explicit `MAOS_OLLAMA_URL` the stale-pin fix is the pin over that value, which is
/// what admission compares; following it clears the finding.
#[test]
fn the_old_default_pin_fix_follows_an_explicit_ollama_url() {
    if no_dns() {
        return;
    }
    use sha2::{Digest, Sha256};
    const URL: &str = "https://ollama.internal.example:11434";
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", URL);
    s.set("MAOS_OUTBOUND_PRIVATE", "provider=http://127.0.0.1:11434");
    s.policy(&["legacy"], &[]);
    let old = hex::encode(Sha256::digest(b"http://localhost:11434"));
    let default = hex::encode(Sha256::digest(b"http://127.0.0.1:11434"));
    let explicit = hex::encode(Sha256::digest(URL.as_bytes()));
    let manifest = s.path("legacy.toml");
    let write = |pin: &str| {
        std::fs::write(
            &manifest,
            host::manifest(
                "legacy",
                &format!(
                    "[capabilities.required.provider]\ncomplete = [\"ollama\"]\n\
                     [providers.primary]\nid = \"ollama\"\nprovider_endpoint_pin = \"{pin}\"\n"
                ),
            ),
        )
        .unwrap();
    };
    write(&old);
    let host_file = s.host_file(&[], &[&manifest]);
    let doc = document(&s.upgrade(&host_file));
    let line = fix(&doc, "endpoint_pin_mismatch");
    assert!(line.contains(&explicit), "{line}");
    assert!(!line.contains(&default) && !line.contains(&old), "{line}");
    assert!(
        !line.contains("ollama.internal"),
        "the value is not shown: {line}"
    );
    // Following the fix clears the finding.
    write(&explicit);
    let doc = document(&s.upgrade(&host_file));
    assert!(
        !codes(&doc).contains(&"endpoint_pin_mismatch".to_owned()),
        "{}",
        doc["findings"]
    );
}

/// R8 — a manifest member is never told to run `--installed <path>`: a path names no installed
/// Spirit, and the report is the only judge of a manifest member.
#[test]
fn a_manifest_members_gate_refusal_does_not_point_at_installed() {
    if no_dns() {
        return;
    }
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    let manifest = s.path("ollama-member.toml");
    std::fs::write(
        &manifest,
        host::manifest(
            "ollama-member",
            "[consent.recall]\nstranger-spirit = \"header_only\"\n",
        ),
    )
    .unwrap();
    s.policy(&["ollama-member"], &[]);
    let doc = document(&s.upgrade(&s.host_file(&[], &[&manifest])));
    let member = &doc["members"][0];
    assert_eq!(member["source"], "manifest");
    let code = member["code"].as_str().unwrap();
    let line = fix(&doc, code);
    assert!(!line.contains("--installed"), "{line}");
    assert!(line.contains("--upgrade"), "{line}");
}

/// R8 — a schema-1 Worker is never budgeted by an entry (the gate does not read the policy for
/// it): its fix names the schema-2 identity, and offers the switch only where it is refused.
#[test]
fn a_schema1_workers_fix_does_not_offer_a_budget_entry_alone() {
    if no_dns() {
        return;
    }
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    let manifest = s.worker("legacy-cli", None, &[]);
    let text = std::fs::read_to_string(&manifest).unwrap().replace(
        "manifest_schema_version = 2\nclass_name = \"legacy-cli\"\nclass_version = \"1.0.0\"\n",
        "manifest_schema_version = 1\n",
    );
    std::fs::write(&manifest, text).unwrap();
    s.cohort(&manifest);
    let host_file = s.host_file(&[], &[]);
    let doc = document(&s.upgrade(&host_file));
    let line = fix(&doc, "unbudgeted");
    assert!(line.contains("manifest_schema_version = 2"), "{line}");
    assert!(line.contains("class_name"), "{line}");
    assert!(!line.contains("\"cli_wrapper.schema1\""), "{line}");
    assert!(!line.contains("budget_refusal = \"warn\""), "{line}");

    s.policy(&["cli_wrapper.schema1"], &[]);
    s.set("MAOS_BUDGET_REFUSAL", "refuse");
    let doc = document(&s.upgrade(&host_file));
    let line = fix(&doc, "budget_absent");
    assert!(line.contains("manifest_schema_version = 2"), "{line}");
    assert!(line.contains("budget_refusal = \"warn\""), "{line}");
}

/// AC7, AC8, AC9 — a configured endpoint is judged by the rule boot applies: an undeclared
/// loopback answer is a failure with the exact declaration, a flag or a declaration admits it, a
/// name over plain `http` gets a fix that is not a declaration.
#[test]
fn an_endpoint_boot_would_refuse_is_a_failure_and_one_it_would_admit_is_not() {
    if no_dns() {
        return;
    }
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set("MAOS_KMS_ENDPOINT", "https://127.0.0.1:8443");
    let host_file = s.host_file(&[], &[]);
    let output = s.upgrade(&host_file);
    let doc = document(&output);
    assert_eq!(
        codes(&doc),
        ["outbound_loopback_refused"],
        "{}",
        doc["findings"]
    );
    assert_eq!(findings(&doc)[0].1, "kms https://127.0.0.1:8443");
    assert!(fix(&doc, "outbound_loopback_refused").starts_with("kms=https://127.0.0.1:8443"));
    assert_exit(&output, 1);

    // The existing flag keeps its meaning; so does a declaration.
    for (name, value) in [
        ("MAOS_KMS_ALLOW_PRIVATE", "1"),
        ("MAOS_OUTBOUND_PRIVATE", "kms=https://127.0.0.1:8443"),
    ] {
        let mut admitted = Scratch::new();
        admitted.set("MAOS_OLLAMA_URL", "skip");
        admitted.set("MAOS_KMS_ENDPOINT", "https://127.0.0.1:8443");
        admitted.set(name, value);
        let doc = document(&admitted.upgrade(&admitted.host_file(&[], &[])));
        assert_eq!(
            codes(&doc),
            Vec::<String>::new(),
            "{name}: {}",
            doc["findings"]
        );
        let row = doc["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["class"] == "kms")
            .unwrap();
        assert_eq!(row["outcome"], "admitted");
    }

    // The OTLP flag is exactly `1`: the rule moved out of the binary-only module with its meaning.
    for (value, admitted) in [("1", true), ("true", false)] {
        let mut s = Scratch::new();
        s.set("MAOS_OLLAMA_URL", "skip");
        s.set("MAOS_OTLP_ENDPOINT", "https://127.0.0.1:4318");
        s.set("MAOS_OTLP_ALLOW_PRIVATE", value);
        let doc = document(&s.upgrade(&s.host_file(&[], &[])));
        assert_eq!(
            codes(&doc).is_empty(),
            admitted,
            "{value}: {}",
            doc["findings"]
        );
    }

    // AC9: a name over plain http cannot be declared.
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "http://localhost:11434");
    let doc = document(&s.upgrade(&s.host_file(&[], &[])));
    assert_eq!(
        codes(&doc),
        ["outbound_http_refused"],
        "{}",
        doc["findings"]
    );
    let line = fix(&doc, "outbound_http_refused");
    assert!(
        !line.contains("outbound_private") && !line.contains("provider="),
        "{line}"
    );
    assert!(line.contains("127.0.0.1"), "{line}");
}

/// AC11, AC12 — an unreadable stream source is a failure naming its setting, and each Worker
/// grant destination is judged in class `worker_egress`.
#[test]
fn an_unreadable_source_is_a_failure_and_worker_grants_are_judged() {
    if no_dns() {
        return;
    }
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set(
        "MAOS_COHORT_DAEMON_CONFIG",
        s.path("missing.toml").display().to_string(),
    );
    let output = s.upgrade(&s.host_file(&[], &[]));
    let doc = document(&output);
    assert_eq!(
        codes(&doc),
        ["report_source_unreadable"],
        "{}",
        doc["findings"]
    );
    assert_eq!(findings(&doc)[0].1, "MAOS_COHORT_DAEMON_CONFIG");
    assert_exit(&output, 1);

    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set(
        "MAOS_HOST_GRANTS",
        s.path("no-grants.toml").display().to_string(),
    );
    let doc = document(&s.upgrade(&s.host_file(&[], &[])));
    assert_eq!(codes(&doc), ["report_source_unreadable"]);
    assert_eq!(findings(&doc)[0].1, "MAOS_HOST_GRANTS");

    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.worker("reviewer-cli", None, &["10.1.1.1:443", "127.0.0.1:8080"]);
    let doc = document(&s.upgrade(&s.host_file(&[], &[])));
    let subjects: Vec<(String, String)> = findings(&doc)
        .into_iter()
        .map(|(_, subject, code, _)| (subject, code))
        .collect();
    let expected: Vec<(String, String)> = [
        (
            "worker_egress https://10.1.1.1:443",
            "outbound_private_refused",
        ),
        (
            "worker_egress http://127.0.0.1:8080",
            "outbound_loopback_refused",
        ),
    ]
    .iter()
    .map(|(subject, code)| ((*subject).to_owned(), (*code).to_owned()))
    .collect();
    assert_eq!(subjects, expected, "{}", doc["findings"]);
    let lines: Vec<_> = doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["fix"].as_str().unwrap())
        .collect();
    assert!(
        lines[0].starts_with("worker_egress=https://10.1.1.1:443"),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].starts_with("worker_egress=http://127.0.0.1:8080"),
        "{}",
        lines[1]
    );
}

/// AC13, AC14 — a budgeted Worker's missing binding, unpriced model and uncapped row, each with
/// the code its calls would be refused with.
#[test]
fn a_budgeted_workers_binding_and_price_row_are_checked() {
    if no_dns() {
        return;
    }
    let case = |binding: Option<&str>, prices: &[(&str, &str, Option<u64>)]| {
        let mut s = Scratch::new();
        s.set("MAOS_OLLAMA_URL", "skip");
        let manifest = s.worker("reviewer-cli", binding, &["api.openai.com:443"]);
        s.cohort(&manifest);
        s.policy(&["reviewer-cli"], prices);
        let doc = document(&s.upgrade(&s.host_file(&[], &[])));
        let found = findings(&doc);
        (
            codes(&doc),
            found
                .into_iter()
                .map(|(section, ..)| section)
                .collect::<Vec<_>>(),
            doc,
        )
    };
    let (found, sections, doc) = case(None, &[]);
    assert_eq!(found, ["budget_model_unbound"], "{}", doc["findings"]);
    assert_eq!(sections, ["workers"]);
    assert!(fix(&doc, "budget_model_unbound").contains("[grant.egress_models]"));
    let (found, _, doc) = case(Some("gpt-test"), &[("openai", "other-model", Some(1))]);
    assert_eq!(found, ["budget_unpriced"], "{}", doc["findings"]);
    let (found, ..) = case(Some("gpt-test"), &[("openai", "gpt-test", Some(1))]);
    assert!(found.is_empty());
    // An unbudgeted Worker is a subject, not a price-row question.
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    let manifest = s.worker("reviewer-cli", None, &["api.openai.com:443"]);
    s.cohort(&manifest);
    let doc = document(&s.upgrade(&s.host_file(&[], &[])));
    assert_eq!(codes(&doc), ["unbudgeted"], "{}", doc["findings"]);
    assert_eq!(doc["workers"][0]["budgeted"], false);
}

/// AC15 — every subject the Host starts with no budget entry is listed: a warning under `warn`
/// (exit 0), a failure `budget_absent` under `refuse` (exit 1); a schema-1 Worker is the fixed
/// subject.
#[test]
fn every_unbudgeted_subject_is_listed_as_the_switch_rules() {
    if no_dns() {
        return;
    }
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.install("good", 0x81, "", true);
    let manifest = s.worker("reviewer-cli", None, &[]);
    s.cohort(&manifest);
    let host_file = s.host_file(&["good"], &[]);
    let output = s.upgrade(&host_file);
    let doc = document(&output);
    let found = findings(&doc);
    let subjects: Vec<_> = found
        .iter()
        .map(|(_, subject, code, severity)| (subject.as_str(), code.as_str(), severity.as_str()))
        .collect();
    assert_eq!(
        subjects,
        [
            ("good", "unbudgeted", "warning"),
            ("reviewer-cli", "unbudgeted", "warning")
        ],
        "{}",
        doc["findings"]
    );
    assert_exit(&output, 0);

    s.policy(&["someone-else"], &[]);
    s.set("MAOS_BUDGET_REFUSAL", "refuse");
    let output = s.upgrade(&host_file);
    let doc = document(&output);
    let found = findings(&doc);
    assert!(
        found
            .iter()
            .all(|(section, .., severity)| section == "subjects"
                || section == "members" && severity == "failure"),
        "{found:?}"
    );
    let absent: Vec<_> = found
        .iter()
        .filter(|(_, _, code, _)| code == "budget_absent")
        .map(|(_, subject, ..)| subject.as_str())
        .collect();
    assert_eq!(absent, ["good", "reviewer-cli"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(doc["subjects"][0]["standing"], "refused");
}

/// Review patch 1 (AC7) — two MCP servers that share one URL and differ in their private-access
/// flag are two rows with two verdicts, each judged by its own server's policy.
#[test]
fn two_mcp_servers_on_one_url_are_judged_each_by_its_own_flag() {
    if no_dns() {
        return;
    }
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    for stem in ["WEB", "ARXIV"] {
        s.set(&format!("MAOS_MCP_{stem}_URI"), "https://127.0.0.1:8443");
    }
    s.set("MAOS_MCP_WEB_ALLOW_PRIVATE", "1");
    let output = s.upgrade(&s.host_file(&[], &[]));
    let doc = document(&output);
    let rows: Vec<(String, String)> = doc["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["class"] == "mcp")
        .map(|row| {
            (
                row["endpoint"].as_str().unwrap().to_owned(),
                row["outcome"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "https://127.0.0.1:8443 (MCP server WEB)".to_owned(),
                "admitted".to_owned()
            ),
            (
                "https://127.0.0.1:8443 (MCP server ARXIV)".to_owned(),
                "refused".to_owned()
            ),
        ],
        "{}",
        doc["endpoints"]
    );
    assert_eq!(
        codes(&doc),
        ["outbound_loopback_refused"],
        "{}",
        doc["findings"]
    );
    assert!(findings(&doc)[0].1.contains("ARXIV"));
    assert_exit(&output, 1);
}

/// Review patch 2 (AC2, INV-5) — a refused value in an operator file never reaches the report:
/// a credential-looking `permitted_tier` is reported by its location only.
#[test]
fn a_value_refused_in_the_grants_file_is_never_echoed_into_the_report() {
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    let grants = s.path("grants.toml");
    std::fs::write(
        &grants,
        "[[grant]]\nattested_image = \"codex\"\nsigning_key_id = \"OpenAI\"\n\
         permitted_tier = \"sk-CANARY-0123456789abcdef\"\n",
    )
    .unwrap();
    s.set("MAOS_HOST_GRANTS", grants.display().to_string());
    let output = s.upgrade(&s.host_file(&[], &[]));
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!all.contains("CANARY"), "the refused value leaked: {all}");
    let doc = document(&output);
    let finding = doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["code"] == "report_source_unreadable" && f["subject"] == "MAOS_HOST_GRANTS")
        .unwrap_or_else(|| panic!("no source finding: {}", doc["findings"]));
    assert!(
        finding["fix"]
            .as_str()
            .unwrap()
            .contains("grant[0].permitted_tier"),
        "the field location is named: {finding}"
    );
}

/// Review patch 3 (AC14, AC15) — every named Worker is validated as launch validates it, whether
/// or not the budget policy names it; only the binding and price-row checks need a budget entry.
#[test]
fn an_unbudgeted_worker_that_launch_would_refuse_is_reported_unusable() {
    if no_dns() {
        return;
    }
    for (edit, why) in [
        (
            "command = \"codex\"",
            "command = \"no-such-worker-cli-35-8\"",
        ),
        ("recovery_policy", "bogus_key = 1\nrecovery_policy"),
    ] {
        let mut s = Scratch::new();
        s.set("MAOS_OLLAMA_URL", "skip");
        let manifest = s.worker("reviewer-cli", None, &["api.openai.com:443"]);
        let text = std::fs::read_to_string(&manifest)
            .unwrap()
            .replacen(edit, why, 1);
        std::fs::write(&manifest, text).unwrap();
        s.cohort(&manifest);
        // No budget policy: under `warn` the Worker is merely unbudgeted, and still refused.
        let output = s.upgrade(&s.host_file(&[], &[]));
        let doc = document(&output);
        assert_eq!(
            codes(&doc),
            ["worker_manifest_unusable", "unbudgeted"],
            "{why}: {}",
            doc["findings"]
        );
        assert_exit(&output, 1);
    }
}

// ─────────────────────────────────────────────────────────────────────────────────────────────
// Epic 35 retrospective fixes: nothing from an operator file is echoed (S1) and the report agrees
// with boot (R1–R7, R9).
// ─────────────────────────────────────────────────────────────────────────────────────────────

fn finding<'a>(doc: &'a serde_json::Value, code: &str) -> &'a serde_json::Value {
    doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["code"] == code)
        .unwrap_or_else(|| panic!("no finding {code} in {}", doc["findings"]))
}

fn severity_of(doc: &serde_json::Value, code: &str) -> String {
    finding(doc, code)["severity"].as_str().unwrap().to_owned()
}

/// `maos init`, then `maos serve --config <host_file>` until it exits (killed after the bound):
/// the exit status and what it wrote to stderr.
fn serve_to_exit(s: &Scratch, host_file: &Path) -> (Option<i32>, String) {
    let stderr_path = s.path("serve-exit.stderr");
    let mut serve = s
        .command("serve", false)
        .arg("--config")
        .arg(host_file)
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&stderr_path).unwrap())
        .spawn()
        .expect("maos serve");
    let until = Instant::now() + Duration::from_secs(240);
    let status = loop {
        if let Some(status) = serve.try_wait().unwrap() {
            break status.code();
        }
        if Instant::now() >= until {
            let _ = serve.kill();
            let _ = serve.wait();
            panic!(
                "serve did not exit:\n{}",
                std::fs::read_to_string(&stderr_path).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    (status, std::fs::read_to_string(&stderr_path).unwrap())
}

fn init(s: &Scratch) {
    let init = s.command("init", false).arg("--plain").output().unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
}

fn assert_no_canary(output: &Output, canary: &str) {
    for (name, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
        assert!(
            !String::from_utf8_lossy(bytes).contains(canary),
            "{name} carries {canary}: {}",
            String::from_utf8_lossy(bytes)
        );
    }
}

/// S1 — a malformed operator file is reported as a fixed reason and a position. The line holds a
/// credential in a registry URI; neither the report nor boot's stderr carries it.
#[test]
fn a_malformed_operator_file_is_never_echoed_by_the_report_or_by_boot() {
    let s = Scratch::new();
    init(&s);
    std::fs::write(
        s.path("home/.config/maos/operator.toml"),
        "[registry]\nuri = \"https://user:CANARY-s3cret@reg.example/mcp\" trailing\n",
    )
    .unwrap();
    let host_file = s.host_file(&[], &[]);
    let output = s.upgrade(&host_file);
    assert_no_canary(&output, "CANARY");
    assert_no_canary(&output, "s3cret");
    let doc = document(&output);
    let unusable = finding(&doc, "report_source_unreadable");
    assert_eq!(unusable["subject"], "operator registry configuration");
    let fix = unusable["fix"].as_str().unwrap();
    assert!(fix.contains("not valid TOML at line 2, column"), "{fix}");
    assert_exit(&output, 1);

    // Boot reads the same file with the same function and gives the same fixed reason.
    let (status, stderr) = serve_to_exit(&s, &host_file);
    assert_ne!(status, Some(0), "{stderr}");
    assert!(
        !stderr.contains("CANARY") && !stderr.contains("s3cret"),
        "{stderr}"
    );
    assert!(stderr.contains("not valid TOML at line 2"), "{stderr}");

    // A value of the wrong type is a fixed reason too, never the value.
    std::fs::write(
        s.path("home/.config/maos/operator.toml"),
        "[registry]\nuri = 'https://reg.example/mcp'\ndevelopment_http = \"CANARY-s3cret\"\n",
    )
    .unwrap();
    let output = s.upgrade(&host_file);
    assert_no_canary(&output, "CANARY");
    assert!(
        finding(&document(&output), "report_source_unreadable")["fix"]
            .as_str()
            .unwrap()
            .contains("wrong type")
    );
}

/// S1 — the Host file's own parse failure is a fixed reason and a position as well.
#[test]
fn a_malformed_host_file_is_never_echoed() {
    let s = Scratch::new();
    let path = s.path("host.toml");
    std::fs::write(
        &path,
        "[host]\noutbound_private = \"provider=https://user:CANARY-s3cret@x.example\" junk\n",
    )
    .unwrap();
    let output = s.upgrade(&path);
    assert_eq!(output.status.code(), Some(78));
    assert_no_canary(&output, "CANARY");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("host_config_parse"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// R1 — a declared loopback registry without `[registry] development_http` is a finding with the
/// fix, and `serve` refuses it (exit 1).
#[test]
fn a_declared_loopback_registry_needs_the_development_opt_in_and_serve_agrees() {
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set("MAOS_REGISTRY_URI", "http://127.0.0.1:8080/mcp");
    s.set("MAOS_OUTBOUND_PRIVATE", "registry=http://127.0.0.1:8080");
    std::fs::write(
        s.path("home/.config/maos/operator.toml"),
        "[registry]\nallow_unsigned_local = true\n",
    )
    .unwrap();
    init(&s);
    let host_file = s.host_file(&[], &[]);
    let output = s.upgrade(&host_file);
    let doc = document(&output);
    assert_eq!(
        severity_of(&doc, "registry_configuration_refused"),
        "failure"
    );
    let line = fix(&doc, "registry_configuration_refused");
    assert!(line.contains("development_http = true"), "{line}");
    assert_exit(&output, 1);
    let (status, stderr) = serve_to_exit(&s, &host_file);
    assert_eq!(status, Some(1), "{stderr}");
    assert!(
        stderr.contains("HTTP requires explicit development opt-in"),
        "{stderr}"
    );

    // The fix clears the finding.
    std::fs::write(
        s.path("home/.config/maos/operator.toml"),
        "[registry]\ndevelopment_http = true\n",
    )
    .unwrap();
    let doc = document(&s.upgrade(&host_file));
    assert!(
        !codes(&doc).contains(&"registry_configuration_refused".to_owned()),
        "{}",
        doc["findings"]
    );
}

/// R3 — a static MCP server's invalid allow-private flag is reported with boot's refusal code and
/// the setting, as a failure (boot fails the run on it), not replaced by a strict policy.
#[test]
fn an_invalid_mcp_policy_flag_is_reported_with_boots_code_and_setting() {
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set("MAOS_MCP_WEB_URI", "https://mcp.example:8443");
    s.set("MAOS_MCP_WEB_ALLOW_PRIVATE", "maybe");
    let output = s.upgrade(&s.host_file(&[], &[]));
    let doc = document(&output);
    let found = finding(&doc, "mcp_static_allow_private_invalid");
    assert_eq!(found["severity"], "failure");
    assert_eq!(
        found["subject"],
        "MAOS_MCP_WEB_ALLOW_PRIVATE (MCP server WEB)"
    );
    assert!(found["fix"]
        .as_str()
        .unwrap()
        .contains("1, true, 0 or false"));
    assert_exit(&output, 1);
}

/// R4 — a cohort peer the transport cannot dial (a name, not a socket address) is a finding.
#[test]
fn a_cohort_peer_that_is_a_name_is_refused_as_the_transport_refuses_it() {
    let s = Scratch::new();
    let config = s.path("cohort-peers.toml");
    std::fs::write(
        &config,
        "[[peers]]\nendpoint = \"tls://peer.example:7443\"\n",
    )
    .unwrap();
    let mut s = s;
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set("MAOS_COHORT_DAEMON_CONFIG", config.display().to_string());
    let output = s.upgrade(&s.host_file(&[], &[]));
    let doc = document(&output);
    let found = finding(&doc, "outbound_url_invalid");
    assert_eq!(found["severity"], "failure");
    assert!(found["subject"].as_str().unwrap().starts_with("cohort"));
    assert_exit(&output, 1);
}

/// R5 — a malformed SIEM or collective-store setting is a finding; the credential in the
/// connection string is not printed.
#[test]
fn a_malformed_siem_or_postgres_setting_is_a_finding_and_never_echoed() {
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set("MAOS_SIEM_ENDPOINT", "bad host:6514");
    s.set(
        "MAOS_LOOM_POSTGRES",
        "host=db.example port=notaport password=CANARY-pw dbname=loom",
    );
    let output = s.upgrade(&s.host_file(&[], &[]));
    assert_no_canary(&output, "CANARY");
    let doc = document(&output);
    let subjects: Vec<String> = findings(&doc)
        .into_iter()
        .filter(|(_, _, code, _)| code == "outbound_url_invalid")
        .map(|(_, subject, _, _)| subject)
        .collect();
    assert_eq!(subjects.len(), 2, "{}", doc["findings"]);
    assert!(subjects.iter().any(|subject| subject.starts_with("siem")));
    assert!(subjects
        .iter()
        .any(|subject| subject.starts_with("postgres")));
    assert_exit(&output, 1);
}

/// R7 — with the encrypted-file secrets backend and an undeclared KMS endpoint, `--upgrade`
/// reports the KMS finding with its fix and goes on; `maos preflight` without `--upgrade` still
/// refuses the backend.
#[test]
fn the_encrypted_file_backend_does_not_hide_the_kms_finding() {
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    s.set("MAOS_SECRETS_BACKEND", "encrypted-file");
    s.set("MAOS_KMS_ENDPOINT", "https://10.0.0.9:8443");
    let host_file = s.host_file(&[], &[]);
    let output = s.upgrade(&host_file);
    let doc = document(&output);
    assert!(
        fix(&doc, "outbound_private_refused").starts_with("kms=https://10.0.0.9:8443"),
        "{}",
        doc["findings"]
    );
    // Boot reads no environment key beside the encrypted store: the credential-dependent verdicts
    // are not given, as a failure, so the exit is never a clean 0.
    assert_eq!(
        severity_of(&doc, "report_secrets_backend_unread"),
        "failure"
    );
    assert!(!fix(&doc, "report_secrets_backend_unread").contains("plain preflight"));
    assert!(!codes(&doc).contains(&"secrets_backend_requires_kms".to_owned()));
    assert_exit(&output, 1);

    // No KMS at all: boot exits 78; the report says so as a failure with the fix.
    let mut bare = Scratch::new();
    bare.set("MAOS_OLLAMA_URL", "skip");
    bare.set("MAOS_SECRETS_BACKEND", "encrypted-file");
    let output = bare.upgrade(&bare.host_file(&[], &[]));
    let doc = document(&output);
    assert_eq!(severity_of(&doc, "secrets_backend_requires_kms"), "failure");
    assert!(fix(&doc, "secrets_backend_requires_kms").contains("MAOS_KMS_MASTER_KEY"));
    assert_exit(&output, 1);

    // An environment key is not counted: live mode is not claimed to fail, nor to pass.
    let mut live = Scratch::new();
    live.set("MAOS_SECRETS_BACKEND", "encrypted-file");
    live.set("MAOS_KMS_ENDPOINT", "https://10.0.0.9:8443");
    let host = live.path("live-host.toml");
    std::fs::write(&host, "[host]\ninference_mode = 'live'\n").unwrap();
    let output = live.upgrade(&host);
    let doc = document(&output);
    assert!(!codes(&doc).contains(&"inference_live_provider_unavailable".to_owned()));
    assert_eq!(
        severity_of(&doc, "report_secrets_backend_unread"),
        "failure"
    );
    assert_exit(&output, 1);

    let plain = s
        .command("preflight", true)
        .arg("--config")
        .arg(&host_file)
        .output()
        .unwrap();
    assert_exit(&plain, 2);
}

/// R9 — the undeclared Ollama default is a warning, and a failure only when something on this Host
/// uses Ollama: a cast member naming it, a setting selecting it, or live inference with no other
/// provider. Boot is unchanged (it logs the row either way).
#[test]
fn the_undeclared_ollama_default_is_a_failure_only_where_ollama_is_used() {
    const CODE: &str = "provider_endpoint_undeclared";
    // Nothing uses it.
    let s = Scratch::new();
    let output = s.upgrade(&s.host_file(&[], &[]));
    let doc = document(&output);
    assert_eq!(severity_of(&doc, CODE), "warning");
    assert!(fix(&doc, CODE).contains("nothing on this Host uses Ollama"));

    // A cast member names the ollama provider.
    let mut s = Scratch::new();
    let manifest = s.path("ollama-member.toml");
    std::fs::write(
        &manifest,
        host::manifest(
            "ollama-member",
            "[capabilities.required.provider]\ncomplete = [\"ollama\"]\n\
             [providers.primary]\nid = \"ollama\"\n",
        ),
    )
    .unwrap();
    s.policy(&["ollama-member"], &[]);
    let doc = document(&s.upgrade(&s.host_file(&[], &[&manifest])));
    assert_eq!(severity_of(&doc, CODE), "failure");
    assert!(fix(&doc, CODE).contains("a cast member names the ollama provider"));

    // A setting selects it.
    let mut s = Scratch::new();
    s.set("MAOS_DEFAULT_PROVIDER", "ollama");
    let output = s.upgrade(&s.host_file(&[], &[]));
    let doc = document(&output);
    assert_eq!(severity_of(&doc, CODE), "failure");
    assert!(fix(&doc, CODE).contains("MAOS_DEFAULT_PROVIDER"));
    assert_exit(&output, 1);

    // Live inference with no other provider: boot would refuse the live mode.
    let s = Scratch::new();
    let live = s.path("live-host.toml");
    std::fs::write(&live, "[host]\ninference_mode = 'live'\n").unwrap();
    let output = s.upgrade(&live);
    let doc = document(&output);
    assert_eq!(severity_of(&doc, CODE), "failure");
    assert!(fix(&doc, CODE).contains("live inference mode has no other provider"));
    assert_exit(&output, 1);

    // The same live Host with Ollama switched off is boot's own refusal, named as such.
    let mut s = Scratch::new();
    s.set("MAOS_OLLAMA_URL", "skip");
    let live = s.path("live-host.toml");
    std::fs::write(&live, "[host]\ninference_mode = 'live'\n").unwrap();
    let doc = document(&s.upgrade(&live));
    assert_eq!(
        severity_of(&doc, "inference_live_provider_unavailable"),
        "failure"
    );
    assert!(!codes(&doc).contains(&CODE.to_owned()));
}

/// A wrong-typed value in `[host.a2a]` or `[host.remote_door]` (a credential pasted into the
/// wrong key) is refused by name, never quoted, in the report's stderr and in boot's.
#[test]
fn a_wrong_typed_a2a_or_remote_door_value_is_never_echoed() {
    for (label, table) in [
        (
            "a2a",
            "[host.a2a]\noutbound_allow_private = \"CANARY-s3cret\"\n",
        ),
        (
            "door",
            "[host.remote_door]\nbind = '127.0.0.1:1'\ntls_cert = 'c'\ntls_key = 'k'\n\
             [host.remote_door.limits]\nconnections = \"CANARY-s3cret\"\n",
        ),
    ] {
        let s = Scratch::new();
        let host_file = s.path("host.toml");
        std::fs::write(
            &host_file,
            format!("[host]\ninference_mode = 'replay'\n\n{table}"),
        )
        .unwrap();
        let output = s.upgrade(&host_file);
        assert_eq!(output.status.code(), Some(78), "{label}");
        assert_no_canary(&output, "CANARY");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("host_config_"), "{label}: {stderr}");
        // Boot reads the same file with the same function.
        init(&s);
        let (status, stderr) = serve_to_exit(&s, &host_file);
        assert_eq!(status, Some(78), "{label}: {stderr}");
        assert!(!stderr.contains("CANARY"), "{label}: {stderr}");
    }
}

// ── Story 36.5: the retention floor in the upgrade report ───────────────────

/// E36-REQ-43 (OD-4 A): a Host file with `audit_keep_days = 90`, or a held `MAOS_AUDIT_KEEP_DAYS`
/// below the floor, is a failure finding with its fix, first in the list, and the report's exit is
/// non-zero; a file at 184 or with no key lists none. Boot refuses the same file with exit 78.
///
/// PLANTED RED: drop the finding from `upgrade_report::build`: the report lists nothing for
/// `audit_keep_days` and this test fails.
#[test]
fn an_audit_keep_days_below_the_floor_is_a_failure_finding_with_its_fix() {
    const CODE: &str = "audit_keep_days_below_floor";
    let write = |s: &Scratch, name: &str, keep: Option<&str>| {
        let path = s.path(name);
        let key = keep.map_or(String::new(), |value| {
            format!("audit_keep_days = {value}\n")
        });
        std::fs::write(&path, format!("[host]\ninference_mode = 'replay'\n{key}")).unwrap();
        path
    };
    // The file at 90 (and 183): a failure finding, exit 1, listed before every other finding.
    for value in ["90", "183"] {
        let s = Scratch::new();
        let host_file = write(&s, "host.toml", Some(value));
        let output = s.upgrade(&host_file);
        assert_exit(&output, 1);
        let doc = document(&output);
        assert_eq!(severity_of(&doc, CODE), "failure", "{value}");
        let fix = fix(&doc, CODE);
        assert!(
            fix.contains("184") && fix.contains("audit_keep_days"),
            "the fix names the key and the floor: {fix}"
        );
        assert_eq!(
            codes(&doc)[0],
            CODE,
            "it sorts with the failures at the head"
        );
        // Boot refuses the same file, with the same code.
        init(&s);
        let (status, stderr) = serve_to_exit(&s, &host_file);
        assert_eq!(status, Some(78), "{value}: {stderr}");
        assert!(stderr.contains("host_config_setting"), "{stderr}");
    }
    // The environment: a fine file and a held variable below the floor.
    {
        let mut s = Scratch::new();
        s.set("MAOS_AUDIT_KEEP_DAYS", "90");
        let host_file = write(&s, "host.toml", Some("365"));
        let output = s.upgrade(&host_file);
        assert_exit(&output, 1);
        assert_eq!(severity_of(&document(&output), CODE), "failure");
    }
    // 184 and unset list none.
    for keep in [Some("184"), None] {
        let s = Scratch::new();
        let host_file = write(&s, "host.toml", keep);
        let output = s.upgrade(&host_file);
        let doc = document(&output);
        assert!(
            !codes(&doc).iter().any(|code| code == CODE),
            "{keep:?}: {:?}",
            codes(&doc)
        );
    }
}
