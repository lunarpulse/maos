//! The analysis: three checks, over every request environment of the runtime schema.
//!
//! - `never_errors`: no policy of the candidate errors on any request the runtime can build.
//!   (An erroring policy makes the real evaluator answer `Unavailable`.)
//! - `approved_forbidden_authorizations`: the candidate and the matrix's forbidden space
//!   (`@matrix("forbidden")` permits) never both allow one request.
//! - `no_unapproved_widening_against_matrix`: every request the candidate allows is allowed
//!   by the matrix's approved baseline (`@matrix("approved")` policies).
//!
//! `Safe` is returned only when the solver proved every check in every environment.
//! A counterexample is returned only when the real evaluator reproduces it.

// `Report` is both the answer and the early-exit value of every step; it is built once per run,
// so its size on the `Err` path costs nothing worth a `Box` at every call.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cedar_policy::{Effect, PolicySet, RequestEnv, Schema, ValidationMode, Validator};
use cedar_policy_symcc::err::Error as SymccError;
use cedar_policy_symcc::solver::{LocalSolver, SolverError};
use cedar_policy_symcc::{CedarSymCompiler, CompiledPolicy, CompiledPolicySet, CompiledSchema};
use maos_pdp::OperatorVerdict;

use crate::pins::sha256_hex;
use crate::replay::realize;
use crate::report::{Class, Report};
use crate::schema;
use crate::solver::StagedSolver;

const NEVER_ERRORS: &str = "never_errors";
const FORBIDDEN: &str = "approved_forbidden_authorizations";
const WIDENING: &str = "no_unapproved_widening_against_matrix";

/// How the solver is found and bounded.
#[derive(Debug, Clone)]
pub struct Config {
    /// The cvc5 executable. Missing, or not the pinned bytes, is `solver_unavailable`.
    pub solver: PathBuf,
    /// The pinned SHA-256 of that executable (`pins::Pins::solver_sha256`).
    pub solver_sha256: String,
    /// Wall-clock limit of the whole analysis, solver calls included.
    pub timeout: Duration,
}

/// The matrix file and the digest it must have.
#[derive(Debug, Clone, Copy)]
pub struct MatrixFile<'a> {
    pub path: &'a Path,
    pub sha256: &'a str,
}

/// What is analysed.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// The candidate operator policy, in Cedar policy syntax.
    pub policy_text: &'a str,
    /// The versioned, digest-pinned matrix. `None` is `matrix_missing`: an absent matrix refuses
    /// every change.
    pub matrix: Option<MatrixFile<'a>>,
    /// A schema the caller claims describes the runtime request shape. It is parsed and must be
    /// the runtime schema; the analysis always runs against the runtime schema itself.
    pub schema_text: Option<&'a str>,
}

struct Matrix {
    forbidden: PolicySet,
    approved: PolicySet,
}

fn has_policies(set: &PolicySet) -> bool {
    set.policies().next().is_some()
}

fn refuse<T>(class: Class, detail: impl Into<String>) -> Result<T, Report> {
    Err(Report::refusal(class, detail))
}

/// Analyse `inputs` against the runtime request shape.
#[must_use]
pub fn analyse(config: &Config, inputs: &Inputs<'_>) -> Report {
    let outcome =
        runtime_schema(inputs.schema_text).and_then(|schema| run(config, inputs, &schema));
    match outcome {
        Ok(report) | Err(report) => report,
    }
}

fn runtime_schema(claimed: Option<&str>) -> Result<Schema, Report> {
    if let Some(text) = claimed {
        match schema::is_runtime_schema(text) {
            Err(error) => return refuse(Class::InvalidSchema, error),
            Ok(false) => {
                return refuse(
                    Class::SchemaMismatch,
                    "the schema differs from the schema of the runtime request shape",
                )
            }
            Ok(true) => {}
        }
    }
    schema::operator_schema().or_else(|error| refuse(Class::InvalidSchema, error))
}

fn parse_policy_set(text: &str, what: &str, class: Class) -> Result<PolicySet, Report> {
    text.parse::<PolicySet>()
        .or_else(|error| refuse(class, format!("{what} does not parse: {error}")))
}

