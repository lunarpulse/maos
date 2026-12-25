---
id: 2
type: story
title: "The recorded halt run is published for the reference Spirit with its interval and its confusion table"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-03]
okrs: [OKR-5]
invariants: [INV-8, INV-4]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-journey-test/cassettes, spirits/butler/prompts, spirits/butler/eval/floors.toml, docs/testing]
after: [1]
refined: false
hitl: true
risk: medium
---

# The recorded halt run is published for the reference Spirit with its interval and its confusion table

## Description

Records the reference Spirit's completions on the frozen set under the operator's spend cap, commits the cassette and the result file in the repository, and publishes the figure with its interval, confusion table and over-halting rate. A reader replays the committed cassette at zero spend and gets the published numbers.

## Requirements

- **E42-REQ-03a — Dev first:** WHEN the operator approves the cap, the run shall record the dev split at k = 5 before the test split is run.
- **E42-REQ-03b — Test once:** The run shall record the test split once for the candidate and shall record it in the ledger as run 1.
- **E42-REQ-03c — In the repository:** The cassette and the result file shall be committed in the repository and not left in an archive outside it.
- **E42-REQ-03d — Page:** `docs/testing/e42-halt-accuracy.md` shall state precision, recall and the over-halting rate each with its 95% interval, the confusion table, the reference Spirit's digests, the model id, the run number and the OKR band the lower bound earns.
- **E42-REQ-03e — Replay:** WHEN the committed cassette is replayed on the test split, the counts shall equal the published ones, with `claim: true` and signer `producer`.
- **E42-REQ-03f — Tamper:** IF one byte of the cassette changes, THEN the replay shall refuse and name the digest.
- **E42-REQ-03g — No retry:** IF the lower bound falls below a band, THEN the page shall publish the figure and the band it earns, and the story shall not run the test split again for the same candidate.
- **E42-REQ-03h — Spend record:** The page shall record the spend of the dev and test runs against the cap.

## Acceptance from the design

- The cap, and whether the dev run alone is approved first, are the operator's (OD-5); the story records tokens per completion from a dry replay of the prompt before asking for the cap.
- The signer is the producer key (`MAOS_EVAL_PRODUCER_SEED`), never `dev-seed`.
- The page never reads "Excellent" unless the lower bound at or above 0.90 says so.

## Invariants & Boundaries

- Binding invariants: `INV-8` (golden sets first), `INV-4` (verifiable offline)
- Must not change: the frozen set, the pins, the scorer of 42.1 and the Spirit's manifest.
- Must not change: the three old class cassettes.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-03a, E42-REQ-03b | The ledger | Dev rows, then one test row, run 1 | Review of the ledger |
| E42-REQ-03e | Replay the committed cassette on the test split | Counts equal the page; `claim: true`; `producer` | `maos eval halt` replay |
| E42-REQ-03f | Flip one byte in the cassette | Refused with the digest | Planted red |
| E42-REQ-03c | `git ls-files` of the cassette and result file | Both tracked | Review |
| E42-REQ-03d, E42-REQ-03g | Read the page | Intervals, confusion table, band, run number; no second test run | Review |

Verify: Replay the committed cassette (the counts equal the page), flip one byte (refused), and read the ledger (one test row for the candidate).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#4-seam-h1-what-a-measured-halt-accuracy-may-claim
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (paid evaluation needs operator approval and a cap before the run)

## Notes

- Waits on OD-1, OD-2 and OD-5 (all open); no spend before the cap is named.
- Reason for the in-repository result file: the 2026-11-15 Butler result lives outside git (`spirits/butler/eval/floors.toml:8-10`), so the repository alone could not reproduce the figure.
- The reference Spirit's numbers are for one revision and one model; the page says so.
- Cost is not estimated in the design: it depends on the prompt's token count, which was not measured.
