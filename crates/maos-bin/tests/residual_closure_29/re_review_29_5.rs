//! Story 29.5 — the round-two re-review keeps its matrix in its own plan; this module only
//! witnesses that the plan is tracked and still records the matrix (AC1, "Review matrix").

use std::path::PathBuf;

fn plan() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../_bmad-output/initiative-maos/tickets/epic-29-residual-closure/tickets/\
         story-round-two-re-review-plan.md",
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "the 29.5 plan must be tracked at {}: {error}",
            path.display()
        )
    })
}

#[test]
fn the_29_5_plan_exists_and_records_its_review_matrix() {
    let plan = plan();
    assert!(
        plan.lines()
            .any(|line| line.starts_with("## AC1") && line.contains("Review matrix")),
        "the 29.5 plan must keep its AC1 review matrix section"
    );
}
