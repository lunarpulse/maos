---
id: 0
type: story
title: "The setup golden set, the timed-run protocol and the evaluator are frozen before any setup code"
parent: epic-44-assisted-setup
covers: [E44-REQ-01]
okrs: [OKR-8]
invariants: [INV-8, INV-6]
context: [xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, crates/maos-eval/fixtures, crates/maos-bin/src/verify.rs]
after: ["35.10"]
refined: false
hitl: true
risk: high
---

# The setup golden set, the timed-run protocol and the evaluator are frozen before any setup code

## Description

Commits `crates/maos-eval/fixtures/setup-v1/` in one preparatory commit before any E44 code: a manifest, the plan cases and check cases of the architecture document (section 10), the timed-run protocol, and `evaluate.py`, a pure function from a recorded run record to a band. The row and its `[[epic_order]]` rule go into `xtask/frozen-fixtures.toml`; the rule lists only paths new to E44 (`crates/maos-bin/src/setup/`, `kit/setup/`, `crates/maos-journey-test/tests/setup_44.rs`) because the checker walks the whole history of every listed path.

Every expected value is a class or a leg id defined in the contract. A floor case supplies "floor minus one" from the loader at run time and so holds no retention figure; the policy case uses today's `operator_unavailable`.

## Requirements

- **E44-REQ-01a — Plan cases:** At least 14 cases, each an input state directory and an expected class: default answers (stable digest), unknown key, secret-named field, below-floor retention, `budget_refusal = warn`, non-loopback door without SSO, a module request (proposal only), compliant hand-made Host, non-compliant hand-made Host, finished setup, half-finished setup, hostile comment, symlink in a path, relative home.
- **E44-REQ-01b — Check cases:** At least 11 cases: compliant system, group-writable Host file, user-owned pins file, missing budget entry, secret in the Host file, a SKIPPED leg, retention edited below the floor after apply, policy unprovisioned, binary digest mismatch, Host file refused by the loader, allowed skip.
- **E44-REQ-01c — Protocol:** The clock starts at the agent's first command and stops at the harness's own check; a manual step is any operator input not declared in `steps.json`; a run is one clean start to a check verdict; the reading is over three runs (OD-5 A).
- **E44-REQ-01d — Evaluator:** `evaluate.py` scores run records only (wall time, manual steps, check verdict, run count); it has no field for the agent's message.
- **E44-REQ-01e — Frozen:** `cargo xtask check-fixture-frozen` covers the directory; an edit without a new version, or a fixture committed after the first E44 code commit, fails.

## Acceptance from the design

- No expected file holds an integer retention figure, an E43 refusal code, an E36 field name or an E38 path (a scan test).
- The three-run cases score Excellent, Good and not Good at the median edges 10, 30 and 45 minutes.

## Invariants & Boundaries

- Binding invariants: `INV-8` (golden sets first), `INV-6` (no gaps).
- Writes only the fixture, the register rows and the gate; no product code.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-01a to 01c | The runner over the manifest | Every case id printed with its digest | `evaluate.py --check` |
| E44-REQ-01d | Run record: done at minute 10, check failed | not ready | Planted case |
| E44-REQ-01d | Run record with an undeclared operator input | Fails Passable | Planted case |
| E44-REQ-01e | One-byte edit; a late commit; an expected file with 184 | Each fails by name | `cargo xtask check-fixture-frozen` and the scan |

Verify: run the evaluator (every case id printed), apply each planted edit (each fails by name), revert, run `cargo xtask check-fixture-frozen` (passes).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 10)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)
