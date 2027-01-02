//! Story 38.2 — the Host of a foreign admission case: its stub runtime, grants and the shared gate list. The launch
//! tests of Story 38.5 admit with it too.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;

use maos_bin::budget_gate::{BudgetGate, RefusalMode};
use maos_bin::crypto_provider::SelectedCrypto;
use maos_bin::foreign::config::ForeignGrants;
use maos_bin::foreign::gate::{ForeignDeps, ForeignLaunchArtifact};
use maos_bin::launch_preflight::{
    evaluate, CrlFile, Deps, Evaluation, HoldReader, LogYanks, Member, NoRunner, Outcome,
};
use maos_bin::publisher_trust::PublisherPins;
use maos_domain::outbound_declaration::Declarations;
use maos_domain::ports::registry::SignedPackage;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::security::sandbox::t3::runtime_detect::ContainerRuntime;
use maos_kernel_core::security::RingCryptoProvider;

use crate::foreign::{self, Answers};

/// The operator's side of a case: what the Host grants and how it is configured.
pub struct Grant {
    pub agents_on: bool,
    pub roots: Option<String>,
    pub tools: bool,
    pub declared: Option<String>,
    pub shim: &'static [u8],
    pub budget: BudgetGate,
    pub lock: bool,
    pub held: bool,
    /// Replace the granted directory by a link to this one after the Host loaded its grants.
    pub swap_root: Option<PathBuf>,
}

struct Holding(bool);

impl HoldReader for Holding {
    fn is_held(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(self.0)
    }
}

pub struct Host {
    pub dir: tempfile::TempDir,
    pub pins: String,
}

impl Host {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["home/.maos/audit", "stub", "project"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(dir.path().join("project"), mode).unwrap();
        let host = Self {
            dir,
            pins: String::new(),
        };
        host.runtime(&Answers::default());
        host.lock(false);
        host
    }

    pub fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    pub fn runtime(&self, answers: &Answers) {
        foreign::stub_runtime(self.dir.path(), answers);
    }

    pub fn stub(&self) -> ContainerRuntime {
        foreign::stub(self.dir.path())
    }

    pub fn calls(&self) -> String {
        std::fs::read_to_string(self.path("stub/calls")).unwrap_or_default()
    }

    pub fn lock(&self, tamper: bool) {
        foreign::write_lock(self.dir.path(), tamper);
    }

    /// A package of `manifest` signed by the publisher `[seed; 32]`, anchored under `agent` when `anchored`.
    pub fn package(&mut self, seed: u8, manifest: &str, anchored: bool) -> SignedPackage {
        let package = foreign::sign(&self.path(&format!("work-{seed}")), seed, manifest);
        if anchored {
            self.pins = foreign::pins_json(&package);
        }
        package
    }

    pub fn installed(&self, package: &SignedPackage) -> Member {
        foreign::install(&self.path("installed"), package)
    }

    pub fn granted(&self) -> Grant {
        Grant {
            agents_on: true,
            roots: Some(format!(
                "project = {{ path = {:?}, mode = \"rw\" }}",
                self.path("project").display().to_string()
            )),
            tools: true,
            declared: None,
            shim: b"shim",
            budget: BudgetGate::new(None, RefusalMode::Warn),
            lock: true,
            held: false,
            swap_root: None,
        }
    }

    /// Run the shared gate list over `package`, as installed boot and `maos preflight` do. No call the stub
    /// records may create a container.
    pub fn judge(&self, grant: &Grant, package: &SignedPackage) -> Evaluation {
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
        let declarations = match &grant.declared {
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
            shim: grant.shim,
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
                grants: &maos_bin::foreign::config::ForeignGrants::default(),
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

pub fn accepted(evaluation: Evaluation) -> Box<ForeignLaunchArtifact> {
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

/// A runtime whose container is an ordinary process: `start` runs the mounted shim on the mounted socket with the
/// environment the create client was given. The container exists from `create` until an `rm` that worked. Files beside
/// it change what it does, and `inspect` says whether that process still runs: `no-receipt` (create fails after the container was made), `rm-fails`, `rm-slow`, `create-slow`.
pub fn launch_runtime(dir: &std::path::Path) -> PathBuf {
    let state = dir.join("container");
    std::fs::create_dir_all(&state).unwrap();
    let script = format!(
        r#"#!/bin/sh
s={state}
echo "$*" >> $s/calls
case "$1" in
  info) echo true ;;
  image) case "$*" in *'json .Config'*) echo '{{}}' ;; *) echo '{{}}' ;; esac ;;
  create)
    for a in "$@"; do
      case "$a" in
        --cidfile=*) cid=${{a#--cidfile=}} ;;
        --pidfile=*) echo "${{a#--pidfile=}}" > $s/pidfile ;;
        --volume=*:/maos/spirit:ro) v=${{a#--volume=}}; echo "${{v%:/maos/spirit:ro}}" > $s/shim ;;
        --volume=*:/proxy/egress.sock:rw) v=${{a#--volume=}}; echo "${{v%:/proxy/egress.sock:rw}}" > $s/socket ;;
      esac
    done
    printf '%s' "$FOREIGN_SHIM_SECRET" > $s/secret
    id=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
    echo 1 > $s/exists
    [ -f $s/create-slow ] && sleep 1
    [ -f $s/no-receipt ] && exit 1
    printf '%s' $id > "$cid"; echo $id ;;
  init) printf '%s' $$ > "$(cat $s/pidfile)" ;;
  start) echo $$ > $s/running; FOREIGN_SHIM_SECRET="$(cat $s/secret)" exec "$(cat $s/shim)" "$(cat $s/socket)" ;;
  inspect) p=$(cat $s/running 2>/dev/null); at=2027-01-01T00:00:00Z
    case "$(sed 's/.*) //' /proc/$p/stat 2>/dev/null)" in ''|Z*) is=exited ;; *) is=running ;; esac
    echo "{{\"Status\":\"$is\",\"ExitCode\":137,\"OOMKilled\":false,\"Error\":\"\",\"StartedAt\":\"$at\",\"FinishedAt\":\"$at\"}}" ;;
  kill) [ -f $s/running ] && kill -9 "$(cat $s/running)" 2>/dev/null; true ;;
  rm) [ -f $s/rm-slow ] && sleep 2
    [ -f $s/rm-fails ] && exit 1
    rm -f $s/running $s/exists; true ;;
  container) [ -f $s/exists ] && exit 0; exit 1 ;;
  *) exit 1 ;;
esac
"#,
        state = state.display()
    );
    let path = state.join("podman");
    foreign::executable(&path, &script);
    path
}
