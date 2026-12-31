---
id: 13
type: story
title: "A broken or hostile witness delays nothing else and breaks no attempt"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-05, E37-REQ-06]
after: [12]
okrs: [OKR-2]
invariants: [INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-tlog/src/exchange.rs, crates/maos-tlog/src/witness_state.rs, crates/maos-iac/src/adapter/transparency_log/witness.rs, crates/maos-bin/src/witness_host.rs, crates/maos-bin/src/bounded_resolver.rs, crates/maos-cli/src/witness_cli.rs]
refined: true
hitl: false
risk: medium
---

# A broken or hostile witness delays nothing else and breaks no attempt

## Description

Closes retrospective findings F2 and F12 to F15. A witness that is slow, broken or hostile affects only its own row.

## Requirements

- **E37-REQ-05s — Own resolver:** The Host shall resolve the name of each witness on a resolver that no other witness or outbound class uses.
- **E37-REQ-05t — Two requests:** The Host shall send at most two requests in one attempt, whatever answers the witness gives.
- **E37-REQ-05u — Large claim:** WHEN a witness claims any size that the codec accepts, the Host shall record an outcome.
- **E37-REQ-05y — Failed claim:** IF the attempt with that claim fails, THEN the Host shall record a next try time.
- **E37-REQ-05v — Backoff for export:** WHILE a witness is in backoff or has sent `Retry-After`, an export shall send it no request.
- **E37-REQ-05w — Export says why:** WHEN an export skips a witness in backoff, the export summary shall name that witness and its state.
- **E37-REQ-06n — Bounded read:** IF a response file exceeds 65,536 bytes, THEN `import` shall refuse it after reading at most one byte more.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-6` (no claim without a witness).
- Must not change: the frozen Host scenarios, the append path, and the resolver behaviour of other outbound classes.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| 05s | One witness name whose lookup never returns, one healthy witness, the production resolver wiring | The healthy witness cosigns on its interval | Automated test |
| 05t | 422, then 409 with a provable size | Two POSTs | Automated test |
| 05u, 05y | 409 with 9223372036854775808 | An outcome is recorded, `sent_size` is clear, a next try time is set | Automated test |
| 05v, 05w | Two exports inside a backoff window | No POST; the summary names the state | Automated test |
| 06n | A response of 1 MiB from a counting reader | At most 65,537 bytes read; refusal; nothing stored | Automated test |

Verify: With one witness whose name never resolves, a second witness cosigns on its interval.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md
- retrospective — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail-retrospective.md (F2, F12 to F15)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml

## Notes

- Decision (operator, 2026-12-31, F15): an export honours backoff and `Retry-After`.
- Decision (operator, 2026-12-31): story of the Epic 37 replan; at first a condition of the v1.2.0 tag, withdrawn by the operator on the same day.
- Decision (operator, 2026-12-31): Requirements and Verification approved.
- Decision (Sofia, 2026-12-31): this story narrows `RELEASE-HOLDS.md` row 37.m for its findings; the last of 37.12 to 37.14 to close removes it.
