//! Story 35.2 (AD-18, C-3) — the Host's one place for outbound HTTP policy.
//!
//! This slice holds the resolver of the operator's endpoint declarations. The factory that builds
//! every inner adapter and returns a `maos_domain::outbound::PolicedPort` lands in this file next.

use maos_domain::outbound_declaration::{DeclarationError, Declarations};
use std::ffi::OsString;

/// The environment name the Host key `outbound_private` reaches.
pub const DECLARATIONS_ENV: &str = "MAOS_OUTBOUND_PRIVATE";

/// `MAOS_OUTBOUND_PRIVATE` is set but does not declare what the grammar allows. Names the variable
/// and the position of the refused element; never carries the element.
#[derive(Clone, PartialEq, Eq)]
pub struct DeclarationsEnvError {
    detail: String,
}

impl DeclarationsEnvError {
    /// The refusal text: the variable name first, then why.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for DeclarationsEnvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{DECLARATIONS_ENV}: {}", self.detail)
    }
}

/// `main` prints an error it returns with `Debug`; the refusal must read as its text there.
impl std::fmt::Debug for DeclarationsEnvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for DeclarationsEnvError {}

impl From<DeclarationError> for DeclarationsEnvError {
    fn from(error: DeclarationError) -> Self {
        Self {
            detail: error.to_string(),
        }
    }
}

/// The declarations `MAOS_OUTBOUND_PRIVATE` carries, read once per boot: nothing declared when the
/// variable is unset. Under `maos serve` the Host file key has been placed in the variable by then,
/// so a set variable wins over the key.
///
/// # Errors
/// A set value that is empty, is not UTF-8, or holds a refused element.
pub fn declarations_from_env() -> Result<Declarations, DeclarationsEnvError> {
    declarations_from_var(std::env::var_os(DECLARATIONS_ENV))
}

/// [`declarations_from_env`] over an explicit value (`None` = unset).
///
/// # Errors
/// As [`declarations_from_env`].
pub fn declarations_from_var(
    value: Option<OsString>,
) -> Result<Declarations, DeclarationsEnvError> {
    let Some(value) = value else {
        return Ok(Declarations::default());
    };
    let text = value.to_str().ok_or_else(|| DeclarationsEnvError {
        detail: "the value is not UTF-8".to_owned(),
    })?;
    Ok(Declarations::parse(text)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::outbound_declaration::OutboundClass;

    #[test]
    fn unset_declares_nothing_and_set_empty_or_bad_is_refused_naming_the_variable() {
        assert!(declarations_from_var(None).expect("unset").is_empty());
        for bad in [
            "",
            "provider=http://localhost:11434",
            "nope=https://a.example:1",
        ] {
            let error = declarations_from_var(Some(bad.into())).expect_err(bad);
            assert!(error.to_string().starts_with(DECLARATIONS_ENV), "{error}");
            assert!(!error.to_string().contains("a.example"), "{error}");
        }
        let set = declarations_from_var(Some("kms=https://kms.example:443".into())).unwrap();
        assert_eq!(set.for_class(OutboundClass::Kms).len(), 1);
    }
}
