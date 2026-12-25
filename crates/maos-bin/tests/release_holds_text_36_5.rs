#![forbid(unsafe_code)]

//! E36-REQ-55, -205, -206 (story 36.5, the exit check on the final tree): the claim row of
//! `RELEASE-HOLDS.md` states every key of `writer_interlock.erasure_limits`, the cost of an
//! erasure (`leaf_and_tree.retained_after_scrub.cost`), that restoring the database and the signer
//! state together is a silent fork and that signer separation needs two principals, and that a
//! receipt attests the act, not its authorisation; the Epic 22 row states the 184-day floor, not
//! 90. The story adds a missing statement and rewrites none, so this test names a phrase of each.
//!
//! PLANTED RED: delete one of the phrases from `RELEASE-HOLDS.md` (for example the row that begins
//! "A principal id that occurs only in a header column"): this test names it and fails.

use std::path::Path;

fn read(path: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path),
    )
    .unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// `(what the statement is, a phrase the row uses for it)`.
const CLAIM_ROW: &[(&str, &str)] = &[
    // writer_interlock.erasure_limits, key by key.
    ("erasure_limits.header_only_id", "A principal id that occurs only in a header column is not scrubbed"),
    ("erasure_limits.header_only_id (columns)", "`from_spirit_id`, `to_spirit_id`, `intent`, `correlation_id` or `capability_token`"),
    ("erasure_limits.forget_completion_row", "forget completion row written before story 36.6-B keeps a guessable digest"),
    ("erasure_limits.forget_rows_36_6", "forget rows written before story 36.6-B carry the principal's id readable"),
    ("erasure_limits.dimensional_scrub", "A dimensional scrub keeps the five committed columns"),
    ("erasure_limits.side_tables", "Side tables outside the scrub"),
    ("erasure_limits.clear_fields", "The clear columns of a scrubbed row stay"),
    ("erasure_limits.unverifiable_after_erasure", "the database values left after a scrub are unauthenticated"),
    ("erasure_limits.before_36_2_B", "A row scrubbed before story 36.2-B keeps its five columns"),
    // leaf_and_tree.retained_after_scrub.cost.
    ("retained_after_scrub.cost", "an auditor can no longer check them"),
    ("retained_after_scrub.cost (still verifiable)", "Still verifiable: the position, `frame_id`, the time, `spirit_pid`, `boot_nonce`, `kind`, `origin`, and that a signed scrub receipt names the commitment"),
    // E36-REQ-205.
    ("E36-REQ-205 silent fork", "Restoring the database and the signer state together is a silent fork"),
    ("E36-REQ-205 two principals", "signer separation needs two principals"),
    ("E36-REQ-205 two principals (precondition)", "different operating-system principal from the signer-file owner"),
    // E36-REQ-206.
    ("E36-REQ-206", "A receipt attests the act, not its authorisation"),
];

#[test]
fn the_claim_row_states_every_erasure_limit_the_cost_the_silent_fork_and_the_receipt_limit() {
    let holds = read("RELEASE-HOLDS.md");
    let section = holds
        .split("## Claim boundaries — Epic 36 release (evidence core)")
        .nth(1)
        .expect("the evidence core section of RELEASE-HOLDS.md")
        .split("\n## ")
        .next()
        .expect("the section body");
    let missing: Vec<_> = CLAIM_ROW
        .iter()
        .filter(|(_, phrase)| !section.contains(phrase))
        .map(|(what, _)| *what)
        .collect();
    assert!(
        missing.is_empty(),
        "RELEASE-HOLDS.md no longer states: {missing:?}"
    );
}

#[test]
fn the_epic_22_row_states_the_184_day_floor_and_not_90() {
    let holds = read("RELEASE-HOLDS.md");
    let row = holds
        .lines()
        .find(|line| line.starts_with("| 22-6.b "))
        .expect("row 22-6.b");
    assert!(row.contains("184"), "{row}");
    assert!(!row.contains("at least 90"), "{row}");
    let guide = read("docs/maos.dev/run-maos.md");
    assert!(guide.contains("**at least 184**"));
    assert!(!guide.contains("**at least 90**"));
    assert_eq!(maos_iac::adapter::transparency_log::KEEP_FLOOR_DAYS, 184);
}