fn validate(schema: &Schema, set: &PolicySet, what: &str, class: Class) -> Result<(), Report> {
    let result = Validator::new(schema.clone()).validate(set, ValidationMode::Strict);
    if result.validation_passed() {
        return Ok(());
    }
    let errors: Vec<String> = result
        .validation_errors()
        .map(ToString::to_string)
        .collect();
    refuse(
        class,
        format!(
            "{what} is not well typed against the runtime request shape: {}",
            errors.join("; ")
        ),
    )
}

fn load_matrix(file: Option<MatrixFile<'_>>, schema: &Schema) -> Result<Matrix, Report> {
    let Some(file) = file else {
        return refuse(Class::MatrixMissing, "no matrix was given");
    };
    let bytes = std::fs::read(file.path).or_else(|error| {
        refuse(
            Class::MatrixMissing,
            format!("matrix {} is not readable: {error}", file.path.display()),
        )
    })?;
    if !sha256_hex(&bytes).eq_ignore_ascii_case(file.sha256) {
        return refuse(
            Class::MatrixMissing,
            "the matrix is not the file with the pinned digest",
        );
    }
    let text = String::from_utf8(bytes)
        .or_else(|_| refuse(Class::MatrixMissing, "the matrix is not UTF-8 text"))?;
    let all = parse_policy_set(&text, "the matrix", Class::MatrixMissing)?;
    if all.templates().next().is_some() {
        return refuse(
            Class::MatrixMissing,
            "the matrix holds a template, which no check evaluates",
        );
    }
    let (mut forbidden, mut approved) = (Vec::new(), Vec::new());
    for policy in all.policies() {
        match policy.annotation("matrix") {
            Some("forbidden") if policy.effect() == Effect::Permit => {
                forbidden.push(policy.clone())
            }
            Some("forbidden") => {
                return refuse(
                    Class::MatrixMissing,
                    "a forbidden matrix policy must be a permit describing the forbidden requests",
                )
            }
            Some("approved") => approved.push(policy.clone()),
            _ => {
                return refuse(
                    Class::MatrixMissing,
                    "every matrix policy carries @matrix(\"forbidden\") or @matrix(\"approved\")",
                )
            }
        }
    }
    let section = |policies: Vec<cedar_policy::Policy>| {
        PolicySet::from_policies(policies).or_else(|error| {
            refuse(
                Class::MatrixMissing,
                format!("matrix policies clash: {error}"),
            )
        })
    };
    let matrix = Matrix {
        forbidden: section(forbidden)?,
        approved: section(approved)?,
    };
    validate(
        schema,
        &matrix.forbidden,
        "the matrix",
        Class::MatrixMissing,
    )?;
    validate(schema, &matrix.approved, "the matrix", Class::MatrixMissing)?;
    Ok(matrix)
}

