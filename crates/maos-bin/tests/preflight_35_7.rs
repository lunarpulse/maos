#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host", unix))]
#![forbid(unsafe_code)]

//! Story 35.7 slices 6 and 7 — `maos preflight --config <host.toml>` through the built binary:
//! the Host file is resolved as `maos serve` resolves it, every cast member is judged by the list
//! boot runs, the document is `maos.preflight.v1`, the exit code says the outcome, and the data
//! root and registry root are byte-identical afterwards (a live Host's log stays open beside it).
//! `--package` installs a signed package offline into a scratch root and judges it in its cast
//! member's place, or last.

#[path = "support/launch_host_35_7.rs"]
mod host;

use std::path::{Path, PathBuf};
use std::process::Command;

use host::{echo, signed_crl, signed_package};
use maos_domain::ports::registry::SignedPackage;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_registry::install::install_signed_package_offline;

const SHARED_MEMORY: &[u8] = br#"(component (core module (memory 1 1 shared)))"#;

/// A scratch Host: home, data root, registry root, pins file and CRL directory.
struct Scratch {
    dir: tempfile::TempDir,
    pins: Vec<(String, String)>,
    /// The log a live Host would keep open while preflight reads it.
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
        ] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        let log = TransparencyLogAdapter::open(
            &dir.path().join("home/.maos/audit/transparency.sqlite"),
            1,
        )
        .unwrap();
        Self {
            dir,
            pins: Vec::new(),
            _log: log,
        }
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    fn registry(&self) -> PathBuf {
        self.path("home/.maos/registry")
    }

    /// Install `name` into the Host's registry root; anchor its publisher when `anchored`.
    fn install(&mut self, name: &str, seed: u8, component: &[u8], anchored: bool) -> SignedPackage {
        let (pkg, key) = signed_package(
            &self.path(&format!("work/{name}")),
            name,
            seed,
            "",
            component,
        );
        install_signed_package_offline(&self.registry(), &pkg).expect("the Host installs it");
        if anchored {
            self.pins.push((name.to_owned(), key));
        }
        pkg
    }

    fn host_file(&self, cast: &[&str]) -> PathBuf {
        let spirits: String = cast
            .iter()
            .map(|name| format!("\n[[host.spirits]]\ninstalled = '{name}'\n"))
            .collect();
        let path = self.path("host.toml");
        std::fs::write(&path, format!("[host]\n{spirits}")).unwrap();
        path
    }

    fn pins_file(&self) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let pins: Vec<String> = self
            .pins
            .iter()
            .map(|(name, key)| {
                format!(
                    r#"{{"kind":"spirit","name":"{name}","keys":[{{"algorithm":"ed25519","public_key":"{key}"}}]}}"#
                )
            })
            .collect();
        let path = self.path("pins.json");
        std::fs::write(
            &path,
            format!(r#"{{"version":1,"pins":[{}]}}"#, pins.join(",")),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path
    }

    fn command(&self, binary: &str) -> Command {
        let mut command = Command::new(binary);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.path("home"))
            .env("MAOS_HOME", self.path("home/.maos"))
            .env("XDG_DATA_HOME", self.path("home/.local/share"))
            .env("XDG_CONFIG_HOME", self.path("home/.config"))
            .env("MAOS_PUBLISHER_PINS_FILE", self.pins_file())
            .env("MAOS_CRL_PATH", self.path("crl"));
        command
    }

    fn preflight(&self, args: &[&Path]) -> std::process::Output {
        self.command(env!("CARGO_BIN_EXE_maos"))
            .arg("preflight")
            .args(args)
            .output()
            .expect("maos preflight")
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

fn document(output: &std::process::Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "no document ({error}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn names(doc: &serde_json::Value) -> Vec<String> {
    doc["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| member["name"].as_str().unwrap().to_owned())
        .collect()
}

fn member<'a>(doc: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    doc["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["name"] == name)
        .unwrap_or_else(|| panic!("no member {name} in {doc}"))
}

/// AC11 / AC15 — the cast's installed members in boot order, the document shape, the exit code
/// over every member (none requested) and over the requested one.
#[test]
fn the_cast_is_judged_in_boot_order_and_the_document_and_exit_code_say_the_outcome() {
    let mut s = Scratch::new();
    s.install("good", 0x81, &echo(), true);
    s.install("unpinned", 0x82, &echo(), false);
    let host_file = s.host_file(&["unpinned", "good"]);

    let all = s.preflight(&[Path::new("--config"), &host_file]);
    assert_eq!(all.status.code(), Some(1), "a refused member: exit 1");
    let doc = document(&all);
    assert_eq!(doc["schema"], "maos.preflight.v1");
    assert_eq!(names(&doc), ["unpinned", "good"], "cast order");
    let unpinned = member(&doc, "unpinned");
    assert_eq!(unpinned["outcome"], "refused");
    assert_eq!(unpinned["code"], "installed_publisher_unanchored");
    assert_eq!(
        unpinned["failures"],
        serde_json::json!([{"gate": "publisher_pin", "code": "installed_publisher_unanchored"}])
    );
    assert_eq!(unpinned["requested"], false);
    assert_eq!(unpinned["source"], "cast");
    let good = member(&doc, "good");
    assert_eq!(good["outcome"], "accepted");
    assert_eq!(good["code"], serde_json::Value::Null);
    assert_eq!(good["version"], "1.0.0");
    assert_eq!(good["warnings"], serde_json::json!(["unbudgeted"]));
    assert_eq!(good["failures"], serde_json::json!([]));

    let one = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--installed"),
        Path::new("good"),
    ]);
    assert_eq!(
        one.status.code(),
        Some(0),
        "the requested member is accepted"
    );
    let doc = document(&one);
    assert_eq!(
        names(&doc),
        ["unpinned", "good"],
        "the earlier member is still reported"
    );
    assert_eq!(member(&doc, "good")["requested"], true);
    assert_eq!(member(&doc, "unpinned")["requested"], false);
}

