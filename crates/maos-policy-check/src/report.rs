//! The typed result of one analysis. Every class other than `Safe` is a refusal: the gate that
//! acts on them (Story 43.13) keeps the previous policy for all of them.

use serde::Serialize;

/// The nine refusal classes of the contract (`policy.refusal`) and the one passing class.
/// They are distinct values with distinct exit codes: no two are ever collapsed into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Every check held in every request environment, proven by the solver.
    Safe,
    /// The schema given to the tool does not parse or is not complete.
    InvalidSchema,
    /// The policy does not parse, or is not well typed against the runtime request shape
    /// (an attribute or entity type the runtime cannot supply), or uses a construct the
    /// symbolic compiler does not support.
    UnsupportedConstruct,
    /// A request the REAL evaluator reproduces violates a check.
    Counterexample,
    /// The analysis outlived its wall-clock limit.
    Timeout,
    /// The solver answered `unknown`.
    SolverUnknown,
    /// The solver is missing, is not the pinned executable, or died.
    SolverUnavailable,
    /// The solver produced a model the real evaluator does not reproduce, or a model that
    /// could not be decoded. Never a pass and never reported as a counterexample.
    Inconclusive,
    /// The schema given to the tool differs from the schema of the runtime request shape.
    SchemaMismatch,
    /// The matrix is absent, unreadable, not the pinned digest, or malformed.
    MatrixMissing,
}

impl Class {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::InvalidSchema => "invalid_schema",
            Self::UnsupportedConstruct => "unsupported_construct",
            Self::Counterexample => "counterexample",
            Self::Timeout => "timeout",
            Self::SolverUnknown => "solver_unknown",
            Self::SolverUnavailable => "solver_unavailable",
            Self::Inconclusive => "inconclusive",
            Self::SchemaMismatch => "schema_mismatch",
            Self::MatrixMissing => "matrix_missing",
        }
    }

    /// Process exit code. `0` is the only pass; `2` is reserved for a usage error.
    #[must_use]
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Safe => 0,
            Self::Counterexample => 10,
            Self::InvalidSchema => 11,
            Self::UnsupportedConstruct => 12,
            Self::Timeout => 13,
            Self::SolverUnknown => 14,
            Self::SolverUnavailable => 15,
            Self::Inconclusive => 16,
            Self::SchemaMismatch => 17,
            Self::MatrixMissing => 18,
        }
    }
}

/// The values of one request, as the real evaluator ran it. Request values only: no
/// environment, no bearer, no assertion and no attribute value ever reach this struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestValues {
    pub actor_kind: String,
    pub principal: String,
    pub action: String,
    pub resource_kind: String,
    pub resource_id: String,
}

/// The verified-attribute names the Host admits into `context.attributes`: none. The schema's
/// `attributes: {}` and every `safe` rest on it, so every report states it. If the Host ever
/// admits an attribute, a `safe` made under this assumption no longer holds (43.13 must refuse a
/// report whose assumption differs from the Host's). `tests/allowlist.rs` holds it to the Host.
pub const ASSUMED_ATTRIBUTE_ALLOWLIST: &[&str] = &[];

/// What the tool prints on stdout (as JSON) and returns to its caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub result: Class,
    /// Short reason; for `counterexample` it names nothing but the check.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The check that failed: `never_errors`, `approved_forbidden_authorizations` or
    /// `no_unapproved_widening_against_matrix`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<&'static str>,
    /// Present only for `counterexample`, and only after the real evaluator reproduced it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<RequestValues>,
    /// Request environments (one per action) the checks ran in; `0` for a refusal before
    /// any solver call.
    pub environments: usize,
    /// The attribute allowlist the proof assumes ([`ASSUMED_ATTRIBUTE_ALLOWLIST`]).
    pub assumed_attribute_allowlist: &'static [&'static str],
}

impl Report {
    #[must_use]
    pub fn refusal(class: Class, detail: impl Into<String>) -> Self {
        Self {
            result: class,
            detail: detail.into(),
            check: None,
            request: None,
            environments: 0,
            assumed_attribute_allowlist: ASSUMED_ATTRIBUTE_ALLOWLIST,
        }
    }

    #[must_use]
    pub fn safe(environments: usize) -> Self {
        Self {
            result: Class::Safe,
            detail: String::new(),
            check: None,
            request: None,
            environments,
            assumed_attribute_allowlist: ASSUMED_ATTRIBUTE_ALLOWLIST,
        }
    }

    #[must_use]
    pub fn counterexample(
        check: &'static str,
        request: RequestValues,
        environments: usize,
    ) -> Self {
        Self {
            result: Class::Counterexample,
            detail: String::new(),
            check: Some(check),
            request: Some(request),
            environments,
            assumed_attribute_allowlist: ASSUMED_ATTRIBUTE_ALLOWLIST,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Class; 10] = [
        Class::Safe,
        Class::InvalidSchema,
        Class::UnsupportedConstruct,
        Class::Counterexample,
        Class::Timeout,
        Class::SolverUnknown,
        Class::SolverUnavailable,
        Class::Inconclusive,
        Class::SchemaMismatch,
        Class::MatrixMissing,
    ];

    #[test]
    fn every_class_has_its_own_name_and_exit_code() {
        for (index, left) in ALL.iter().enumerate() {
            for right in &ALL[index + 1..] {
                assert_ne!(left.as_str(), right.as_str());
                assert_ne!(left.exit_code(), right.exit_code(), "{left:?} / {right:?}");
            }
        }
        assert_eq!(Class::Safe.exit_code(), 0);
        assert!(ALL[1..].iter().all(|class| class.exit_code() > 2));
    }

    #[test]
    fn the_serialized_name_is_the_documented_name() {
        for class in ALL {
            let json = serde_json::to_string(&class).expect("serialize");
            assert_eq!(json, format!("\"{}\"", class.as_str()));
        }
    }
}
