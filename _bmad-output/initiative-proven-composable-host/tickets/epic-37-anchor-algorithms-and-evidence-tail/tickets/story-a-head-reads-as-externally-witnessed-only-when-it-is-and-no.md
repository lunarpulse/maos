---
id: 12
type: story
title: "A head reads as externally witnessed only when it is, and no writer moves the witness state backwards"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-04, E37-REQ-05, E37-REQ-06]
after: [3, 4, 5]
okrs: [OKR-2]
invariants: [INV-4, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-iac/src/adapter/transparency_log/export/inclusion.rs, crates/maos-tlog/src/witness_state.rs, crates/maos-tlog/src/offline.rs, crates/maos-tlog/src/resume.rs, crates/maos-tlog/src/exchange.rs, crates/maos-iac/src/adapter/transparency_log/witness.rs, crates/maos-cli/src/witness_cli.rs, crates/maos-cli/src/evidence.rs]
refined: true
hitl: false
risk: high
---

# A head reads as externally witnessed only when it is, and no writer moves the witness state backwards

## Description

Closes retrospective findings F1 and F3 to F11. The online worker, the offline import and `resume` share one verified, monotonic attach path, and every witnessed statement rests on a verified line.

## Requirements

- **E37-REQ-04j — Monotonic pointer:** WHEN a writer stores a cosignature, the Host shall compare it with the stored pointer inside the same write transaction.
- **E37-REQ-04k — No step back:** IF a cosignature covers a smaller size than the stored pointer, THEN the Host shall change neither the note nor the pointer.
- **E37-REQ-04l — Newest time:** IF a cosignature is older than the stored line of its key, THEN the Host shall keep the stored time.
- **E37-REQ-04m — Resume guard:** WHEN `resume` rewinds the log, the Host shall check for a witnessed head inside the rewind transaction.
- **E37-REQ-05o — Submitted head:** WHEN an attempt finishes, the worker shall label its result with the size and root that it posted.
- **E37-REQ-05p — Export refresh:** IF the posted head differs from the export head, THEN the Host shall post the export head within the export wait, unless backoff applies.
- **E37-REQ-05x — Not fresh:** IF no answer covers the export head, THEN the export shall not report that head as freshly cosigned.
- **E37-REQ-05q — Verified label:** Status, export summary and inclusion proof shall treat a head as witnessed only when a line verifies under a configured key.
- **E37-REQ-05r — Removed witness:** WHEN a witness leaves the configuration, status and the export summary shall omit it from the current witnesses.
- **E37-REQ-06i — One line per key:** WHEN a carried answer holds several valid lines of one key, the Host shall keep the newest line only.
- **E37-REQ-06j — Honest report:** WHEN `import` succeeds, the command shall report the lines that the transaction stored.
- **E37-REQ-06o — Older line:** WHEN an answer holds only an older line for the pointer head, `import` shall succeed and report no added line.
- **E37-REQ-06k — Refusal writes nothing:** IF `import` refuses an answer, THEN the Host shall leave every database byte unchanged.
- **E37-REQ-06l — Request root:** IF the request root differs from the stored root of that size, THEN the Host shall refuse the import.
- **E37-REQ-06m — Self witness:** IF an offline witness uses the Host key or the log origin name, THEN the command shall refuse it.

## Invariants & Boundaries

- Binding invariants: `INV-4` (offline verification), `INV-5` (fail closed), `INV-6` (no claim without a witness).
- Must not change: the `evidence-anchor-v1` and `evidence-core-v1` fixtures, the verifier verdicts, and the append path.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| 04j, 04k | Store size 8, then size 5, from both writers, also with both writers running at once | The pointer stays at 8 | Automated test |
| 04l, 06i, 06j, 06o | Import a doubled line; import an older line for the same head | One line per key; `lines_added` is 0 for the older line; the time does not move | Automated test |
| 04m | Import a higher witnessed head between the first guard check and the rewind | `resume` refuses without `--abandon-witnessed` | Automated test |
| 05o, 05p | Force a new head while a POST is outstanding | The new head is posted before the export says `cosigned`; in backoff or past the wait it does not say `cosigned` | Automated test |
| 05q | Resume from a note with an unverified line under a witness name | Status, export and inclusion proof do not count the line | CLI test |
| 05r | Remove the last witness, then run status and an export | `none_configured`; no current witness listed | CLI test |
| 06k, 06l | Refused imports: an older checkpoint, a lost checkpoint, a wrong request root | The database is byte-identical | CLI test |
| 06m | A witness keyed with the Host key, then one named like the origin | Both are refused | CLI test |

Verify: Each row above fails on `f05dda9a` where the retrospective marks its finding reproduced, and passes after the change.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md
- retrospective — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail-retrospective.md (F1, F3 to F11)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml

## Notes

- Decision (operator, 2026-12-31): story of the Epic 37 replan; at first a condition of the v1.2.0 tag, withdrawn by the operator on the same day.
- Decision (high risk): one extra check, an independent code review by a fresh context, recorded in the plan.
- Decision (operator, 2026-12-31): Requirements and Verification approved.
- Decision (Sofia, 2026-12-31): this story narrows `RELEASE-HOLDS.md` row 37.m for its findings; the last of 37.12 to 37.14 to close removes it.
