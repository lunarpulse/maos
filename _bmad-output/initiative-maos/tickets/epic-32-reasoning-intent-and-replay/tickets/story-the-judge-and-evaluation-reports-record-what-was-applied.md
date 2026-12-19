---
id: 2
type: story
title: "The judge and evaluation reports record what was applied"
parent: epic-32-reasoning-intent-and-replay
covers: ["R2", "R4"]
context: ["tests/judge-config.toml", "docs/testing/proof-contract.md"]
after: [1]
refined: true
hitl: false
risk: high
---

# The judge and evaluation reports record what was applied

## Description

Use the observations from 32.1 in the judge configuration, validator, verdict sidecar and evaluation report in one change. Include 32.4's historical replay checks without a format migration.

## Requirements

- **R2 — Request:** The judge shall request `prefer-greedy` without promising deterministic output.
- **R2 — Observation:** The report and sidecar shall derive applied settings from the recorded exchange, not the model name.
- **R2 — Missing evidence:** If applied settings are missing, then the report shall emit null with an unrecorded reason.
- **R2 — Legacy:** When reading a legacy capability-derived boolean, the reader shall report null with reason `unrecorded` for the observed setting.
- **R2 — Mixed evidence:** If observations disagree or include unknowns alongside known results, then the aggregate shall emit null with a mixed reason.
- **R2 — Validation:** If an applied value is null without a reason, then the report validator shall reject the result.
- **R2 — Incomplete:** If a judge reply is incomplete, then the evaluation shall refuse the verdict without echoing provider text.
- **R4 — History:** Historical replay shall retain strict receipt, prompt, archive and packet validation without rewriting source bytes.
- **R4 — Custody:** If an archive digest or frozen packet differs from its trusted reference, then replay shall reject it.
- **R4 — Receipt:** If the receipt identifies a different model from the frozen expectation, then replay shall refuse the archive despite a matching digest.

## Invariants & Boundaries

Keep the admitted judge pin, prompt hash, retry budget, disclosure behavior and historical reader compatibility. Never infer applied settings from requested temperature, top-p or seed. No re-recording, new collection authorization, cassette v2 or archive migration.

## Verification

| Case | Input | Expected observable output | Check |
|---|---|---|---|
| R2 | Observed greedy sampling vs known omission | True vs false, not unknown; report and sidecar match the capture | Run configuration gate and report reader |
| R2 | Seed, legacy request-only record, mixed observed values, missing reason | Unrecorded, unrecorded, mixed, rejected respectively | Round-trip fixtures through the actual readers |
| R2 | Old boolean `true` and `false`; incomplete judge reply | Both historical inputs read as null (`unrecorded`) for observed sampling; no verdict on incomplete reply | Report and evaluation controls |
| R4 | Original v1 archive and frozen packets; separately altered digest and packet copies | Original passes with unchanged hashes; both mutations fail | Strict Spirit replay and custody witnesses |
| R4 | Synthetic archive with a substituted receipt model and a matching fixture digest | Model mismatch rejected independently of the digest check | Strict archive reader |

Verify: Run `cargo test --locked --offline -p xtask --test check_judge_config_integration --test judge_applied_report`, `cargo test --locked --offline -p maos-bin --test eval_distill_18_3 --test eval_spirit_replay_28_4 --test residual_closure_29` and `cargo test --locked --offline -p maos-bench --lib spirit_replay::archive::archive_tests`. Add `judge_applied_report` in this story. Require nonzero counts including the frozen-packet cases.

## References

- Parent — [Reasoning intent, Applied and replay](../epic-32-reasoning-intent-and-replay.md#requirements), R2 and R4.
- Design — [Post-GA preflight](../../epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md), S4 and S6.
- Contracts — `tests/judge-config.toml`, `docs/testing/proof-contract.md` (standing local verification set).

## Notes

- High risk: inferred evidence could change evaluation conclusions. Replay the same historical fixture after changing only the current model facts; the result must remain unrecorded.
