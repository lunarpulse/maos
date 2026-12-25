---
id: 2
type: story
title: "The environment check judges the real files and a live boot over a closed leg list"
parent: epic-44-assisted-setup
covers: [E44-REQ-03]
okrs: [OKR-8]
invariants: [INV-5, INV-6, INV-4]
context: [crates/maos-bin/src/preflight_cmd.rs, crates/maos-bin/src/upgrade_report.rs, crates/maos-bin/src/verify.rs, crates/maos-bin/src/operator_trust.rs, crates/maos-bin/src/operator_wiring.rs, crates/maos-bin/src/effective_settings.rs]
after: [0, 1]
refined: false
hitl: false
risk: high
---

# The environment check judges the real files and a live boot over a closed leg list

## Description

`maos setup check [--config FILE] [--live] [--json] [--allow-skip LEG]` evaluates a leg list that is a constant of the binary and prints `maos.setup-check.v1`. The offline legs: `host_file.loads`, `host_file.protected`, `installer_files.protected`, `budget.explicit`, `preflight.accepted`, `floors.hold`, `door.loopback`, `secrets.absent_from_files`, `policy.provisioned`, `install.authentic`, `verify.offline`. The live legs: `live.boot`, `live.door_read`. The verdict is `ready` only when every required leg passes; a skipped leg is `not_ready`; the verdict is computed from the legs alone.

## Requirements

- **E44-REQ-03a — Reality:** Floors shall be judged from the effective settings and the files, never from the plan or receipt.
- **E44-REQ-03b — Closed list:** The required legs shall be a constant; the environment cannot shorten it.
- **E44-REQ-03c — Skip rule:** A leg that cannot run shall be SKIPPED and fail the run unless its exact id was allowed; an allowed skip prints `ready_with_allowed_skips`, which the baseline does not count as ready.
- **E44-REQ-03d — Host file protection:** The Host file and its ancestors shall be root-owned and not group or world writable.
- **E44-REQ-03e — Live:** `--live` shall boot the real Host and stop it, answer an authenticated read, and refuse an unauthenticated request.
- **E44-REQ-03f — Exit codes:** 0 ready, 1 not ready, 2 unreadable input, 78 for a Host file the loader refuses.

## Acceptance from the design

- Deleting the receipt or editing the plan changes no leg result.
- Retention hand-edited below the floor after a clean apply fails `floors.hold`.

## Invariants & Boundaries

- Binding invariants: `INV-5`, `INV-6` (no gaps), `INV-4`.
- Writes nothing; the live boot writes only the Host's own rows.
- Legs of E36, E37, E38, E41 and E43 are added by their own stories.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-03a | The 44.0 check cases | Each names its leg and reads as expected | Test over the fixture |
| E44-REQ-03c | A leg made unrunnable; the same with `--allow-skip` | not_ready; ready_with_allowed_skips scored not ready | Test and 44.0 evaluator |
| E44-REQ-03d | Group-writable Host file | `host_file.protected` FAIL | Test |
| E44-REQ-03e | The live legs on the default cast | Boot, read, refusal | Clean-root container |
| Planted reds | A floor judged from the plan; ready with a skipped leg; a group-writable file accepted; a user-owned pins file accepted; a secret copied into the Host file | Each fails a named test | Planted red |

Verify: run the check over each 44.0 state (matches), apply each planted red, revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S2)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (check)
