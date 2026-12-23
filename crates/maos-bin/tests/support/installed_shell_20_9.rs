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
/// every one is `Running`. Every component is anchored to the fixture publisher in the publisher
/// pins file the shell boots with (Story 35.6). Returns the shell and each package directory
/// (manifest + artifact copy, where a successor manifest can sit).
pub fn boot_installed(components: &[(&str, String)], fixture: &str) -> (Shell, Vec<PathBuf>) {
    boot_installed_with(components, fixture, &Options::default())
}

/// What the publisher pins file says about one component.
pub enum Anchor<'a> {
    /// The fixture publisher's key (the default for a component not listed).
    Fixture,
    /// These keys (hex), in this order: a rotation entry, or a key the package is not signed by.
    Keys(&'a [&'a str]),
    /// No entry at all.
    Unanchored,
}

impl Anchor<'_> {
    /// Whether a package signed by the publisher `signer` (hex) boots under this anchor.
    fn boots(&self, signer: &str) -> bool {
        match self {
            Self::Fixture => signer == crate::support::FIXTURE_PUBLISHER_HEX,
            Self::Keys(keys) => keys.contains(&signer),
            Self::Unanchored => false,
        }
    }
}

/// How [`boot_installed_with`] differs from [`boot_installed`].
#[derive(Default)]
pub struct Options<'a> {
    /// Rewrites of the registry-root ledger between install and boot.
    pub ledger_edits: &'a [(&'a str, Option<[u8; 32]>)],
    /// Pins-file entries other than the signer's own key, by component id.
    pub anchors: &'a [(&'a str, Anchor<'a>)],
    /// The byte repeated 32 times as the publisher's seed: `0x53` (default, the fixture publisher)
    /// or `0x54` (the second rotation key).
    pub signing_seed: Option<u8>,
    /// A pins file to boot with as it is, instead of one written from `anchors`.
    pub pins_file: Option<&'a Path>,
}

/// What happens to a component's registry-root ledger entry between its install and the boot: a
/// different publisher (`Some`), or the entry deleted as for an install made before the ledger
/// (`None`). Boot reads the ledger no longer (Story 35.6): this is the rewrite a writer to the
/// registry root can make.
pub fn edit_ledger(scratch: &Scratch, edits: &[(&str, Option<[u8; 32]>)]) {
    if edits.is_empty() {
        return;
    }
    let path = scratch.0.join("home/.maos/registry/installed-pins.json");
    let mut pins: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("the install wrote its ledger"))
            .unwrap();
    for (id, publisher) in edits {
        match publisher {
            Some(publisher) => pins[*id]["publisher"] = serde_json::json!(publisher.to_vec()),
            None => drop(pins.as_object_mut().unwrap().remove(*id)),
        }
    }
    std::fs::write(&path, serde_json::to_vec(&pins).unwrap()).unwrap();
}

/// [`boot_installed`] under `options`. A component whose pins-file entry does not hold its
/// signer's key is not waited for: its boot is refused.
pub fn boot_installed_with(
    components: &[(&str, String)],
    fixture: &str,
    options: &Options<'_>,
) -> (Shell, Vec<PathBuf>) {
    let (ledger_edits, anchors) = (options.ledger_edits, options.anchors);
    let seed = options.signing_seed.unwrap_or(0x53);
    let signer = match seed {
        0x53 => crate::support::FIXTURE_PUBLISHER_HEX,
        0x54 => crate::support::SECOND_PUBLISHER_HEX,
        other => panic!("no public key recorded for seed {other:#x}"),
    };
    let scratch = Scratch::new();
    let server = InProcessServer::start(&scratch);
    let artifact = sibling(fixture);
    let key = scratch.0.join("publisher.key");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&key, format!("{seed:02x}").repeat(32)).unwrap();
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
    edit_ledger(&scratch, ledger_edits);
    let anchor_of = |id: &str| {
        anchors
            .iter()
            .find(|(named, _)| *named == id)
            .map_or(&Anchor::Fixture, |(_, anchor)| anchor)
    };
    let signer_keys = [signer];
    let entries: Vec<(&str, &[&str])> = components
        .iter()
        .filter_map(|(id, _)| match anchor_of(id) {
            Anchor::Fixture => Some((*id, &signer_keys[..])),
            Anchor::Keys(keys) => Some((*id, *keys)),
            Anchor::Unanchored => None,
        })
        .collect();
    let pins_file = options.pins_file.map_or_else(
        || crate::support::write_pins(&scratch, &entries),
        Path::to_path_buf,
    );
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
        .env("MAOS_PUBLISHER_PINS_FILE", &pins_file)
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
        .filter(|(id, _)| options.pins_file.is_some() || anchor_of(id).boots(signer))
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
