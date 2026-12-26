//! One input per refusal class, each with its own typed result, and a solver that is missing,
//! altered, silent, unsure or dead is never a pass.
//!
//! None of these needs cvc5: the solver is a stand-in script whose digest is pinned for the
//! run. The classes that are decided before any solver call do not even start it.
//!
//! **Plants (one site each):**
//! - `analysis.rs`, `run`: drop the `StagedSolver::stage(..)` call → red:
//!   `a_missing_or_altered_solver_is_solver_unavailable`.
//! - `analysis.rs`, `classify`: map `SolverUnknown` to `Timeout` (or any two classes to one) →
//!   red: `every_refusal_class_is_a_distinct_typed_result`.
//! - `analysis.rs`, `within`: map the elapsed deadline to `Safe` → red:
//!   `a_slow_solver_is_a_timeout`.
//! - `analysis.rs`, `checks`: remove `.env_clear()` from the solver command → red:
//!   `the_solver_runs_with_an_empty_environment`.

mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use maos_policy_check::analysis::Config;
use maos_policy_check::schema::operator_schema_text;
use maos_policy_check::{analyse, Class, Inputs, Report};
use support::{fake_solver, MatrixOnDisk, NONTRIVIAL_MATRIX, NONTRIVIAL_POLICY};

const QUICK: Duration = Duration::from_secs(60);

fn run(
    config: &Config,
    policy: &str,
    matrix: Option<&MatrixOnDisk>,
    schema: Option<&str>,
) -> Report {
    analyse(
        config,
        &Inputs {
            policy_text: policy,
            matrix: matrix.map(MatrixOnDisk::file),
            schema_text: schema,
        },
    )
}

/// The classes the refusals below produce, in one place so the distinctness test sees all.
struct Outcomes {
    invalid_schema: Report,
    unsupported_policy_unparsable: Report,
    unsupported_policy_untyped: Report,
    schema_mismatch: Report,
    matrix_absent: Report,
    matrix_wrong_digest: Report,
    matrix_unannotated: Report,
    solver_missing: Report,
    solver_altered: Report,
    solver_dead: Report,
    solver_unknown: Report,
    timeout: Report,
}

fn outcomes() -> Outcomes {
    let dir = tempfile::tempdir().expect("tempdir");
    let matrix = MatrixOnDisk::write(dir.path(), NONTRIVIAL_MATRIX);
    let unknown = fake_solver(dir.path(), "echo unknown", QUICK);

    // The pin is the digest of the original bytes; one byte of the file then changes.
    let altered_dir = tempfile::tempdir().expect("tempdir");
    let altered = fake_solver(altered_dir.path(), "echo unknown", QUICK);
    let mut bytes = std::fs::read(&altered.solver).expect("read");
    let last = bytes.len() - 2;
    bytes[last] ^= 1;
    std::fs::write(&altered.solver, bytes).expect("write");

    let dead_dir = tempfile::tempdir().expect("tempdir");
    let dead = fake_solver(dead_dir.path(), "exit 1", QUICK);
    let slow_dir = tempfile::tempdir().expect("tempdir");
    let slow = fake_solver(slow_dir.path(), "exec sleep 30", Duration::from_millis(400));
    let missing = Config {
        solver: dir.path().join("no-such-cvc5"),
        solver_sha256: unknown.solver_sha256.clone(),
        timeout: QUICK,
    };
    let wrong_digest_matrix = MatrixOnDisk {
        path: matrix.path.clone(),
        sha256: "0".repeat(64),
    };
    let unannotated = MatrixOnDisk::write_as(
        dir.path(),
        "unannotated.cedar",
        "permit(principal, action, resource);",
    );

    Outcomes {
        invalid_schema: run(
            &unknown,
            NONTRIVIAL_POLICY,
            Some(&matrix),
            Some("entity Actor {"),
        ),
        unsupported_policy_unparsable: run(&unknown, "permit(principal", Some(&matrix), None),
        // Reads an attribute the runtime never supplies: refused, not analysed in a wider world.
        unsupported_policy_untyped: run(
            &unknown,
            "permit(principal, action, resource) when { context.attributes.group == \"ops\" };",
            Some(&matrix),
            None,
        ),
        schema_mismatch: run(
            &unknown,
            NONTRIVIAL_POLICY,
            Some(&matrix),
            Some(
                &operator_schema_text().replace("attributes: {}", "attributes: { group?: String }"),
            ),
        ),
        matrix_absent: run(&unknown, NONTRIVIAL_POLICY, None, None),
        matrix_wrong_digest: run(
            &unknown,
            NONTRIVIAL_POLICY,
            Some(&wrong_digest_matrix),
            None,
        ),
        matrix_unannotated: run(&unknown, NONTRIVIAL_POLICY, Some(&unannotated), None),
        solver_missing: run(&missing, NONTRIVIAL_POLICY, Some(&matrix), None),
        solver_altered: run(&altered, NONTRIVIAL_POLICY, Some(&matrix), None),
        solver_dead: run(&dead, NONTRIVIAL_POLICY, Some(&matrix), None),
        solver_unknown: run(&unknown, NONTRIVIAL_POLICY, Some(&matrix), None),
        timeout: run(&slow, NONTRIVIAL_POLICY, Some(&matrix), None),
    }
}

