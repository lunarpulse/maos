//! A real `maos shell` root over registry-installed component Spirits (Story 20-9, shared with
//! Story 21-7): publish, `maosctl spirit install`, boot, wait for `Running`, drive through the
//! door. Include with `#[path = "support/installed_shell_20_9.rs"] mod shell;` next to the
//! registry harness mounted as `mod support`.
#![allow(dead_code)]

use crate::support::{publish_artifact, root, sibling, InProcessServer, Scratch};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::time::{Duration, Instant};

pub struct Shell {
    pub scratch: Scratch,
    child: Option<Child>,
    /// The shell reads its REPL from here and leaves on EOF: held open for the vector's life.
    pub stdin: Option<ChildStdin>,
    /// The registry the components were installed from: a successor is published here too.
    server: InProcessServer,
}

impl Shell {
    /// One `maosctl` call. A component that is still starting is waited for by the door itself
    /// (Story 22-9: the readiness wait rides the swap's 90 s attempt), so no caller retries.
    pub fn ctl(&self, args: &[&str]) -> std::process::Output {
        self.scratch
            .command(&sibling("maosctl"))
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/operator-permit-all.cedar"
                ),
            )
            .args(args)
            .output()
            .expect("maosctl")
    }

    /// One `key: value` line of `maosctl spirit inspect <id>`.
    pub fn field(&self, id: &str, key: &str) -> Option<String> {
        let output = self.ctl(&["spirit", "inspect", id]);
        if !output.status.success() {
            return None;
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key}: ")))
            .map(str::to_owned)
    }

    pub fn stderr(&self) -> String {
        std::fs::read_to_string(self.scratch.0.join("shell.stderr")).unwrap_or_default()
    }

    /// A successor of the installed component `id` (`manifest` names `dist/<fixture>`),
    /// published under the SAME publisher key and installed beside the running version: a
    /// same-pid swap keeps the Spirit's publisher-bound storage identity, so an unsigned or
    /// differently-signed successor is refused (`swap_publisher_changed`). Returns the
    /// installed successor manifest.
    pub fn signed_successor(
        &self,
        id: &str,
        version: &str,
        manifest: &str,
        fixture: &str,
    ) -> PathBuf {
        let staging = self.scratch.0.join(format!("successor-{id}-{version}"));
        std::fs::create_dir_all(&staging).unwrap();
        let published = staging.join("manifest.toml");
        std::fs::write(
            &published,
            manifest.replace(
                "trust_tier = \"local\"",
                "trust_tier = \"public-untrusted\"",
            ),
        )
        .unwrap();
        let output = publish_artifact(
            &self.scratch,
            &sibling("maos-spirit"),
            &self.server.addr,
            &published,
            &sibling(fixture),
            &self.scratch.0.join("publisher.key"),
        );
        assert!(
            output.status.success(),
            "publish {version}: {}",
            text(&output)
        );
        let install = self
            .scratch
            .command(&sibling("maosctl"))
            .args([
                "spirit",
                "install",
                &format!("{id}@{version}"),
                "--registry-uri",
                &format!("http://{}/mcp", self.server.addr),
            ])
            .output()
            .unwrap();
        assert!(
            install.status.success(),
            "install {version}: {}",
            text(&install)
        );
        // Installing a version writes a `<version>-<suffix>` generation directory and points
        // the installed index at it: that index is the only honest way to find the manifest.
        maos_registry::storage::LocalFsRegistryStorage::at_path(
            self.scratch.0.join("home/.maos/registry"),
        )
        .unwrap()
        .installed_manifests()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == id)
        .expect("the successor is in the installed index")
        .1
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn text(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Each `(id, manifest)` installed at `1.0.0` from the prebuilt `fixture` component (the
/// manifest names it `dist/<fixture>`), then the shell root booted over them and waited on until
/// every one is `Running`. Returns the shell and each package directory (manifest + artifact
/// copy, where a successor manifest can sit).
pub fn boot_installed(components: &[(&str, String)], fixture: &str) -> (Shell, Vec<PathBuf>) {
    boot_installed_pinned(components, fixture, &[])
}

/// What happens to a component's durable publisher pin between its install and the boot: a
/// different publisher (`Some`), or the pin absent as for an install made before pins (`None`).
pub fn edit_pins(scratch: &Scratch, edits: &[(&str, Option<[u8; 32]>)]) {
    if edits.is_empty() {
        return;
    }
    let path = scratch.0.join("home/.maos/registry/installed-pins.json");
    let mut pins: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("the install wrote its pins")).unwrap();
    for (id, publisher) in edits {
        match publisher {
            Some(publisher) => pins[*id]["publisher"] = serde_json::json!(publisher.to_vec()),
            None => drop(pins.as_object_mut().unwrap().remove(*id)),
        }
    }
    std::fs::write(&path, serde_json::to_vec(&pins).unwrap()).unwrap();
}

/// [`boot_installed`] with `pin_edits` applied to the durable pins before the shell boots. A
/// component whose pin was edited is not waited for: its boot may be refused.
pub fn boot_installed_pinned(
    components: &[(&str, String)],
    fixture: &str,
    pin_edits: &[(&str, Option<[u8; 32]>)],
) -> (Shell, Vec<PathBuf>) {
    let scratch = Scratch::new();
    let server = InProcessServer::start(&scratch);
    let artifact = sibling(fixture);
    let key = scratch.0.join("publisher.key");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&key, "53".repeat(32)).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let mut packages = Vec::new();
    for (id, manifest) in components {
        // The registry package: the published manifest names the component under `dist/`.
        let package = scratch.0.join("package").join(id);
        std::fs::create_dir_all(&package).unwrap();
        std::fs::copy(&artifact, package.join(fixture)).unwrap();
        let published = package.join("manifest.toml");
        std::fs::write(
            &published,
            manifest.replace(
                "trust_tier = \"local\"",
                "trust_tier = \"public-untrusted\"",
            ),
        )
        .unwrap();
        let output = publish_artifact(
            &scratch,
            &sibling("maos-spirit"),
            &server.addr,
            &published,
            &artifact,
            &key,
        );
        assert!(output.status.success(), "publish {id}: {}", text(&output));
        let install = scratch
            .command(&sibling("maosctl"))
            .args([
                "spirit",
                "install",
                &format!("{id}@1.0.0"),
                "--registry-uri",
                &format!("http://{}/mcp", server.addr),
            ])
            .output()
            .unwrap();
        assert!(install.status.success(), "install {id}: {}", text(&install));
        packages.push(package);
    }
    edit_pins(&scratch, pin_edits);
    let maos = Path::new(env!("CARGO_BIN_EXE_maos"));
    let _ = sibling("maos-wasm-runner");
    let init = scratch
        .command(maos)
        .args(["init", "--plain"])
        .output()
        .unwrap();
    assert!(init.status.success(), "init: {}", text(&init));

    let mut child = scratch
        .command(maos)
        .args(["shell", "--plain"])
        .env("MAOS_INFERENCE_MODE", "replay")
        .env("MAOS_REGISTRY_URI", "")
        .env("MAOS_REGISTRY_YANK_POLL_INTERVAL_S", "300")
        .env("MAOS_YANK_POLICY", "warn")
        .env(
            "MAOS_REPLAY_CASSETTE",
            root().join("crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json"),
        )
        .env("MAOS_NOTIFY_DISABLE", "1")
        .env(
            "MAOS_OPERATOR_POLICY_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/operator-permit-all.cedar"
            ),
        )
        .env_remove("MAOS_LOOM_POSTGRES")
        .env_remove("MAOS_LOOM_HOME_TEAM")
        .env_remove("MAOS_CROSS_TEAM_SHARE_PEER")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(scratch.0.join("shell.stderr")).unwrap())
        .spawn()
        .expect("maos shell");
    let stdin = child.stdin.take();
    let shell = Shell {
        scratch,
        child: Some(child),
        stdin,
        server,
    };
    let until = Instant::now() + Duration::from_secs(90);
    for (id, _) in components
        .iter()
        .filter(|(id, _)| !pin_edits.iter().any(|(edited, _)| edited == id))
    {
        while shell.field(id, "lifecycle_state").as_deref() != Some("Running") {
            assert!(
                Instant::now() < until,
                "the installed component {id} never reached Running:\n{}",
                shell.stderr()
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    (shell, packages)
}