/// AC11 — an installed Spirit outside the cast is judged last when it is asked for by name.
#[test]
fn an_installed_spirit_outside_the_cast_is_judged_last() {
    let mut s = Scratch::new();
    s.install("good", 0x81, &echo(), true);
    s.install("outside", 0x83, &echo(), true);
    let host_file = s.host_file(&["good"]);
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--installed"),
        Path::new("outside"),
    ]);
    assert_eq!(output.status.code(), Some(0));
    let doc = document(&output);
    assert_eq!(names(&doc), ["good", "outside"]);
    assert_eq!(member(&doc, "outside")["source"], "installed");
    assert_eq!(member(&doc, "outside")["requested"], true);
    let missing = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--installed"),
        Path::new("nowhere"),
    ]);
    assert_eq!(
        missing.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

/// AC11 — a Host file `maos serve` refuses is refused by preflight with the same `host_config_*`
/// code and exit 78.
#[test]
fn a_bad_host_file_is_refused_as_serve_refuses_it() {
    let s = Scratch::new();
    let bad = s.path("bad.toml");
    std::fs::write(&bad, "[host]\nnot_a_key = 1\n").unwrap();
    let preflight = s.preflight(&[Path::new("--config"), &bad]);
    let serve = s
        .command(env!("CARGO_BIN_EXE_maos"))
        .args(["serve", "--config"])
        .arg(&bad)
        .output()
        .unwrap();
    assert_eq!(preflight.status.code(), Some(78));
    assert_eq!(serve.status.code(), Some(78));
    let code = |output: &std::process::Output| {
        String::from_utf8_lossy(&output.stderr)
            .split_whitespace()
            .find(|word| word.starts_with("host_config_"))
            .map(|word| word.trim_end_matches(':').to_owned())
    };
    assert!(
        code(&preflight).is_some(),
        "{}",
        String::from_utf8_lossy(&preflight.stderr)
    );
    assert_eq!(code(&preflight), code(&serve));
    assert_eq!(
        s.preflight(&[]).status.code(),
        Some(2),
        "no --config is a usage error"
    );
}

/// AC12 — preflight changes nothing under the data root or registry root, and runs beside a live
/// Host's open log.
#[test]
fn preflight_leaves_the_data_root_and_registry_root_byte_identical() {
    let mut s = Scratch::new();
    s.install("good", 0x81, &echo(), true);
    let host_file = s.host_file(&["good"]);
    let before = s.tree();
    assert!(!before.is_empty());
    let output = s.preflight(&[Path::new("--config"), &host_file]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(s.tree(), before);
}

/// AC6 / AC8 / AC5 — a hold gives `held` (exit 1), a signed list in the CRL directory gives
/// `launch_revoked`, an uncompilable component gives `launch_compile_failed`, and a hold on an
/// uncompilable component is refused, not held.
#[test]
fn a_hold_a_revocation_and_a_compile_failure_give_their_dispositions() {
    let mut s = Scratch::new();
    s.install("held-one", 0x84, &echo(), true);
    s.install("revoked-one", 0x85, &echo(), true);
    s.install("broken-one", 0x86, SHARED_MEMORY, true);
    s.install("held-broken", 0x87, SHARED_MEMORY, true);
    let holds = s.path("holds.json");
    let hold = |name: &str| {
        serde_json::json!({"spirit_id": name, "version": "1.0.0", "origin": "test",
            "cause": "hold", "publisher": null})
    };
    std::fs::write(
        &holds,
        serde_json::json!({"schema_version": 1, "holds": [hold("held-one"), hold("held-broken")]})
            .to_string(),
    )
    .unwrap();
    let (list, anchor) = signed_crl("revoked-one", ">=1.0.0,<2.0.0");
    std::fs::write(s.path("crl/latest.signed.json"), list).unwrap();
    let host_file = s.host_file(&["held-one", "revoked-one", "broken-one", "held-broken"]);
    let output = s
        .command(env!("CARGO_BIN_EXE_maos"))
        .env("MAOS_QUARANTINE_STORE_PATH", &holds)
        .env("MAOS_CRL_TRUST_ANCHOR_PUB_HEX", anchor)
        .args(["preflight", "--config"])
        .arg(&host_file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let doc = document(&output);
    let outcome = |name: &str| {
        let m = member(&doc, name);
        (
            m["outcome"].as_str().unwrap().to_owned(),
            m["code"].as_str().map(str::to_owned),
        )
    };
    assert_eq!(
        outcome("held-one"),
        ("held".into(), Some("launch_held".into()))
    );
    assert_eq!(
        outcome("revoked-one"),
        ("refused".into(), Some("launch_revoked".into()))
    );
    assert_eq!(
        outcome("broken-one"),
        ("refused".into(), Some("launch_compile_failed".into()))
    );
    assert_eq!(
        outcome("held-broken"),
        ("refused".into(), Some("launch_compile_failed".into()))
    );
}

fn write_package(s: &Scratch, pkg: &SignedPackage, file: &str) -> PathBuf {
    let path = s.path(file);
    std::fs::write(&path, serde_json::to_vec(pkg).unwrap()).unwrap();
    path
}

/// AC14 — a package naming a cast member is judged in that member's place, any other package
/// last; the Host's registry root is byte-identical afterwards.
#[test]
fn a_package_is_judged_in_its_members_place_or_last_and_the_host_root_is_untouched() {
    let mut s = Scratch::new();
    s.install("first", 0x88, &echo(), true);
    s.install("second", 0x89, &echo(), true);
    let host_file = s.host_file(&["first", "second"]);
    // A new version of `second` from the same publisher, and a package no member names.
    let (successor, _) = signed_package(&s.path("work/succ"), "second", 0x89, "", &echo());
    let (stranger, stranger_key) =
        signed_package(&s.path("work/stranger"), "stranger", 0x8a, "", &echo());
    s.pins.push(("stranger".into(), stranger_key));
    let before = s.tree();

    let place = write_package(&s, &successor, "successor.json");
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        &place,
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let doc = document(&output);
    assert_eq!(names(&doc), ["first", "second"], "in the member's place");
    assert_eq!(member(&doc, "second")["source"], "package");
    assert_eq!(member(&doc, "second")["requested"], true);
    assert_eq!(member(&doc, "first")["source"], "cast");

    let last = write_package(&s, &stranger, "stranger.json");
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        &last,
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let doc = document(&output);
    assert_eq!(names(&doc), ["first", "second", "stranger"], "last");
    assert_eq!(member(&doc, "stranger")["source"], "package");

    // Judged by the pin file like any member: an unanchored package is refused (exit 1).
    let (rogue, _) = signed_package(&s.path("work/rogue"), "rogue", 0x8b, "", &echo());
    let rogue = write_package(&s, &rogue, "rogue.json");
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        &rogue,
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        member(&document(&output), "rogue")["code"],
        "installed_publisher_unanchored"
    );

    assert!(
        before
            .iter()
            .any(|(name, _)| name.contains("registry/installed/second")),
        "the tree covers the registry root"
    );
    let after = s.tree();
    assert_eq!(after, before, "the Host's registry root is byte-identical");
}

/// AC14 / AC15 — a package that is not a signed package, or whose signature does not verify, is
/// an input preflight cannot judge: exit 2.
#[test]
fn an_unreadable_or_unsigned_package_exits_2() {
    let mut s = Scratch::new();
    s.install("first", 0x88, &echo(), true);
    let host_file = s.host_file(&["first"]);
    let garbage = s.path("garbage.json");
    std::fs::write(&garbage, b"{ not a package").unwrap();
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        &garbage,
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty(), "no verdict is printed");

    let (mut tampered, _) = signed_package(&s.path("work/t"), "tampered", 0x8c, "", &echo());
    tampered.artifact_bytes.push(0);
    let tampered = write_package(&s, &tampered, "tampered.json");
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        &tampered,
    ]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());

    let missing = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        Path::new("/nonexistent.json"),
    ]);
    assert_eq!(missing.status.code(), Some(2));
}