fn run(config: &Config, inputs: &Inputs<'_>, schema: &Schema) -> Result<Report, Report> {
    let candidate = parse_policy_set(
        inputs.policy_text,
        "the policy",
        Class::UnsupportedConstruct,
    )?;
    validate(
        schema,
        &candidate,
        "the policy",
        Class::UnsupportedConstruct,
    )?;
    let matrix = load_matrix(inputs.matrix, schema)?;
    let staged = StagedSolver::stage(&config.solver, &config.solver_sha256)
        .or_else(|detail| refuse(Class::SolverUnavailable, detail))?;
    if !has_policies(&candidate) {
        // No permit exists, so nothing is allowed, errs or widens.
        return Ok(Report::safe(0));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .or_else(|error| refuse(Class::Inconclusive, format!("no async runtime: {error}")))?;
    runtime.block_on(checks(
        config,
        staged.path(),
        inputs.policy_text,
        &candidate,
        &matrix,
        schema,
    ))
}

fn classify(error: SymccError) -> Report {
    let detail = error.to_string();
    let class = match error {
        SymccError::IncompleteSchema(_) | SymccError::ActionNotInSchema(_) => Class::InvalidSchema,
        SymccError::CompileError(_) | SymccError::PolicyNotWellTyped { .. } => {
            Class::UnsupportedConstruct
        }
        SymccError::SolverError(_) => Class::SolverUnavailable,
        SymccError::SolverUnknown => Class::SolverUnknown,
        SymccError::EncodeError(_)
        | SymccError::DecodeModel(_)
        | SymccError::ConcretizeError(_)
        | SymccError::ModelInvalid { .. }
        | SymccError::NoPolicies => Class::Inconclusive,
    };
    Report::refusal(class, detail)
}

/// One solver call under the analysis deadline.
async fn within<T>(
    deadline: tokio::time::Instant,
    call: impl Future<Output = Result<T, SymccError>>,
) -> Result<T, Report> {
    match tokio::time::timeout_at(deadline, call).await {
        Err(_elapsed) => refuse(Class::Timeout, "the analysis outlived its time limit"),
        Ok(result) => result.map_err(classify),
    }
}

/// A solver model becomes a reported counterexample only if the real evaluator, on the request
/// the runtime would build for it, shows the violation (`holds`). Otherwise it is `inconclusive`.
fn confirm(
    check: &'static str,
    model: &cedar_policy::Request,
    environments: usize,
    holds: impl FnOnce(&crate::replay::Realized) -> bool,
) -> Report {
    let Some(realized) = realize(model) else {
        return Report::refusal(
            Class::Inconclusive,
            format!("{check}: the solver's model names no request the runtime can build"),
        );
    };
    if holds(&realized) {
        Report::counterexample(check, realized.values(), environments)
    } else {
        Report::refusal(
            Class::Inconclusive,
            format!("{check}: the real evaluator does not reproduce the solver's model"),
        )
    }
}

fn permit(verdict: OperatorVerdict) -> bool {
    verdict == OperatorVerdict::Permit
}

/// Start the staged solver. The copy was written a moment ago, and another thread's `fork` can
/// still hold its write descriptor open: that shows as `ETXTBSY`, which clears in milliseconds.
async fn spawn_solver(command: &mut tokio::process::Command) -> Result<LocalSolver, Report> {
    let mut last = String::new();
    for _ in 0..40 {
        match LocalSolver::from_command(command) {
            Ok(solver) => return Ok(solver),
            Err(SolverError::Io(error))
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy =>
            {
                last = error.to_string();
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(error) => return refuse(Class::SolverUnavailable, error.to_string()),
        }
    }
    refuse(Class::SolverUnavailable, last)
}

async fn checks(
    config: &Config,
    solver_path: &Path,
    candidate_text: &str,
    candidate: &PolicySet,
    matrix: &Matrix,
    schema: &Schema,
) -> Result<Report, Report> {
    let deadline = tokio::time::Instant::now() + config.timeout;

    let mut command = tokio::process::Command::new(solver_path);
    // The solver gets no environment: nothing of the Host's reaches it, and it needs nothing.
    command
        .args(["--lang", "smt"])
        .env_clear()
        .kill_on_drop(true);
    let solver = spawn_solver(&mut command).await?;
    let mut compiler = CedarSymCompiler::new(solver).map_err(classify)?;
    let compiled_schema = CompiledSchema::new(schema).map_err(classify)?;

    let forbidden_text = matrix.forbidden.to_string();
    let approved_text = matrix.approved.to_string();
    let mut environments = 0_usize;

    let envs: Vec<RequestEnv> = schema.request_envs().collect();
    for env in &envs {
        environments += 1;
        for policy in candidate.policies() {
            let compiled =
                CompiledPolicy::compile(policy, env, &compiled_schema).map_err(classify)?;
            if let Some(model) = within(
                deadline,
                compiler.check_never_errors_with_counterexample_opt(&compiled),
            )
            .await?
            {
                return Err(confirm(
                    NEVER_ERRORS,
                    &model.request,
                    environments,
                    |real| real.verdict(candidate_text) == OperatorVerdict::Unavailable,
                ));
            }
        }

        let candidate_set =
            CompiledPolicySet::compile(candidate, env, &compiled_schema).map_err(classify)?;

        if has_policies(&matrix.forbidden) {
            let forbidden = CompiledPolicySet::compile(&matrix.forbidden, env, &compiled_schema)
                .map_err(classify)?;
            if let Some(model) = within(
                deadline,
                compiler.check_disjoint_with_counterexample_opt(&candidate_set, &forbidden),
            )
            .await?
            {
                return Err(confirm(FORBIDDEN, &model.request, environments, |real| {
                    permit(real.verdict(candidate_text)) && permit(real.verdict(&forbidden_text))
                }));
            }
        }

        let widening = if has_policies(&matrix.approved) {
            let approved = CompiledPolicySet::compile(&matrix.approved, env, &compiled_schema)
                .map_err(classify)?;
            within(
                deadline,
                compiler.check_implies_with_counterexample_opt(&candidate_set, &approved),
            )
            .await?
        } else {
            // An empty baseline approves nothing: every request the candidate allows is wider.
            within(
                deadline,
                compiler.check_always_denies_with_counterexample_opt(&candidate_set),
            )
            .await?
        };
        if let Some(model) = widening {
            return Err(confirm(WIDENING, &model.request, environments, |real| {
                permit(real.verdict(candidate_text)) && !permit(real.verdict(&approved_text))
            }));
        }
    }
    Ok(Report::safe(environments))
}

#[cfg(test)]
mod tests {
    //! What a wider environment would report: the proof is made in the runtime schema only. Needs
    //! the pinned cvc5; skipped locally with a stated reason when none is provisioned, never in CI.

    use super::*;
    use crate::pins::pins;
    use crate::schema::operator_schema_text;

    fn config() -> Option<Config> {
        let Some(path) = std::env::var_os("POLICY_CHECK_CVC5") else {
            assert!(
                std::env::var_os("CI").is_none(),
                "POLICY_CHECK_CVC5 is not set in CI: the real-solver tests never skip there"
            );
            eprintln!("SKIPPED: POLICY_CHECK_CVC5 names no provisioned cvc5 (scripts/policy-toolchain.sh fetch-cvc5)");
            return None;
        };
        Some(Config {
            solver: PathBuf::from(path),
            solver_sha256: pins()
                .expect("pins")
                .solver_sha256()
                .expect("pin")
                .to_owned(),
            timeout: Duration::from_secs(300),
        })
    }

    fn analyse_in(config: &Config, policy: &str, matrix: &str, schema_text: &str) -> Report {
        let dir = std::env::temp_dir().join(format!(
            "pc-widened-{}-{}",
            std::process::id(),
            policy.len()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("matrix.cedar");
        std::fs::write(&path, matrix).expect("matrix");
        let sha = sha256_hex(matrix.as_bytes());
        let inputs = Inputs {
            policy_text: policy,
            matrix: Some(MatrixFile {
                path: &path,
                sha256: &sha,
            }),
            schema_text: None,
        };
        let outcome = schema::parse(schema_text)
            .or_else(|error| refuse(Class::InvalidSchema, error))
            .and_then(|schema| run(config, &inputs, &schema));
        let _ = std::fs::remove_dir_all(&dir);
        match outcome {
            Ok(report) | Err(report) => report,
        }
    }

    #[test]
    fn a_wider_environment_is_never_safe_and_prints_nothing() {
        let Some(config) = config() else { return };
        let everything = "@matrix(\"forbidden\")\npermit(principal, action, resource);\n";
        // Attribute half: `context.attributes has group` is never true at runtime.
        let needs_attribute =
            "permit(principal, action, resource) when { context.attributes has group };";
        let wider =
            operator_schema_text().replace("attributes: {}", "attributes: { group?: String }");
        let report = analyse_in(&config, needs_attribute, everything, &wider);
        assert_ne!(report.result, Class::Safe, "{report:?}");
        assert!(
            report.request.is_none(),
            "an unbuildable request was printed"
        );
        // Entity-store half: no principal is ever `in` a group in the empty store.
        let needs_group = "permit(principal in Operator::Group::\"admins\", action, resource);";
        let with_group = operator_schema_text()
            .replace("entity Actor;", "entity Group;\n  entity Actor in [Group];");
        let report = analyse_in(&config, needs_group, everything, &with_group);
        assert_ne!(report.result, Class::Safe, "{report:?}");
        assert_ne!(report.result, Class::UnsupportedConstruct, "{report:?}");
    }
}
