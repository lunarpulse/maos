//! The refrozen Hello and Nash packets prove local conformance only.
//!
//! Pin the revised bytes and report the evidence still required for scoring.
//! A source freeze is neither a runtime authority record nor a provider replay.

use maos_eval::onboarding_gate_corpus::sha256_hex;

const HELLO_BYTES: &[u8] =
    include_bytes!("../../../../tests/fixtures/spirit-eval-28-4/hello-v2.json");
const NASH_BYTES: &[u8] =
    include_bytes!("../../../../tests/fixtures/spirit-eval-28-4/nash-v3.json");
const HELLO_SHA256: &str = "23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064";
const NASH_SHA256: &str = "d2122f15e81220b753235c0ee93841c8f47f266cb701280f3322a2156e7858e2";

const WITHHELD: &str = "all denominators withheld; no model failure counted; no exit pass claimed";

const HELLO_MISSING: &str =
    "hello-v2.json is frozen for local conformance only: missing case-bound issuance, policy and SQLite resolver evidence, and authentic exact-pin replay";
const NASH_MISSING: &str =
    "nash-v3.json is frozen for local conformance only: missing independently admitted holdouts and authentic exact-pin replay";

fn refusal(class: &str, reason: &str) -> String {
    format!("replay admission blocked for `{class}`: {reason}\n{WITHHELD}")
}

/// Refuse a digest mismatch before reporting a recognized packet's missing evidence.
fn admission(class: &str, bytes: &[u8]) -> String {
    let (pin, missing) = match class {
        "hello-spirit" => (HELLO_SHA256, HELLO_MISSING),
        "nash" => (NASH_SHA256, NASH_MISSING),
        other => {
            return refusal(
                other,
                &format!("[fixture_class_unpinned]: class `{other}` has no pinned local packet"),
            );
        }
    };
    let actual = sha256_hex(bytes);
    if actual != pin {
        return refusal(
            class,
            &format!("[fixture_sha256_mismatch]: expected sha256 {pin}, got {actual}"),
        );
    }
    refusal(class, missing)
}

/// Why admission is blocked for `class` in the current frozen fixture revision.
pub(super) fn rejected(class: &str) -> String {
    let bytes = match class {
        "hello-spirit" => HELLO_BYTES,
        "nash" => NASH_BYTES,
        _ => &[],
    };
    admission(class, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_refrozen_packets_report_missing_authentic_evidence() {
        let hello = rejected("hello-spirit");
        assert!(hello.contains("hello-v2.json"), "{hello}");
        assert!(hello.contains("missing case-bound issuance, policy and SQLite resolver evidence"));
        let nash = rejected("nash");
        assert!(nash.contains("nash-v3.json"));
        assert!(nash.contains("missing independently admitted holdouts"));
        for text in [hello, nash] {
            assert!(text.contains("authentic exact-pin replay"));
            assert!(text.ends_with(WITHHELD));
        }
    }

    #[test]
    fn drifted_bytes_are_refused_before_any_audit_is_reported() {
        for (class, bytes) in [("hello-spirit", HELLO_BYTES), ("nash", NASH_BYTES)] {
            let mut drifted = bytes.to_vec();
            drifted.push(b' ');
            let text = admission(class, &drifted);
            assert!(text.contains("[fixture_sha256_mismatch]"), "{class}");
            assert!(!text.contains("authentic exact-pin replay"), "{class}");
            assert!(text.ends_with(WITHHELD));
        }
    }

    #[test]
    fn unknown_class_is_refused() {
        let text = admission("mira", &[]);
        assert!(text.contains("[fixture_class_unpinned]"));
        assert!(text.ends_with(WITHHELD));
    }
}
