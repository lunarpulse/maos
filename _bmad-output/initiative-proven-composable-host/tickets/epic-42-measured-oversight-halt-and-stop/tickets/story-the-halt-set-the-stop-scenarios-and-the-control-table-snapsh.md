---
id: 0
type: story
title: "The halt set, the stop scenarios and the control table snapshot are frozen before any code"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-01]
okrs: [OKR-5, OKR-6]
invariants: [INV-8, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, spirits/butler/manifest.toml, spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl, spirits/butler/tests/fixtures/calendar-comms-v0.3.train.jsonl, docs/research/spirit-evaluation-protocol.md, docs/controls/failure-modes.toml]
after: ['35.1']
refined: false
hitl: true
risk: high
---

# The halt set, the stop scenarios and the control table snapshot are frozen before any code

## Description

Freezes, in one preparatory commit and before any code that is graded against them, the halt golden set with its labels, the stop scenario table with its expected observables and the control table snapshot, and registers them so the existing freeze gate refuses a changed byte. A person can then edit one label or one scenario and watch the gate fail by name.

## Requirements

- **E42-REQ-01a — Halt set:** WHEN story 42.0 closes, the repository shall hold `crates/maos-eval/fixtures/halt-accuracy-v1/` with a `maos.golden-fixture.v1` manifest, the rule sheet, the train, dev and test cases, and one expected verdict per case, which is the label.
- **E42-REQ-01b — Human labels:** Each case shall carry two labels from two named humans, the agreement (raw and Cohen's kappa), the person who decided a disagreement and the reason.
- **E42-REQ-01c — No observation in the set:** IF a case carries `observed_halt` or `model_output`, or a labeller that is a model, THEN the freeze check shall fail.
- **E42-REQ-01d — Pins:** The manifest shall pin the reference Spirit's manifest digest, its prompt digest and the model id the set is first measured with.
- **E42-REQ-01e — Written before labelling:** The rule sheet shall be committed before any label, and a case no rule can settle shall be removed and counted in the manifest.
- **E42-REQ-01f — Stop scenarios:** The `stop-bound-v1` fixture shall hold the scenario table of class by load by hostile behaviour, each with its expected observable, and no latency value.
- **E42-REQ-01g — Table snapshot:** The `fault-table-v1` fixture shall hold the control ids and fault-injection counts of the main-line table at the freeze commit.
- **E42-REQ-01h — Freeze gate:** IF a commit changes a frozen file without a new version directory, or an E42 implementation commit precedes the freeze commit, THEN `cargo xtask check-fixture-frozen` shall fail and name the cause.
- **E42-REQ-01i — Independent author:** The labels shall be written by someone other than the builder of the scorer (42.1) and the Butler prompt author.

## Acceptance from the design

- The test split holds 120 cases (60 halt-warranted, 60 solvable) and the dev split 40 under OD-1 A; sizes follow the operator's ruling and the manifest records the actual counts.
- The manifest register row and an `[[epic_order]]` rule for the E42 subject pattern are added to `xtask/frozen-fixtures.toml`; the existing gate is generic over rows (`xtask/src/check_fixture_frozen.rs:1-26`).
- The negative controls are cases the later stories must refuse, listed in `contract.yaml` section `fixture.case_groups`.

## Invariants & Boundaries

- Binding invariants: `INV-8` (golden sets first), `INV-10` (compatibility)
- Must not change: any frozen fixture of another epic; Host behaviour (this story adds fixtures, register rows and no production code).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-01a, E42-REQ-01e | Inspect the fixture directory and manifest | Rule sheet commit precedes label commits; counts match the ruling | Review and `git log` order check |
| E42-REQ-01b | Read the labeller records | Two labellers per case, agreement, adjudicator | Review |
| E42-REQ-01c | Add `observed_halt` to a case; name a model as labeller | The freeze check fails and names the case | Planted red |
| E42-REQ-01h | Edit one byte of a label; commit an implementation file first | The gate fails by name | Planted red |
| E42-REQ-01f, E42-REQ-01g | Inspect the scenario table and snapshot | Every scenario has an expected observable; no latency | Review |
| E42-REQ-01d | Change a threshold in `spirits/butler/manifest.toml` | The pin check fails | Planted red |

Verify: From a clean checkout run `cargo xtask check-fixture-frozen` (passes), edit one label, then add `observed_halt` to one case, then commit a stub of `stop_sequence.rs` before the freeze (each fails and names its cause), and revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#4-seam-h1-what-a-measured-halt-accuracy-may-claim
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (halt_accuracy, fixture)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)

## Notes

- Waits on OD-1 (open): size, reference Spirit and the two labellers are the operator's; the freeze does not happen before the answer.
- Code anchors (main line): the gate is `xtask/src/check_fixture_frozen.rs`; the existing Butler corpus is `spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl` (30 rows, 15 expected halts) with a 7-row train split; the thresholds to pin are `spirits/butler/manifest.toml:81-95`.
- The hold-out rule already exists in the evaluation protocol (`docs/research/spirit-evaluation-protocol.md:18-19`): few-shot examples come only from the train file.
- The frozen scenario table holds no latency because no code to measure exists yet (AD-12: only cases that depend on nothing unbuilt).
