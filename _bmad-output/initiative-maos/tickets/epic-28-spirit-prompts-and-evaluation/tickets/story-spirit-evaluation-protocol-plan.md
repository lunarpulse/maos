---
title: "Spirit evaluation protocol review corrections"
type: bugfix
ticket: 1
created: '2026-11-30'
status: draft
baseline_revision: '2398d24849a71d8f32d4c0790fe5c7b7d6011c18'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: [docs/testing/proof-contract.md]
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Problem:** The landed Spirit evaluation protocol can accept incomplete or misleading evaluation evidence and its remaining review findings lack independent disposition and closing proof.

**Approach:** Correct the six recorded defects with deterministic offline regression evidence, then independently review and close against the original ruled protocol.

## Boundaries & Constraints

**Always:** Preserve the original ACs and operator rulings, including mean-based pass, majority Wilson intervals, calibrated floors and strict replay. Tests must be deterministic and macOS-portable. Fix design defects rather than relabeling them. Merge only after the v1.1.0 tag; independent GPT review is required, with Claude supplementary only. Run one real-tree negative plant at a time, restore it safely, record the red and final green; no retry-to-green.

**Never:** No paid runs without separate authorization; no lowering spec minima by assertion, changing cohort constants, or claiming offline replay establishes live generalization. The accepted pre-landing run 43770006257 is original AC5 evidence only, not proof of these corrections.

Historical source and evidence superseded as this plan's working record: `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md` (PR #22, discipline run 43823765832 and scoped findings).

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|---|---|---|---|
| Complete comparison | Valid reference and candidate, complete metrics and failures | Evaluate floors and one-decision tolerance | Report failures as a failing verdict |
| Incomplete evidence | Missing, mistyped or invalid metrics, floors, error arrays or controls | No passing report | Reject with diagnostic |
| Calibration and records | Valid unit-range minimum and ruled, complete measurement | Calculate and apply evidence-backed floor | Reject invalid minima, evidence or unruled under-spec measurement |
| Composition | Missing versus invalid or raised floor record | Missing uses defaults; raised record applies | Present malformed record refuses, never silently falls back |
| Identity | Versioned prompt and repeated recordings | Report actual prompt identity and consistent repeat provenance | Reject mismatched identity |

</frozen-after-approval>

## Code Map

- `xtask/src/eval_report.rs`: `per_row`, `halt_body`, `distill_body`, `aggregate`, `compare`, `calibrate`; current optional JSON conversions can erase evidence, compare iterates candidate metrics, and aggregate substitutes package version and a per-entry digest for template identity.
- `crates/maos-eval/src/halt_replay.rs`: `FloorRecord::apply` validates numeric ranges and recorded lower bound but not complete evidence or unruled mean below minimum.
- `crates/maos-bench/src/halt_eval.rs`: `evaluate` emits package `spirit_version`; `class_floors` reads records and falls back only on `NotFound`. Preserve signed sidecar compatibility.
- `spirits/butler/src/lib.rs`: `PROPOSAL_PROMPT_VERSION` and `PROPOSAL_PROMPT_TEMPLATE` define actual versioned template. Existing `spirits/butler/eval/floors.toml` and `spirits/butler/tests/halt_live_baseline_28_2.rs` bind historical digest semantics; migrate affected readers and evidence consistently, without fabricating live results.
- `xtask/tests/spirit_eval_protocol_28_1.rs`, `xtask/tests/fixtures/eval-report/`, `crates/maos-eval/tests/floor_record_28_1.rs`: existing hermetic coverage and fixtures; extend rather than replace. `docs/research/spirit-evaluation-protocol.md` documents present identity and floor semantics.

## Tasks & Acceptance

**Execution:**
- [ ] **Finding 1:** `xtask/src/eval_report.rs`, `xtask/tests/spirit_eval_protocol_28_1.rs` — validate complete required reference and candidate metric sets for each eval, correct directions, finite unit bounds, and typed failure evidence; reject missing or inconsistent data before comparison, retaining the one-decision rule.
- [ ] **Finding 2:** `xtask/src/eval_report.rs`, `xtask/tests/spirit_eval_protocol_28_1.rs`, fixtures — require well-typed, complete format-error rows, mandatory halt floors and distill controls/structural-failure lists on every repeat; reject missing, duplicate, unknown or malformed evidence instead of discarding it.
- [ ] **Finding 3:** `xtask/src/eval_report.rs`, `xtask/tests/spirit_eval_protocol_28_1.rs` — reject non-finite and outside-[0,1] calibration minima before calculation; test both endpoints and invalid values while preserving the spec-change refusal.
- [ ] **Finding 4:** `xtask/src/eval_report.rs`, `crates/maos-bench/src/halt_eval.rs`, related prompt producers/readers, tests and `docs/research/spirit-evaluation-protocol.md` — carry the actual prompt version and template SHA-256, distinguish per-entry hashes, validate identity across repeats, and migrate affected fixtures and floor evidence without misrepresenting historical measurements.
- [ ] **Finding 5:** `crates/maos-eval/src/halt_replay.rs`, `crates/maos-eval/tests/floor_record_28_1.rs` — validate nonempty, well-formed floor evidence including positive k, unit-range spec minimum, prompt identity and nonblank ruling; refuse an unruled measured mean below its spec minimum consistently with calibration.
- [ ] **Finding 6:** `crates/maos-bench/src/halt_eval.rs` and composition tests — exercise real floor-loading path with isolated temporary records: raised floors affect evaluation, malformed records error, absent records alone use defaults. Avoid writes to shared checked-in records and test interference.
- [ ] **Disposition and proof:** map each finding and original AC to tests and the Blind, Edge, Acceptance and Test-Infrastructure axes; record independent GPT findings and disposition, reviewer-focused execution, real-tree planted-red receipt, final-tree checks and limitations under the current proof contract. Obtain final-tree hosted discipline proof before closure; distinguish it from historical run 43823765832.

**Acceptance Criteria:**
- Given valid complete reports, when compared, then the original calibrated-floor and one-decision rules decide the outcome; given missing or invalid evidence, when aggregated or compared, then it cannot pass.
- Given a record or calibration input, when its evidence is invalid or its unruled measurement misses the minimum, then it is refused; given a valid raised record, when composed, then its floor governs evaluation.
- Given repeated evaluations, when reported, then prompt version and template hash identify the actual prompt and mismatched repeat identity is rejected.
- Given the final correction tree, when independently reviewed and verified, then all six findings have evidence-backed dispositions and outstanding proof is not described as complete.

## Open Questions

1. **AC3 seed-model exception — RESOLVED (operator 2026-11-30): no exemption.** Enforce the approved AC3 manifest model-match rule; resolve the incompatible Orchestrator seed evidence without calling it live provenance.

## Implementation Notes

## Plan Change Log

## Review Triage Log

## Verification

Run focused commands on the final tree and record exact results and wall-clock; add directly affected caller tests discovered during migration. Each plant changes one real-tree control at a time, records its expected red, and is restored before the next check; no retry-to-green.

- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e281 cargo test -p xtask --test spirit_eval_protocol_28_1 --locked --offline`
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e281 cargo test -p maos-eval --test floor_record_28_1 --locked --offline`
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e281 cargo test -p maos-bin --test eval_halt_18_2 --test eval_halt_orchestrator --locked --offline`
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e281 cargo test -p butler --test halt_live_baseline_28_2 --locked --offline`

Independent reviewer runs applicable focused suites and gates per `docs/testing/proof-contract.md`; obtain the final-tree discipline receipt and closing status-reader proof when closure is authorized. No hosted or paid execution is asserted by this plan.
