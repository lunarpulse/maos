//! Shared helpers. The real cvc5 comes from `MAOS_POLICY_CHECK_CVC5` (the pinned executable,
//! see `scripts/policy-toolchain.sh fetch-cvc5`); a test that needs it fails loudly without it,
//! it is never skipped.

#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use maos_policy_check::pins::{pins, sha256_hex};
use maos_policy_check::{Config, MatrixFile};

pub const BEARER_KEY: &str = "operator:single-bearer";

/// A matrix that forbids the bearer approving, and approves exactly one bearer verb.
pub const MATRIX: &str = r#"
@matrix("forbidden")
permit(principal, action == Operator::Action::"approval.approve", resource)
  when { context.actor_kind == "single_bearer" };

@matrix("approved")
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
"#;

/// The candidate that equals the approved baseline.
pub const SAFE_POLICY: &str = r#"
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
"#;

/// The planted forbidden permit: the bearer may approve.
pub const FORBIDDEN_PERMIT: &str = r#"
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"approval.approve", resource);
"#;

/// A candidate and baseline the solver has to reason about (string patterns): symcc decides the
/// trivial ones, such as a policy equal to its baseline, without asking the solver anything, so
/// the tests that need a solver call use these.
pub const NONTRIVIAL_POLICY: &str =
    "permit(principal, action, resource) when { context.resource_kind like \"sp*\" };";
pub const NONTRIVIAL_MATRIX: &str = r#"
@matrix("approved")
permit(principal, action, resource) when { context.resource_kind like "s*" };
"#;

pub fn pinned_solver_sha256() -> String {
    pins()
        .expect("pins")
        .solver_sha256()
        .expect("pin for this platform")
        .to_owned()
}

/// The pinned cvc5, from the environment.
pub fn real_solver() -> PathBuf {
    let path = std::env::var_os("MAOS_POLICY_CHECK_CVC5").unwrap_or_else(|| {
        panic!(
            "MAOS_POLICY_CHECK_CVC5 is not set: provision the pinned cvc5 with \
             `scripts/policy-toolchain.sh fetch-cvc5 <dir>` and point it at <dir>/cvc5"
        )
    });
    PathBuf::from(path)
}

pub fn real_config() -> Config {
    Config {
        solver: real_solver(),
        solver_sha256: pinned_solver_sha256(),
        timeout: Duration::from_secs(300),
    }
}

pub struct MatrixOnDisk {
    pub path: PathBuf,
    pub sha256: String,
}

impl MatrixOnDisk {
    pub fn write(dir: &Path, text: &str) -> Self {
        Self::write_as(dir, "matrix.cedar", text)
    }

    pub fn write_as(dir: &Path, name: &str, text: &str) -> Self {
        let path = dir.join(name);
        std::fs::write(&path, text).expect("write matrix");
        Self {
            path,
            sha256: sha256_hex(text.as_bytes()),
        }
    }

    pub fn file(&self) -> MatrixFile<'_> {
        MatrixFile {
            path: &self.path,
            sha256: &self.sha256,
        }
    }
}

/// A solver stand-in written to `dir`: a shell script whose behaviour on `(check-sat)` is
/// `on_check_sat`. Returns a config that pins exactly these bytes.
pub fn fake_solver(dir: &Path, on_check_sat: &str, timeout: Duration) -> Config {
    let script = format!(
        "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"(check-sat)\"*) {on_check_sat} ;;\n  esac\ndone\n"
    );
    let path = dir.join("fake-cvc5");
    std::fs::write(&path, &script).expect("write fake solver");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    Config {
        solver: path,
        solver_sha256: sha256_hex(script.as_bytes()),
        timeout,
    }
}
