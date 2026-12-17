---
title: 'The judge and evaluation reports record what was applied'
type: feature
ticket: '2'
created: '2026-12-17'
status: in-progress
baseline_revision: 'dc2446d925e61a7ec15a96a876af7e55d49d8e64'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '{project-root}/_bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-the-judge-and-evaluation-reports-record-what-was-applied.md'
  - '{project-root}/docs/testing/proof-contract.md'
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** The judge's "temperature applied" answer is a boolean inferred from a model list, written into the sidecar and every result line, and a replay presents it as if observed; the judge-config gate demands `temperature`, `top_p` and `seed` the Inference Port never applies; a thinking-only judge reply cut off at the cap is refused with the generic verdict text.

**Approach:** Teach `eval-report` the truthful `judge_applied` form beside the historical boolean; let the host wrapper copy the observation into a caller slot so the bench records one observed `Applied` per judge call (aggregated into the sidecar, never inferred); make every result line cassette-derivable (`unrecorded`/`no_judge_calls` or `pre_s6_replay`); cut the judge contract over to `determinism = "prefer-greedy"` in config, gate and decoder; refuse an incomplete empty judge reply with its reason.

## Boundaries & Constraints

**Always:** Zero change under `crates/maos-kernel-core/src` and `xtask/kernel-core-baseline.toml`; the judge wire body unchanged; no refusal text echoes a supplied value; the frozen promoted verdict sidecar and frozen packets byte-identical; each boundary (A: reader; B: producers; C: config, gate, decoder) leaves the tree green.

**Never:** Edit kernel src or re-pin (blocked path with the exact line count instead); change any `Cargo.toml`, `Cargo.lock`, WIT, workflow, price, default model, pin policy or profile file; change `maos-domain`; touch `maos-providers` beyond one doc comment; write the observed `Applied` into a result line or cassette (33.x/32.3 own that); touch the Spirit replay archive (32.4).

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Historical line | `judge_temperature_applied` boolean | accepted; re-derivation drops that key and `judge_applied` only | other key tampering refused |
| Applied line | `judge_applied` object, rules per state | accepted when every rule holds; must equal the re-derived value | fixed message naming key and rule, never the value |
| Both or neither form | line with both or none | refused | fixed message |
| Live judge, driver publishes | fake driver publishes `Recorded` | sidecar `recorded` with the published values; line `unrecorded`/`pre_s6_replay` | none |
| Live judge, nothing published | slot stays empty | sidecar `unrecorded`/`not_captured` | none |
| Replay / seed | no judge calls vs judge calls | line `no_judge_calls` / `pre_s6_replay` | none |
| Gate row with `top_p`/`seed`/`temperature` | otherwise valid row | `unapplied_setting` naming the key | value not echoed |
| Empty cut-off judge reply | `incomplete()` Some, no text | `invalid judge verdict: ` + IncompleteAnswer text | no provider text |

</intent-contract>

## Code Map

- `xtask/src/eval_report.rs` -- `judge_sampling_provenance`, `judge_applied`, `same_as_derived` loosening.
- `crates/maos-bin/src/model_attribution.rs` -- host wrapper copies the observation into a caller slot.
- `crates/maos-bench/src/distill_eval.rs`, `crates/maos-eval/src/distill_replay.rs` -- per-call observation, aggregate, `live_verdicts`, line key, `judge_reply_verdict`, `JudgeRow`.
- `tests/judge-config.toml`, `xtask/src/{check_judge_config,corpus_types}.rs`, `xtask/tests/fixtures/{clean,violation}-judge-config` -- gate and config cutover.

## Tasks & Acceptance

**Execution:**
- [x] Boundary A: reader accepts both forms; tests `eval_report_judge_applied*`.
- [ ] Boundary B: host wrapper copy, per-call aggregate, sidecar and line.
- [ ] Boundary C: prefer-greedy config, gate, decoder, incomplete-empty refusal.

**Acceptance Criteria:** the eight criteria of the story, each proven by the story's named tests and exits.

## Implementation Notes

- Operator approved the plan checkpoint on 2026-12-17 (as written, all boundaries).
- Harness has no subagent tool: implemented in the main session and review lenses run sequentially by the same worker.
