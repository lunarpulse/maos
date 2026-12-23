#![cfg(unix)]
//! Story 35.7 slice 8 — `maos-spirit validate --host <host.toml> --package <signed package>`
//! relays `maos preflight --config <host.toml> --package <signed package>` from the same
//! installation (D-35.7-14 C): the `maos` named by `MAOS_BIN_PATH`, else the sibling of the
//! running executable, never `PATH`; its stdout and exit code come through. Without `--host` the
//! checks, exit codes and JSON stay as they were and the text carries one line saying the result
//! does not guarantee launch.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("validate-host-35-7-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// A script that records its argv (one per line) in `<dir>/argv`, prints `stdout` and exits
    /// with `code`.
    fn stub_maos(&self, at: &Path, stdout: &str, code: i32) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(
            at,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nprintf '%s' '{stdout}'\necho 'stub stderr' >&2\nexit {code}\n",
                self.path("argv").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn argv(&self) -> Vec<String> {
        std::fs::read_to_string(self.path("argv"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn validate(binary: &Path, dir: &Dir, env: &[(&str, &Path)], args: &[&str]) -> Output {
    let mut command = Command::new(binary);
    command
        .arg("validate")
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", dir.path("home"));
    for (name, value) in env {
        command.env(name, value);
    }
    command.output().unwrap()
}

fn spirit() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_maos-spirit"))
}

#[test]
fn the_preflight_verdict_comes_through_with_its_exit_code() {
    for code in [0, 1, 2] {
        let dir = Dir::new(&format!("relay{code}"));
        let stub = dir.path("bin/maos");
        dir.stub_maos(&stub, r#"{"schema":"maos.preflight.v1"}"#, code);
        let out = validate(
            &spirit(),
            &dir,
            &[("MAOS_BIN_PATH", &stub)],
            &["--host", "/h/host.toml", "--package", "/p/pkg.json"],
        );
        assert_eq!(
            out.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            r#"{"schema":"maos.preflight.v1"}"#
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("stub stderr"));
        assert_eq!(
            dir.argv(),
            [
                "preflight",
                "--config",
                "/h/host.toml",
                "--package",
                "/p/pkg.json"
            ]
        );
    }
}

/// D-35.7-14 C — the sibling of the running executable is found; `PATH` never is.
#[test]
fn maos_is_found_beside_maos_spirit_and_never_on_path() {
    let dir = Dir::new("sibling");
    let installed = dir.path("install");
    std::fs::create_dir_all(&installed).unwrap();
    let copy = installed.join("maos-spirit");
    std::fs::copy(spirit(), &copy).unwrap();
    let args = ["--host", "/h/host.toml", "--package", "/p/pkg.json"];

    // No sibling and no MAOS_BIN_PATH, with a `maos` on PATH: refused, the PATH one is not run.
    let on_path = dir.path("path-bin");
    dir.stub_maos(&on_path.join("maos"), "{}", 0);
    let out = Command::new(&copy)
        .arg("validate")
        .args(args)
        .env_clear()
        .env("PATH", &on_path)
        .env("HOME", dir.path("home"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("cannot find `maos`") && stderr.contains("MAOS_BIN_PATH"),
        "{stderr}"
    );
    assert!(dir.argv().is_empty(), "the maos on PATH was not run");

    // With a sibling, it is the one run.
    dir.stub_maos(&installed.join("maos"), r#"{"sibling":true}"#, 1);
    let out = validate(&copy, &dir, &[], &args);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), r#"{"sibling":true}"#);
}

/// AC16 — an unsigned manifest/artifact pair with `--host` is refused, exit 2, naming the
/// publisher pin as a launch gate, and `maos` is not run.
#[test]
fn an_unsigned_pair_with_host_is_refused_naming_the_publisher_pin() {
    let dir = Dir::new("unsigned");
    let stub = dir.path("bin/maos");
    dir.stub_maos(&stub, "{}", 0);
    let out = validate(
        &spirit(),
        &dir,
        &[("MAOS_BIN_PATH", &stub)],
        &[
            "--host",
            "/h/host.toml",
            "--manifest",
            "/m.toml",
            "--artifact",
            "/a.wasm",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("publisher pin") && stderr.contains("launch gate"),
        "{stderr}"
    );
    assert!(dir.argv().is_empty());
    // `--host` alone has no package to judge.
    let out = validate(
        &spirit(),
        &dir,
        &[("MAOS_BIN_PATH", &stub)],
        &["--host", "/h/host.toml"],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(dir.argv().is_empty());
}

/// AC17 — without `--host` the report is as before, with one added line that says the result does
/// not guarantee launch and names `--host`; the JSON form is unchanged.
#[test]
fn without_host_the_text_says_the_result_does_not_guarantee_launch() {
    let dir = Dir::new("plain");
    let manifest = std::fs::read_to_string(repo().join("templates/spirit-ts/manifest.toml"))
        .unwrap()
        .replace("{{project-name}}", "domain-spirit");
    std::fs::write(dir.path("manifest.toml"), manifest).unwrap();
    std::fs::copy(
        repo().join("tests/fixtures/wasm/echo_spirit_component.wasm"),
        dir.path("spirit.wasm"),
    )
    .unwrap();
    let (m, a) = (dir.path("manifest.toml"), dir.path("spirit.wasm"));
    let (m, a) = (m.to_str().unwrap(), a.to_str().unwrap());
    let text = validate(&spirit(), &dir, &[], &["--manifest", m, "--artifact", a]);
    assert_eq!(
        text.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&text.stderr)
    );
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("result: admissible"), "{stdout}");
    let notes: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("does not guarantee launch"))
        .collect();
    assert_eq!(notes.len(), 1, "{stdout}");
    assert!(notes[0].contains("--host"));

    let json = validate(
        &spirit(),
        &dir,
        &[],
        &["--manifest", m, "--artifact", a, "--json"],
    );
    assert_eq!(json.status.code(), Some(0));
    let json = String::from_utf8_lossy(&json.stdout);
    assert!(
        !json.contains("guarantee"),
        "the JSON fields are as they were: {json}"
    );
    assert!(serde_json::from_str::<serde_json::Value>(&json).is_ok());
}

/// Review of 35.7 — a bare `MAOS_BIN_PATH` would make `Command::new` search `PATH`: it is refused
/// (exit 2) naming the rule, and the `maos` on `PATH` is not run.
#[test]
fn a_bare_maos_bin_path_is_refused_and_path_is_not_searched() {
    let dir = Dir::new("bare");
    let on_path = dir.path("pathbin");
    dir.stub_maos(&on_path.join("maos"), "{}", 0);
    let mut command = Command::new(spirit());
    command
        .args([
            "validate",
            "--host",
            "/h/host.toml",
            "--package",
            "/p/pkg.json",
        ])
        .env_clear()
        .env("PATH", &on_path)
        .env("HOME", dir.path("home"))
        .env("MAOS_BIN_PATH", "maos");
    let out = command.output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("must be an absolute path"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.argv().is_empty(), "the maos on PATH was not run");
}