/// Review of 35.7 — the package's `spirit_id` is untrusted: an absolute or traversing id is
/// refused (exit 2) before any path is built from it, and nothing is written or overwritten
/// outside the scratch root.
#[test]
fn a_hostile_package_id_is_refused_before_any_path_is_built() {
    let mut s = Scratch::new();
    s.install("first", 0x88, &echo(), true);
    let host_file = s.host_file(&["first"]);
    let outside = s.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("sentinel"), b"original").unwrap();
    let escape = format!("../../marker-35-7-{}", std::process::id());
    let escaped_to = std::env::temp_dir().join(format!("marker-35-7-{}", std::process::id()));
    std::fs::create_dir_all(
        s.path("home/.maos")
            .join(format!("marker-35-7-{}", std::process::id())),
    )
    .unwrap();
    std::fs::write(
        s.path("home/.maos")
            .join(format!("marker-35-7-{}", std::process::id()))
            .join("f"),
        b"x",
    )
    .unwrap();
    for id in [outside.display().to_string(), escape] {
        let (mut pkg, _) = signed_package(&s.path("work/h"), "hostile", 0x8d, "", &echo());
        pkg.spirit_id = id.clone().into();
        let file = write_package(&s, &pkg, "hostile.json");
        let output = s.preflight(&[
            Path::new("--config"),
            &host_file,
            Path::new("--package"),
            &file,
        ]);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{id}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("is refused"));
    }
    assert_eq!(
        std::fs::read(outside.join("sentinel")).unwrap(),
        b"original",
        "nothing outside the scratch root was touched"
    );
    assert!(
        !escaped_to.exists(),
        "nothing was copied outside the scratch root"
    );
}