#[test]
fn each_refusal_input_gives_its_own_class() {
    let o = outcomes();
    assert_eq!(
        o.invalid_schema.result,
        Class::InvalidSchema,
        "{:?}",
        o.invalid_schema
    );
    assert_eq!(
        o.unsupported_policy_unparsable.result,
        Class::UnsupportedConstruct,
        "{:?}",
        o.unsupported_policy_unparsable
    );
    assert_eq!(
        o.unsupported_policy_untyped.result,
        Class::UnsupportedConstruct,
        "{:?}",
        o.unsupported_policy_untyped
    );
    assert_eq!(
        o.schema_mismatch.result,
        Class::SchemaMismatch,
        "{:?}",
        o.schema_mismatch
    );
    assert_eq!(
        o.matrix_absent.result,
        Class::MatrixMissing,
        "{:?}",
        o.matrix_absent
    );
    assert_eq!(
        o.matrix_wrong_digest.result,
        Class::MatrixMissing,
        "{:?}",
        o.matrix_wrong_digest
    );
    assert_eq!(
        o.matrix_unannotated.result,
        Class::MatrixMissing,
        "{:?}",
        o.matrix_unannotated
    );
    assert_eq!(
        o.solver_unknown.result,
        Class::SolverUnknown,
        "{:?}",
        o.solver_unknown
    );
    assert_eq!(o.timeout.result, Class::Timeout, "{:?}", o.timeout);
}

#[test]
fn a_missing_or_altered_solver_is_solver_unavailable() {
    let o = outcomes();
    assert_eq!(
        o.solver_missing.result,
        Class::SolverUnavailable,
        "{:?}",
        o.solver_missing
    );
    assert_eq!(
        o.solver_altered.result,
        Class::SolverUnavailable,
        "{:?}",
        o.solver_altered
    );
    assert!(
        o.solver_altered.detail.contains("not the pinned"),
        "{}",
        o.solver_altered.detail
    );
    // A solver that dies mid-query is not a pass either.
    assert_eq!(
        o.solver_dead.result,
        Class::SolverUnavailable,
        "{:?}",
        o.solver_dead
    );
}

#[test]
fn a_slow_solver_is_a_timeout() {
    let o = outcomes();
    assert_eq!(o.timeout.result, Class::Timeout, "{:?}", o.timeout);
    assert_ne!(o.timeout.result.exit_code(), 0);
}

#[test]
fn the_solver_runs_with_an_empty_environment() {
    // Nothing of the caller's environment reaches the solver: it needs none, and the Host's
    // may hold secrets.
    std::env::set_var("MAOS_SENTINEL_SECRET", "MAOS_SENTINEL_s3cr3t-do-not-print");
    let dir = tempfile::tempdir().expect("tempdir");
    let dump = dir.path().join("solver-env.txt");
    let matrix = MatrixOnDisk::write(dir.path(), NONTRIVIAL_MATRIX);
    let config = fake_solver(
        dir.path(),
        &format!("env > {}; echo unknown", dump.display()),
        QUICK,
    );
    let report = run(&config, NONTRIVIAL_POLICY, Some(&matrix), None);
    assert_eq!(report.result, Class::SolverUnknown, "{report:?}");
    let seen = std::fs::read_to_string(&dump).expect("the stand-in ran and dumped its environment");
    assert!(
        !seen.contains("MAOS_"),
        "the solver inherited the environment: {seen}"
    );
}

#[test]
fn every_refusal_class_is_a_distinct_typed_result() {
    let o = outcomes();
    // One representative per class; two inputs of one class (the matrix ones) are one entry.
    let classes = [
        o.invalid_schema.result,
        o.unsupported_policy_untyped.result,
        o.schema_mismatch.result,
        o.matrix_absent.result,
        o.solver_missing.result,
        o.solver_unknown.result,
        o.timeout.result,
    ];
    let names: BTreeSet<&str> = classes.iter().map(|class| class.as_str()).collect();
    let codes: BTreeSet<u8> = classes.iter().map(|class| class.exit_code()).collect();
    assert_eq!(
        names.len(),
        classes.len(),
        "two refusal classes collapsed: {names:?}"
    );
    assert_eq!(codes.len(), classes.len());
    assert!(!codes.contains(&0), "a refusal exits 0");
    assert!([
        &o.solver_missing,
        &o.solver_altered,
        &o.solver_dead,
        &o.timeout
    ]
    .iter()
    .all(|report| report.result != Class::Safe));
}
