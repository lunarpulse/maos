---
title: 'pch/43.9 Door and peer retries survive every boundary: the witness for holes 6 and 7'
type: feature
ticket: 9
created: '2026-12-28'
status: in-review
baseline_revision: '17615a22'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-door-and-peer-retries-survive-every-boundary-the-external-wi.md
  - crates/maos-bin/src/verify_intake.rs
  - docs/controls/failure-modes.toml
---

# What changed

- `verify_intake.rs`: `claim.hole6.door_idempotency` (through `OperatorDoor` with operator admission) and
  `claim.hole7.a2a_message_id` (through `A2aAuthority`), each over its own scratch kernel, log and sealed store.
- `SPECS` 18 to 20; hole rows 6 and 7 `closed` with control `task_idempotency`, witness
  `claim_intake_43_9.rs`; `RELEASE-HOLDS.md` B5 and the Epic 35 exit note.
- `check-failure-modes` accepts digits in a leg name: the E43 contract names `a2a_message_id`.

# Deviations from the story

1. **A restart is the Host's objects rebuilt in one process**, not a killed child. A shipped `maos` has no crash
   hooks, so a hooked child would make both legs `Unavailable` in every release. The kills at K01 to K07 and K15 to
   K20 stay graded by the frozen suite.
2. **Hole 6's "second accept path outside the store" is planted as the door dropping the key** before the accept.
3. **The completion row's loss is injected through the door's `DoorProbe`**, its existing seam.
4. **Hole 7 exercises no TLS listener**; it checks the listener's own error mapping in `online-adapters` builds.

# Planted reds (2026-12-28, each restored)

| Plant | hole 6 | hole 7 |
|---|---|---|
| Peer `messageId` not passed to the accept | pass | FAIL |
| Replay answered `receipt_missing` | FAIL | pass |
| Door drops the key | FAIL | pass |
| Peer scope ignores the peer | pass | FAIL |
| Changed request answered from the replay | FAIL | FAIL (one store code serves both) |

| Replay window of one hour instead of seven days | FAIL | FAIL |

# Review (one fresh-context pass, then fixed)

The legs could hang on an early exit, read the operation id from the retry's own answer, count a store the refused
Host did not hold, not force concurrency, and restart only after the task had ended. All are fixed. Fixing them
showed that leg 7 had never run a peer task: its Spirits were not loaded and every task failed `spirit_unloaded`.
The legs now load them and require each witness task to complete.

# Verification (2026-12-28)

`maos verify --offline` passes both legs; `check-failure-modes` passes; `claims_hold_35` reads the seven legs
against the seven closed rows. Builds: default, `--no-default-features`, `network,wasm-host`.
