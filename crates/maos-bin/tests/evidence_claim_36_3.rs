#![forbid(unsafe_code)]

//! Story 36.3: the claim row of `RELEASE-HOLDS.md` and the backup order, as text. A required phrase
//! that is missing fails the test: deleting a sentence of the row, or reversing the order in one of
//! the two places that state it, is a red. White space is collapsed before every search, so a
//! re-wrapped line does not matter.

use std::path::PathBuf;

fn repo(path: &str) -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path);
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The section "Claim boundaries — Epic 36 release (evidence core)" up to the next `## ` heading.
fn claim_section() -> String {
    let text = repo("RELEASE-HOLDS.md");
    let heading = "## Claim boundaries — Epic 36 release (evidence core)";
    let start = text.find(heading).expect("the evidence core claim section");
    let rest = &text[start + heading.len()..];
    let end = rest.find(" ## ").unwrap_or(rest.len());
    rest[..end].to_owned()
}

/// Every statement the acceptance list and the contract's erasure limits require, by a phrase of
/// the operator's words. Row ids are checked too: the rows start at `36-3.a`.
const REQUIRED: &[(&str, &str)] = &[
    ("threat table", "A1 (writes the SQLite files and the segments"),
    ("threat table A2", "A2 (holds the audit seed and the signer state"),
    ("threat table A3b", "nothing holds against A3b"),
    ("a head attests what the store held when signed", "A head attests what the store held when it was signed"),
    ("the unsigned window", "A change to a row before the cycle first leafs it is invisible"),
    ("rows appended during a backfill stay unleafed", "Rows appended while a backfill runs stay unleafed until the backfill ends"),
    ("hours for 56 million rows", "for a log of 56 million rows the backfill takes hours"),
    ("side tables", "Side tables are outside the tree"),
    ("side table names", "`transparency_log_retractions`"),
    ("erased payloads not verifiable", "Erased payloads are not verifiable"),
    ("replaced rows verify only the replacement", "replaced rows verify only the replacement"),
    ("pre-tree history", "Pre-tree history is attested as held at backfill"),
    ("exit 3 whenever history was backfilled", "The verifier exits 3 whenever history was backfilled"),
    ("resume", "`resume` can rewind to a reproducible head and abandon later ones"),
    ("resume receipt", "The receipt is shipped in every later bundle"),
    ("paired restore", "Restoring the database and the signer state together is a silent fork"),
    ("two principals", "signer separation needs two principals"),
    ("backup order", "Back up in this order: the signer state first, then the database"),
    ("a1 precondition", "the database writer and the signer-file owner must run as two principals"),
    ("retired key pc receipts", "can forge a `pc` scrub receipt or an expiry receipt only below its `valid_through_size`"),
    ("retired key other receipts", "the key can forge those three with any content"),
    ("receipt attests the act", "A receipt attests the act, not its authorisation"),
    ("downgrade", "Mutation under a downgraded binary is unsupported"),
    ("scoped erasure claim", "are not recoverable through SQLite, the evidence bundle or the Host's files"),
    ("not claimed: backups", "Not claimed: data deleted before the upgrade"),
    ("erasure limit header_only_id", "A principal id that occurs only in a header column is not scrubbed"),
    ("erasure limit forget_completion_row", "forget completion row written before story 36.6-B keeps a guessable digest"),
    ("the forget rows written before 36.6-B carry the id readable", "the forgotten principal's id, readable, is in every such bundle"),
    ("the forget rows written after 36.6-B carry none", "Rows written after it carry no id"),
    ("the held rows written before 36.6-B carry the id", "`principal.forget.held` rows in clear"),
    ("the operator completion row holds the id as bytes before 36.6-B", "it stores the forget's report, with the id and the receipt's copy of it, as a byte array"),
    ("the old uninstall scope row names the principals", "a `principal.uninstall.scope` row written before story 36.6-B names the uninstalled Spirit's principals in clear"),
    ("the new uninstall scope row does not", "the principals are in the log's `uninstall_open` table until the `principal.uninstall.erased` row deletes them"),
    ("a keyless Host", "A Host without its evidence key"),
    ("erasure limit dimensional_scrub", "A dimensional scrub keeps the five committed columns"),
    ("erasure limit side_tables", "outside the tree and outside this scrub"),
    ("erasure limit clear_fields", "`frame_id`, `timestamp_ns`, `spirit_pid`, `boot_nonce`, `kind` and `origin` of a scrubbed row stay"),
    ("erasure limit unverifiable_after_erasure", "the database values left after a scrub are unauthenticated"),
    ("erasure limit before_36_2_B", "A row scrubbed before story 36.2-B keeps its five columns"),
    ("the cost", "cannot be verified"),
    ("the cost names the columns", "`from_spirit_id`, `to_spirit_id`, `capability_token`, `intent` or `correlation_id`"),
    ("a scrubbed frame cannot be retracted", "A scrubbed frame can no longer be retracted"),
    ("shard logs and the Postgres target", "the per-team shard logs are not leafed, signed or exported; the Postgres migration target is not checkpointed"),
    ("the container image", "the container image carries no offline evidence"),
    ("not externally witnessed", "`not externally witnessed`"),
];

#[test]
fn the_claim_section_states_every_limit_the_contract_lists() {
    let section = claim_section();
    for (what, phrase) in REQUIRED {
        assert!(
            section.contains(&phrase.split_whitespace().collect::<Vec<_>>().join(" ")),
            "the claim row does not state {what}: `{phrase}`"
        );
    }
    for id in ["36-3.a", "36-3.h", "36-3.t"] {
        assert!(section.contains(&format!("| {id} |")), "row {id}");
    }
}

/// The two places that give the backup order say it the same way round.
#[test]
fn the_run_guide_and_the_verifier_readme_state_the_backup_order() {
    for path in [
        "docs/maos.dev/run-maos.md",
        "tools/verify-evidence/README.md",
    ] {
        let text = repo(path).replace("**", "");
        let signer = text
            .find("signer state first, then the database")
            .unwrap_or_else(|| {
                panic!("{path} does not state `signer state first, then the database`")
            });
        assert!(
            !text.contains("database first, then the signer state"),
            "{path} states the order the wrong way round"
        );
        assert!(signer > 0);
    }
}

#[test]
fn the_export_warning_names_the_five_columns_and_the_forget_completion_row() {
    let source = maos_iac::adapter::transparency_log::EXPORT_WARNING;
    for needle in [
        "from_spirit_id, to_spirit_id, capability_token, intent, correlation_id",
        "the forget completion row, whose correlation_id is a keyed digest of the forgotten principal and the reason",
        "rows written before this change carry the forgotten principal's id",
        "and rows written after it do not",
        "principal.forget.held rows readable",
        "also holds the forget's report, with the id, as a byte array",
        "a principal.uninstall.scope row written before this change, which names the uninstalled Spirit's principals readable",
        "a row that a dimensional scrub changed before a head covered it",
    ] {
        assert!(source.contains(needle), "the export warning lacks `{needle}`");
    }
}
