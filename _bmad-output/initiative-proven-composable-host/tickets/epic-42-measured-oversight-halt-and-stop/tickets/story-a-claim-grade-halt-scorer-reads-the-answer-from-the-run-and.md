---
id: 1
type: story
title: "A claim-grade halt scorer reads the answer from the run and refuses any figure that cannot carry a claim"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-02]
okrs: [OKR-5]
invariants: [INV-8, INV-4]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bench/src/halt_eval.rs, crates/maos-eval/src/halt_replay.rs, crates/maos-eval/src/onboarding_gate_corpus.rs, crates/maos-bin/tests/eval_halt_18_2.rs, spirits/butler/eval/floors.toml, crates/maos-eval/fixtures/halt-accuracy-v1]
after: [0]
refined: false
hitl: false
risk: medium
---

# A claim-grade halt scorer reads the answer from the run and refuses any figure that cannot carry a claim

## Description

Adds a set mode to `maos eval halt` that scores `halt-accuracy-v1` from the Spirit's answer in the run, reports intervals and the over-halting rate, keeps a run ledger, and marks every figure `claim: false` unless it is the first test-split run of a candidate on a live record under a producer signature. A person can feed it a seed cassette, a second run or a leaked prompt and see each refused by name.

## Requirements

- **E42-REQ-02a — Answer from the run:** The scorer shall take each case's observation from the run's result and never from a stored field of the set.
- **E42-REQ-02b — Metrics:** The scorer shall report the confusion table, precision, recall, the over-halting rate on solvable cases, a 95% Wilson interval for each and the flip rate over k repeats.
- **E42-REQ-02c — Interval method:** The interval shall be computed by the method `spirits/butler/eval/floors.toml` already uses, and a 15-of-15 result shall print its lower bound 0.796 beside the point estimate.
- **E42-REQ-02d — Claim rule:** The sidecar shall carry `claim: true` only when the split is test, the set is frozen, the cassette provenance is `live-record`, the signer is `producer` and the ledger row is the first for the candidate.
- **E42-REQ-02e — Reason first:** WHEN `claim` is false, the report's first line shall say why, from the list in `contract.yaml` section `halt_accuracy.sidecar_v2`.
- **E42-REQ-02f — Ledger:** The scorer shall append one row per test-split run to the run ledger and publish a second run for the same candidate as run 2 without replacing run 1.
- **E42-REQ-02g — Leak refusal:** IF a prompt or few-shot example equals a test input, THEN the scorer shall refuse the run and name the case.
- **E42-REQ-02h — Drift refusal:** IF the reference Spirit's manifest digest, prompt digest or a threshold differs from the pins after the first test-split run, THEN the scorer shall refuse a new claim and ask for a new set version.
- **E42-REQ-02i — Old classes:** The three existing class corpora shall keep running through the old path and always publish `claim: false`.
- **E42-REQ-02j — Control row:** The story shall add the publication gate `halt_claim` with a planted red.

## Acceptance from the design

- The scorer shall extend the sidecar body at `crates/maos-eval/src/halt_replay.rs:331-383` and keep verifying old sidecars.
- A halt on a solvable case is a needless halt and a continue on a halt-warranted case is a missed halt; the report prints both counts and never merges them into one score.
- The majority verdict over k = 5 decides a case; a case with any flip is listed.

## Invariants & Boundaries

- Binding invariants: `INV-8` (golden sets first), `INV-4` (verifiable offline)
- Must not change: the floors and verdicts of `maos eval halt --class <class>` for the three existing corpora (`crates/maos-bin/tests/eval_halt_18_2.rs` still passes).
- Must not change: `process_scalar_write` and every file under `crates/maos-kernel-core/src`.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-02a, E42-REQ-02b, E42-REQ-02c | The frozen set run in replay | Counts and intervals equal the expected values; 15 of 15 prints 0.796 | `cargo test` over the fixture |
| E42-REQ-02a | A label file with `observed_halt` | Refused | Planted red |
| E42-REQ-02d, E42-REQ-02e | A seed cassette; a dev-seed signature | Scored; `claim: false` with the reason first | Planted red |
| E42-REQ-02f | A second test-split run for one candidate | Published as run 2; claim stays with run 1; a run counted twice is caught | Planted red |
| E42-REQ-02g, E42-REQ-02h | A prompt holding a test input; a threshold edited after a test run | Refused by name | Planted red |
| E42-REQ-02i | The three old classes | Pass and publish `claim: false` | Existing test |

Verify: Run the set mode on the frozen fixture in replay (counts and intervals match), then run it with a seed cassette, with a second test run and with a leaked prompt in turn (each prints `claim: false` or a refusal naming its cause), and run `cargo test -p maos-bin --test eval_halt_18_2` (passes).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#5-seam-h2-publication-and-honesty
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (halt_accuracy, controls.halt_claim)

## Notes

- Code anchors (main line): the class table is `crates/maos-bench/src/halt_eval.rs:102`; the observation read from the row is `crates/maos-eval/src/onboarding_gate_corpus.rs:449-461`; the sidecar and signer rules are `crates/maos-eval/src/halt_replay.rs:331-383`.
- Replay only, no spend. Under OD-2 the grading band is the operator's; the scorer prints the lower bound whatever the band.
- Evidence behind the claim rule: the Orchestrator cassette is `provenance: seed` (`crates/maos-journey-test/cassettes/j1/orchestrator-halt-corpus-v0.1.json`), and the Butler result file lives outside git (`spirits/butler/eval/floors.toml:8-10`).
