---
id: 2
type: story
title: "The environment check judges the real files and the service's own environment over a per-profile required list"
parent: epic-44-assisted-setup
covers: [E44-REQ-03]
okrs: [OKR-8]
invariants: [INV-5, INV-6]
context: [crates/maos-bin/src/preflight_cmd.rs, crates/maos-bin/src/verify.rs, crates/maos-bin/src/operator_trust.rs, crates/maos-bin/src/host_config.rs, crates/maos-bin/src/operator_wiring.rs, packaging/systemd]
after: [0, 1]
refined: true
hitl: false
risk: high
---

# The environment check judges the real files and the service's own environment over a per-profile required list

Design 1.1.0. The refined entry is in `tickets.toml` (id 2).

## Description

`sudo -u maos maos setup check [--live] [--json] [--allow-skip LEG]` evaluates the profile's required legs (a binary constant) over the real files and the effective settings computed from the unit's resolved environment. `verify.in_profile` requires PASS only for the legs 44.0 recorded; the rest print `out_of_profile`. Receipt-derived lines are informational. The unprotected read of the Host file is not closed here (E35 hold, OD-7).

## Requirements

- **E44-REQ-03a — Reality:** A floor is judged from effective settings and files; deleting the receipt or plan changes no required leg.
- **E44-REQ-03b — Service view:** A drop-in or an unlisted `MAOS_` name in the unit fails `service.environment`; the caller's shell is not read.
- **E44-REQ-03c — Reachable:** On a clean installed machine with no export and no T3 runtime the check reads ready, printing the out-of-profile legs.
- **E44-REQ-03d — Skips:** A required leg that cannot run is SKIPPED and not ready.
- **E44-REQ-03e — Live:** The live door leg is run by the operator or the harness and never prints the bearer.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-03a | Receipt deleted | Same legs | Test |
| E44-REQ-03b | Drop-in `MAOS_BUDGET_REFUSAL=warn` | service.environment FAIL | Test |
| E44-REQ-03c | Clean machine | ready plus out_of_profile lines | Test on a virtual machine |
| E44-REQ-03d | A required leg skipped | not_ready | Test |
| Planted reds | Caller env judged; plan read; every verify leg required | Each fails a named test | Planted red |

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S2)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (check)
