---
title: "Make the private evaluation reproducible without publishing cases"
type: feature
ticket: 7
created: 2026-12-03
status: done
baseline_revision: e4e81255f9766a3e042e4d20e91230598f940394
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick-receipts, quick-acceptance]
review_loop_iteration: 1
followup_review_recommended: false
context:
  - examples/workflows/README.md
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** Format-2 live comparison proves exact labels but does not disclose quote text or score evidence sufficiency.

**Approach:** Add one offline operator CLI and black-box synthetic tests. Score both plans, preserve scheduled-case denominators, verify source and artifact receipt digests, and export no private literals by default.

## Boundaries & Constraints

**Always:** Standard library Python; no calls to models; derive scores from receipts and reconcile report counters. Reject incomplete/invalid evidence before printing results. The operator supplies a trusted manifest from execution; hashes are not signatures.

**Never:** Modify the Rust workflow, runtime policy, or model pins; copy private inputs into the repo; implement experiment runner or choose a model in this story.

## I/O & Edge-Case Matrix

| Scenario | Input / state | Expected behavior |
|---|---|---|
| Short adequate quote | Receipt matches a contiguous substring containing a decisive span, but not the exact label | Decision and sufficiency pass; exact does not |
| Insufficient quote / wrong boolean | Valid receipts, but missing a decisive span or wrong boolean | Sufficiency misses; a ready decision on a gold hold increases false-ready |
| Abstention | Complete report with a case error | Included in denominator, classified, no correctness credit |
| Bad provenance | Changed cases/rubric/report/revision, invalid receipt or inconsistent counters | Nonzero, no summary, no private text in error |

</intent-contract>

## Code Map

- `crates/maos-topology/src/run.rs`: two-step artifact receipts; digest is compact UTF-8 JSON tuple `[schema_id, fields]` with lexical schema field order. Successful quote is nonblank and a contiguous excerpt substring. `catalog.rs` and `lib.rs` define validation and serializer.
- `crates/maos-bin/src/workflow.rs` and `examples/workflows/README.md`: format-2 reports separate decision and exact evidence. Baseline intentionally ends `request_order` where candidate expects `hold_for_procurement`.

## Tasks & Acceptance

- [x] `examples/workflows/score_invoice_evidence.py`: validate the bundle, recover receipt-bound evidence, and emit aggregate scores.
- [x] `scripts/tests/test_score_invoice_evidence.py`: public synthetic CLI checks for acceptance and refusal cases.
- [x] `examples/workflows/README.md`: document the scorer and evidence custody.

Given a self-contained bundle, the CLI re-derives decision, exact, sufficient, joint, and false-ready counts, plus abstentions and actual-call timing for each plan. Given invalid or unbound input, it reports only a fixed non-sensitive error and exits nonzero. Given a valid bundle, no IDs or evidence text appear without an explicit private flag; per-case flags never carry excerpts or quotes.

## Design Notes

Command: `python3 examples/workflows/score_invoice_evidence.py --cases CASES --rubric RUBRIC --report REPORT --manifest MANIFEST [--case-scores]`. Cases are existing MAOS comparison case JSON; rubric is a JSON map keyed by case ID to `{group, sufficient_spans_any: [string...]}`. Operator manifest keys: `format: 1`, `cases_sha256`, `rubric_sha256`, `report_sha256`, `prompt_sha256`, `baseline_revision`, `candidate_revision`; all six values after `format` are 64 lower-case hexadecimal strings. The manifest commits to the supplied run, including prompt digest, which the scorer propagates but cannot verify without the operator’s original prompt input. Reports are format 2, mode live, repeat 1. Scorer JSON: `cases_sha256`, `rubric_sha256`, `prompt_sha256`, `plans` keyed by baseline/candidate. Plan keys: `scheduled`, `completed`, `decision`, `exact`, `sufficient`, `joint`, `false_ready`, `hold_cases`, `abstained`, `abstention_reasons`, `calls`, `input_tokens`, `output_tokens`, `latency_ms_total`, `latency_ms_max`, and `by_group` case metric aggregates. Optional `case_scores` adds ordered arrays keyed by plan, with case ID and boolean metric flags; private only.

## Implementation Notes

## Plan Change Log

## Review Triage Log

### 2026-12-03 — Receipt and acceptance review

- Receipt lens: all rubric alternatives now validated; only the four public group names can appear; route validation distinguishes baseline from candidate; the Rust citation refusal counts as abstention; impossible call or latency totals are refused; verified report and revision digests remain visible; no recovery work on two abstentions; the CLI guide states the pre-inference length limit; blank checks follow Rust whitespace.
- Acceptance lens: the rebound-rubric and mismatch rejections now actually exercise their named cases; impossible calls are negative fixtures; a valid second alternative is scored; assertions cover stratum totals; documentation names public strata, rate denominators, and latency units.
- Epic verification lens: fixed reused or noncanonical run IDs and reports that omit a required counted inference attempt. Tests now isolate ID/group collisions, assert each case's completed/abstained flags, require fixed refusal text, and include a settled call beyond the deadline.

### 2026-12-08 — Scorer review

- Exact pinned artifact errors are normalized; fractional counters are refused. All 29 focused tests passed, and offline reproof reproduced all four saved scores byte for byte and matched all eight canonical plan revisions.

## Verification

- `python3 -m unittest discover -s scripts/tests -p test_score_invoice_evidence.py` from the epic worktree.
- `xtask check-ticket-tree --json` against the epic worktree.

## Auto Run Result

Status: done

- Final scorer: 30 public CLI tests passed. The pinned v5 scorer and the final scorer reproduced all four saved v5 scores byte for byte; all eight canonical plan revisions matched.
- Both retained v3 reports reproduced their original aggregate counts in a compatibility check. This does not supply the missing historical plan-to-prompt/rubric provenance.
- `xtask check-ticket-tree --json` and `git diff --check` passed. No inference was performed for this ticket.
- Required scoped `cargo run --locked --offline -p xtask -- prepush --json` on delivery commit `fb7ee531` exited 0; gate wall time 58.731 s (47 passes, six skips, no diagnostics). The receipt is local; hosted discipline remains required.
- On the v5 delivery tree, local pre-push exited 1 after 706.376 s (47 passes, five skips, `scoped-nextest` exit 100). The container cannot run the delegated systemd harness. The operator authorized exact-head hosted discipline to substitute for local pre-push on PR #72 only; no hosted gate is waived.
- [Hosted discipline for PR #72](https://github.com/lunarpulse/maos/actions/runs/48530826110) passed on `f62a7c78769dcd5a006e1885e1b89570259b96aa` (129 successful checks, three skipped). The PR merged at `2e412d4b4094d6167ef57d5f35b3b3a524fa4149`.
