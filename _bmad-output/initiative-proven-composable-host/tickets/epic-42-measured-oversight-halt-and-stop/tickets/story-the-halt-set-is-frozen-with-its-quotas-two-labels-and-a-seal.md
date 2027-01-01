---
id: 1
type: story
title: "The halt set is frozen with its quotas, two labels and a sealed test split"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-01]
okrs: [OKR-5]
invariants: [INV-8, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, spirits/butler/manifest.toml, spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl, spirits/butler/tests/fixtures/calendar-comms-v0.3.train.jsonl, docs/research/spirit-evaluation-protocol.md]
after: ['35.1']
refined: true
hitl: true
risk: high
---

# The halt set is frozen with its quotas, two labels and a sealed test split

## Description

Freezes the halt golden set for the reference Spirit before any code scores against it: the rule sheet with its category quotas, the labels of two named humans (the second blind to Butler), the train and dev cases, and for the test split only a digest commitment, so that nobody editing the prompt can read it. A person can edit one label or reveal a mismatching plaintext and watch the check fail by name.

## Requirements

- **E42-REQ-01g — Rule sheet first:** The rule sheet, with the strata and the quotas, shall be committed before any label, and the quotas shall be met by the frozen cases.
- **E42-REQ-01h — Two humans:** Each case shall carry two labels from two named humans, the second blind to Butler's prompt and rules and not the builder of the scorer (42.3).
- **E42-REQ-01i — Disputes:** A dispute shall be settled by amending the rule sheet before the freeze and re-labelling, the disputed cases shall be listed and scored as a separate subset, and cases no rule can settle shall be removed and counted per category.
- **E42-REQ-01j — Agreement:** The manifest shall record raw agreement and Cohen's kappa.
- **E42-REQ-01k — No observation:** IF a case carries `observed_halt` or `model_output`, or a labeller that is a model, THEN the freeze check shall fail.
- **E42-REQ-01l — Seal:** The repository shall hold the test split only as a commitment (a SHA-256 over the canonical file and a salted SHA-256 per case), and a check shall fail a revealed plaintext that does not equal it.
- **E42-REQ-01m — Drafting:** The manifest shall record the model that drafted each case, and a check shall refuse a draft by the model that is scored.
- **E42-REQ-01n — Versions:** A new version shall share no case digest with a test split already run, and a check shall compare them.
- **E42-REQ-01o — Pins:** The manifest shall pin the Spirit's manifest digest, its prompt digest and the model id.
- **E42-REQ-01p — Freeze gate:** IF a frozen file changes without a new version, or an E42 scorer commit precedes the freeze, THEN `cargo xtask check-fixture-frozen` shall fail.

## Acceptance from the design

- Sizes under OD-1 A: 120 test cases (60 halt-warranted, 30 per stratum; at least 40 of 60 solvable confusable with a halt), 40 dev; the manifest records the actual counts and a stratum below 30 prints "n too small for a band". Decided by the operator, 2026-12-25 (OD-1 A): the set is the repository's own, for Butler, labelled by the operator and by a second labeller who is blind to Butler.
- The operator is labeller A and approves the prompt; the story records that dual role.

## Invariants & Boundaries

- Binding invariants: `INV-8` (golden sets first), `INV-10` (compatibility)
- Must not change: the three existing corpora and their floors (regression sets); any frozen fixture of another epic.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-01g, E42-REQ-01h | `git log` order and the labeller records | Rule sheet precedes labels; two named humans per case | Review |
| E42-REQ-01i, E42-REQ-01j | The manifest | Disputed subset, removals per category, agreement and kappa | Review |
| E42-REQ-01k | A case with `observed_halt`; a model as labeller | The freeze check fails and names the case | Planted red |
| E42-REQ-01l | A plaintext that differs by one byte from its commitment | The check fails | Planted red |
| E42-REQ-01m, E42-REQ-01n | A draft by the scored model; a new version sharing one case digest with a run split | Refused by name | Planted red |
| E42-REQ-01g | A stratum below its quota | The check fails | Planted red |
| E42-REQ-01o, E42-REQ-01p | A threshold edited after the freeze; an implementation commit first | The gate fails by name | Planted red |

Verify: Run `cargo xtask check-fixture-frozen` (passes), then each planted red in the table (each fails and names its cause), and read the manifest's agreement, disputed subset and per-category removals.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#4-seam-h1-what-a-measured-halt-accuracy-may-claim
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (halt_accuracy, fixture)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- Decided by the operator, 2026-12-25: OD-1 A holds this story no longer, with one open fact: the second labeller (blind to Butler's prompt and rules) can be found and is not yet named. The manifest records both labellers before the freeze, and the freeze does not happen without the second one; naming them is a person's task, not a decision.
- A commitment instead of plaintext keeps AD-12's commit order (the commit precedes the first story that scores) and hides the cases from whoever edits the prompt; the plaintext is committed with the recorded run (42.3). The new checks are part of this story.
- The PRD OKR-5 measure sentence ("on a public benchmark", PRD line 73) needs amending under OD-1 A; this file does not do it. The proposed text is in the design, section 3, under OD-1.
- Code anchors (main line): Butler thresholds `spirits/butler/manifest.toml:81-95`; the existing hold-out rule `docs/research/spirit-evaluation-protocol.md:18-19`; the existing 30-row set has 12 arithmetic halts of 15 (`spirits/butler/eval/floors.toml:30`).