/// Review of 35.7 — the seed copy of the Host's registry follows no symbolic link.
#[test]
fn a_symlink_in_the_host_registry_is_not_followed() {
    let mut s = Scratch::new();
    s.install("first", 0x88, &echo(), true);
    let host_file = s.host_file(&["first"]);
    let secret = s.path("secret");
    std::fs::write(&secret, b"secret").unwrap();
    let generation = s.registry().join("installed/linked/1.0.0");
    std::fs::create_dir_all(&generation).unwrap();
    std::os::unix::fs::symlink(&secret, generation.join("leak")).unwrap();
    let (pkg, _) = signed_package(&s.path("work/l"), "linked", 0x8e, "", &echo());
    let file = write_package(&s, &pkg, "linked.json");
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        &file,
    ]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("symbolic link"));
}

/// Review of 35.7 — the package file is read through a bound.
#[test]
fn an_oversized_package_file_is_refused_exit_2() {
    let mut s = Scratch::new();
    s.install("first", 0x88, &echo(), true);
    let host_file = s.host_file(&["first"]);
    let big = s.path("big.json");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(maos_bin::preflight_cmd::MAX_PACKAGE_BYTES + 1)
        .unwrap();
    let output = s.preflight(&[
        Path::new("--config"),
        &host_file,
        Path::new("--package"),
        &big,
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("is larger than"));
    assert!(output.stdout.is_empty());
}
