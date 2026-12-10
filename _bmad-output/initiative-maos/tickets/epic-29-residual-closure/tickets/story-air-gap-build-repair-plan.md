---
title: 'Air-gap build repair'
type: story
ticket: 6
created: '2026-12-10'
status: ready-for-dev
baseline_revision: '52b0c095496963a49a0bcb1bf3a6c8bfaca6bd54'
risk: high
---

# 29.6 — Air-gap build repair

Target: [story](story-air-gap-build-repair.md), R6. Start independently; 29.5 consumes the landing SHA. Local, locked, offline, no spend.

## 1. Measure before editing (AC1–2)

The orchestrator observed unresolved `worker_workspace`, `maos_providers` and `operator_trust` imports at the integration base (`b428daae` plus the Epic 29 filing). Epics 24–28 omitted this check. The first bad commit has **not** been measured. In isolated revision snapshots, run `cargo check --locked --offline -p maos-bin --bin maos` once per row, with exactly these additional arguments. Do not unify features via a workspace check.

| Additional arguments | What a pass establishes |
|---|---|
| `--no-default-features --features air-gap` | Named compile-shape control, not the deployment binary |
| `--no-default-features` | Bare engine-free, no-network control |
| (none) | Shipped default (network, online adapters and WASM host) |
| `--no-default-features --features network,wasm-host` | Bootable enterprise profile without online adapters |
| `--no-default-features --features network` | Engine-free network check; not the WASM posture suite |

Measure the matrix at `f8dbcba0` (before 24.1 implementation), `49addb73` (24.1), `eaf7d506` (E25 closure), `b0228dfc` (E26), and the integration revision. Bisect the observed good/bad interval using the exact air-gap command, not commit subjects. If the earliest checkpoint already fails, go back to a measured good ancestor. Distinguish unavailable offline dependencies/toolchain from compiler failures; do not infer a first bad SHA across skipped revisions. Verify the first bad SHA and its good parent; record first diagnostic, changed boundary, per-shape exit and later independent failures separately. Re-run the matrix on the repaired candidate.

**Evidence at filing HEAD.** `crates/maos-bin/Cargo.toml:14–38` declares the five shapes and optional providers; AG-1 lines 3–18 and ENT-1 line 276 distinguish compile from deployment. Correction: “air-gap enterprise-posture build” → **compile-only `air-gap` control** plus **bootable default / `network,wasm-host` posture**. The 23.6 plan lines 125,158,170–174 and `crates/maos-bin/tests/airgap_posture_23_6.rs` (crate-level `cfg(network)`) explain why a green zero-test invocation in the named control is worthless.

## 2. Repair feature boundaries (AC2–4)

Inventory every failing caller in both library and binary. Use existing feature and platform predicates at the narrowest dependency boundary. Keep supported Unix checks Unix-specific. No permissive stub, fabricated audit event, caller-controlled trust fallback, new dependency or feature. Preserve default stdout/stderr bytes, exit status, authorization decisions and durable effects; compare before/after using identical fixed local inputs, including `--version`, invalid credentials and purge refusal. Compare audit contents on stable fields, not generated IDs or clock values.

| Decision | Options | Recommendation, evidence and ruling |
|---|---|---|
| D-29.6-01 — trust and policy | A: make installer trust and local authorization available on Unix without network; isolate only SSO adapter composition. B: gate all trust consumers. | A, ruled as recommended. `lib.rs:144–145` currently hides `operator_trust`; its protected file reader is used by `budget_policy.rs:194` and `policy_containment.rs:378`. Preserve store/bearer binding, policy and audit checks. If configured authorization requires an unavailable adapter, refuse before effects; never treat it as unconfigured. |
| D-29.6-02 — workspace and purge | A: expose local inventory, locking and mount validation helpers offline; gate only genuinely network-dependent Worker launch composition. B: gate workspace purge branches. | A, ruled as recommended. `lib.rs:224–225` hides `worker_workspace`, but `purge.rs` and `purge_runtime.rs` use it to prove retained paths and lock slots; an offline install can have residue from another build. Preserve strict refusals and footprint reporting, including binary dispatch. |
| D-29.6-03 — budget and provider | A: gate provider imports, guarded dispatch and their wiring on `network`, retain local policy, ledger and denial handling. B: gate the entire budget subsystem. | A, ruled as recommended. `budget_control.rs:36,469–496` binds the optional provider trait; the same controller owns local budget decisions. Follow `budget_*.rs` callers, keep `policy_containment` enforcement and audit reachable, and do not introduce a dummy driver. |

## 3. Witnesses, plants and standing verification (AC2–5)

- Run both no-network binaries' `run` refusal against fresh state; check exit, typed refusal and absence of fake log. Exercise production local trust/policy intake with valid installer material and with an unprotected file or mismatched store pin. Require denial before any protected write, without losing the expected audit result. Exercise retained/busy workspace handling on local fixtures; do not claim signed-host or XFS proof.
- Run `cargo test --locked --offline -p maos-bin --test airgap_posture_23_6` with default features and again with `--no-default-features --features network,wasm-host`. Record named executed tests, including positive identity and refused assertion, and the adapter matrix/control; distinguish failures and skips. Do not run a live adapter. AG-1 namespace evidence is separate, not required or claimed here.
- **Doc coordination:** 29.4 owns `docs/testing/proof-contract.md`. After its standing block lands, append one air-gap verification row containing the exact named compile-control check and both posture commands above. Extend its existing inventory witness to require the actual executable selections with their flags; no parallel registry or new xtask gate.
- **Falsification:** apply each plant separately on a disposable candidate, record the expected failing command/assertion, restore and rerun green: (1) make the provider import unconditional again — named and bare controls must fail to compile; (2) bypass the installer-file protection check — the invalid local policy witness must detect acceptance; (3) skip workspace lock/refusal — the busy-slot witness must detect deletion or false success; (4) suppress accepted identity audit append — the positive posture witness must miss its identity row; (5) replace the posture profile in the standing row with `air-gap` alone — the inventory witness must reject it even though Cargo can report zero tests passed.
- **Full independent review:** trace all changed `cfg` arms (including their callers) for authorization, audit and cleanup loss; re-execute both compile controls and positive/negative posture witnesses on the final SHA. Deliver the revision, matrix, restored plants and scoped evidence to 29.5.

## Kernel and kLOC forecast

Kernel +0 tokei (+0.000 kLOC), projected 22,919; 81 below the 23,000 alarm, envelope 24,000. Method: read the host manifest, module gates and trust, budget, policy and purge boundaries above; only host composition, focused tests and the proof contract change. At landing measure `check-kernel-baseline` and `kloc-check --json`. No pin/HISTORY churn for +0; any separately approved baseline change uses `scripts/repin.py` and its HISTORY row in the same commit.
