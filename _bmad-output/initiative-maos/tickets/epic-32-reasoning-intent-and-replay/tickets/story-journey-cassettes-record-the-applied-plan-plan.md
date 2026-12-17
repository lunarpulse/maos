---
title: 'Journey cassettes record the applied plan'
type: feature
ticket: '3'
created: '2026-12-17'
status: in-progress
baseline_revision: '8f9174a28ad2f402b7552cd6b57a71d631291cc1'
route: full
route_source: auto
risk: medium
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - _bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-journey-cassettes-record-the-applied-plan.md
warnings: [multiple-goals]
deferred: []
---

<intent-contract>

## Intent

**Problem:** A journey cassette records the prompt hash but not what the caller asked for or what the provider applied, so a changed temperature, output cap, model or effort between recording and replay replays silently.

**Approach:** New recordings are `maos.journey.cassette/v2` entries carrying the canonical request-side plan digest, the recorded `Applied`, and the optional reasoning-token breakdown; strict replay compares the digest for v2 entries only. Every committed v1 cassette stays byte-exact and is labeled by the reader (`seed` or `unrecorded-v1`).

## Boundaries & Constraints

**Always:** committed cassettes, pinned SHAs and frozen fixtures stay byte-identical; v1 parses exactly as before; nothing defaults for a v2 entry; diagnostics name an entry index, never a value; the kernel source and baseline are untouched.

**Never:** rewrite, re-pin or re-record a committed cassette (stop `blocked on operator ruling for cassette rewrite` if a criterion needs it); touch Spirit archives or frozen packets; add a domain variant, dependency, feature, WIT or workflow change; make a live provider call; invent a continuation handle.

</intent-contract>

## Code Map

Re-measured at the build start (HEAD `8f9174a2`, after 32.1 and 32.2); the story's line cites predate 32.2.

- `crates/maos-bin/src/cassette_replay.rs` -- `parse` l.36, `complete_ref` l.160, `CassetteRecorder::record` l.291 and `flush` l.321, `attributed_to_pin` l.401 (the 32.2 replay-safe guard: a published observation decides, an empty slot needs the reply's own model to name the pin, no slot is not held to it), `CassetteRecordProvider::complete` l.463. The story cited `record` l.325-355 and `complete` l.445-470.
- `crates/maos-bin/src/model_attribution.rs` -- `intent_json` l.88 and `applied_json` l.103 (story: l.78-120). Binary module (also `#[path]`-included by `tests/model_attribution_cost_f1.rs` and `tests/reasoning_intent_applied_32_1.rs`); both helpers move to the library.
- `crates/maos-bin/src/inference_plan.rs` (new) -- the one definition of `intent_json`, `applied_json`, `plan_sha256`.
- `crates/maos-bin/src/main.rs` -- composition sites, unchanged: coverage prints from the library constructors.
- Readers that must accept v2 (none checks `schema_version`, none rejects unknown entry keys, re-measured): `crates/maos-bench/src/distill_eval.rs` l.999, l.1026, l.1337-1356; `crates/maos-bench/src/halt_eval.rs` l.806-815; `crates/maos-eval/src/distill_replay.rs` l.500, l.1313-1330, l.1394-1459; `xtask/src/eval_report.rs` l.1860, l.2342-2350 (survey signature over prompt hash and text only), l.2917; `xtask/src/eval_report/halt_evidence.rs` l.177-188.
- Live-baseline identity checks `spirits/researcher/tests/distill_live_baseline_28_3.rs:93`, `spirits/butler/tests/halt_live_baseline_28_2.rs:64`; provenance gate `crates/maos-journey-test/tests/cassette_provenance_15_6.rs`.
- Frozen, never edited: `crates/maos-journey-test/cassettes/**`, `examples/workflows/*.cassette.json`, `xtask/tests/fixtures/eval-report/*`, `spirits/*/tests/fixtures/*.json`, `crates/maos-bench/src/spirit_replay/`, `tests/fixtures/spirit-eval-28-4/`, `crates/maos-kernel-core`.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-bin/src/inference_plan.rs`, `model_attribution.rs`, `lib.rs` -- move the intent/applied shapes into the library and add `plan_sha256` over an explicit-key-order canonical string -- one definition for the frame and the recorder (Boundary A)
- [x] `crates/maos-bin/src/cassette_replay.rs` -- v2 reader, per-entry label, `PlanCoverage`, `recorded_plan`, strict plan comparison for v2 entries, coverage line from the library constructors -- Boundary A
- [ ] `crates/maos-bin/src/cassette_replay.rs` -- recorder writes v2 with the slot's truth; recorder-output tests move to v2 -- Boundary B
- [ ] witnesses over a v2 fixture built from a v1 cassette: `maos-bin` `eval_distill_replays_v2_recording`, `maos-bench` `halt_eval_reads_v2_cassette`, `maos-eval` `distill_replay_reads_v2_cassette`, `xtask` `eval_report_reads_v2_cassette` -- Boundary C
- [ ] live-baseline identity checks accept v1 or v2; `cassette_provenance_15_6.rs` validates v2 (`cassette_provenance_rejects_v2_missing_plan`); `committed_cassettes_stay_v1_and_labeled` -- Boundary C
- [ ] consumer disposition list and existing-test migration list recorded below

**Acceptance Criteria:** the ten criteria of the story, unchanged.

## Implementation Notes

- Reconciliation with 32.2: the recorder already refuses to record a reply whose captured pair mismatches through `attributed_to_pin`; v2 keeps that guard and only adds fields. 32.2's replayed `judge_applied` stays `unrecorded`/`pre_s6_replay` for a v2 recording because replay never republishes `applied`.
- Digest key order is written out in `plan_canonical_json` instead of relying on the map type, so the pinned digests do not depend on a serde_json feature another crate might toggle.

## Plan Change Log

## Review Triage Log

## Verification

**Commands:** the entry's ten `verify` commands, whole suites of `maos-bin`, `maos-bench`, `maos-eval`, `maos-journey-test` and `xtask` spirit-eval targets touched, `cargo fmt --all --check`, clippy on touched crates, the kernel proofs and the cassette-bytes `git diff --stat`.
