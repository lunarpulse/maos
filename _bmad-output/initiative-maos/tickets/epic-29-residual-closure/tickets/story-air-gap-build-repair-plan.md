---
title: 'Air-gap build repair'
type: feature
ticket: 6
created: '2026-12-10'
status: done
baseline_revision: '52b0c095496963a49a0bcb1bf3a6c8bfaca6bd54'
risk: high
---

# 29.6 — Air-gap build repair

Closure (2026-12-10): done by operator standing delegation after a lenient subagent risk check (29.1 DONE-OK, 29.2 DONE-OK, 29.3 DONE-WITH-RISK, 29.4 DONE-WITH-RISK, 29.5 DONE-WITH-RISK, 29.6 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. [Integrated verification](../epic-29-residual-closure.md#residual-closure).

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

## Implementation Notes

Base: worktree head `97be6964` (Epic 29 filing) plus the uncommitted Lane C change; no candidate commit yet (orchestrator formats and commits). Review: pending (different family, full tier); no correction rounds used.

**Bisect (AC1).** Every row is `cargo check --locked --offline -p maos-bin --bin maos` plus the shape's arguments, in a throwaway detached worktree with its own target; all inputs were available offline (no skipped revision). `ok` = exit 0, `FAIL` = exit 101 (compiler errors only).

| Revision | air-gap | bare (`--no-default-features`) | default | `network,wasm-host` | `network` |
|---|---|---|---|---|---|
| `f8dbcba0` (pre-24.1) | ok | ok | ok | ok | ok |
| `49addb73` (24.1) | FAIL (1) | FAIL (1) | ok | ok | ok |
| `eaf7d506` (E25 closure) | FAIL (4) | FAIL (4) | ok | ok | ok |
| `b0228dfc` (E26) | FAIL (13) | FAIL (13) | ok | ok | ok |
| `97be6964` (integration) | FAIL (13) | FAIL (13) | ok | ok | ok |

First bad revision: **`49addb73`** (24.1), good parent `f8dbcba0` (verified: `49addb73^` is `f8dbcba0`). First diagnostic: `error[E0433]: cannot find 'orchestrator_root' in the crate root` at `shell_host.rs:380` (the halt-resolution evidence helper lives in the `network`-gated `orchestrator_root`; `shell_host` is not gated). Later independent failures, same shapes only: by `eaf7d506` `budget_control.rs:36` (`maos_providers`, introduced by 24.6 `43227fbe`) and `budget_policy.rs:194`/`policy_containment.rs:378` (`operator_trust`, hidden by 24.1's `network, unix` gate); by `b0228dfc` seven `worker_workspace` uses in `purge.rs`/`purge_runtime.rs` (E26 purge accounting, `84d65f00`; the module gate itself dates from `c535e434`, 19-3). The three network shapes never failed. Matrix re-run on the repaired candidate: all five shapes `Finished` (exit 0).

**Gating map (default build unchanged: every attribute only wraps provider/SSO-adapter items or moves a pure function).**
- `lib.rs`: `operator_trust` `#[cfg(all(network, unix))]` -> `#[cfg(unix)]` (D-29.6-01); `worker_workspace` `#[cfg(network)]` removed (D-29.6-02; the module only needs `maos_domain`, `rustix`, `purge`).
- `operator_trust.rs`: the SSO adapter pieces only: `enterprise_identity` imports, `IdentityAssertionPort`, `TrustRecord::build_sso_identity` and `SsoTrust::On`'s `SsoEnv` payload are `network`. Without `network` the registry entry is still fully validated (policy, key source read under the protection checks, audience) and yields `SsoTrust::On()`: the fact that SSO is pinned on is kept, never read as off, and the only consumer (`operator_oneshot::real`, still `network` + unix, as are `main.rs`'s direct one-shots) is not compiled; unavailable builds keep refusing with `operator_trust_unavailable_build`. Installer-file protection (`read_installer_file`) is the shared offline primitive for `budget_policy` and `policy_containment`.
- `budget_control.rs` (D-29.6-03): `maos_providers` import, `refused`, `attempt_id`, `Attempt`, `admit`, `before_dispatch`, `settle`, `GuardedProvider`, `guard_providers` and their imports are `network`; ledger, tick, halt, override and deny publication stay. Three fields/fn only read by dispatch carry `cfg_attr(not(network), allow(dead_code))`.
- `shell_host.rs` / `approval_hold.rs` / `orchestrator_root.rs`: the pure `has_attributed_resolution_of` moved verbatim from `orchestrator_root` (`network`) to `approval_hold` (ungated) so the shell's halt-resolution evidence check does not depend on a network module; `orchestrator_root::has_attributed_resolution` calls it. `tests/operator_r2_group_c_24_1.rs` plant text updated for the new path.
- `main.rs`: `acquire_source_launch` and `swap_context_of` were `#[cfg(feature = "wasm-host")]` but use `network`-gated library modules and `maos_registry`; now `all(network, wasm-host)`. Latent: `--no-default-features --features wasm-host` (not one of the five shapes) did not compile before; it does now. No effect when `network` is on.

**Witnesses and tests.** `crates/maos-bin/tests/residual_closure_29/air_gap_build_29_6.rs` (module file; root `mod air_gap_build_29_6;` added at integration; run here through a temporary root, since deleted): `the_air_gap_feature_enables_nothing`; `every_network_only_item_use_is_behind_a_gate_that_enables_it` (Cargo.toml's optional-only dependencies, every use in `src/` behind a `cfg(feature)` that enables that dependency, found on the item, an enclosing block or the module declaration chain; strings/comments blanked; `cfg(test)` skipped; >100 uses scanned); `every_gated_library_module_is_used_only_behind_a_gate_of_its_feature`; `offline_safeguards_are_not_network_gated` (D-29.6-01..03 pins); `the_workspace_slot_lock_reports_busy_and_refuses_a_foreign_device_or_a_symlink`. Static heuristic, by indentation and attribute text: it will flag a gate expressed as `cfg!`/`if cfg!` or a gated statement preceded by a same-indent sibling; none exist today.

**Plants** (one at a time from green, restored by sha256, tree rebuilt unmutated): P1 provider import unconditional -> air-gap and bare `cargo check` fail E0432 and two static witnesses red; P2 installer-file protection bypassed in `read_installer_file` -> `r9_the_policy_file_must_be_protected` and `the_rules_file_must_be_a_protected_regular_file` red; P4 `append_identity_asserted` suppressed -> `the_posture_boots_from_local_material_and_writes_one_identity_row` red; P5 `worker_workspace` re-gated -> air-gap `cargo check` E0432/E0433 and two static witnesses red; P7 `acquire_source_launch` gate narrowed to `wasm-host` -> both gate witnesses red; P3b `lock_slot` flock skipped -> the new slot-lock witness red. **Not witnessed (green under mutation):** P3a busy-slot arm of `purge_runtime` removed, and P6 the policy-admission join of `has_attributed_resolution_of` weakened. P3a: the purge callers only reach `lock_slot` with a root-owned quota inventory, which a non-root run (and `unshare -Ur` is refused here) cannot provision, so `purge_residue_20_10`'s quota paths report untrusted-inventory residue before the lock; it needs a root run. P6: no test pins the join (the function moved verbatim; the existing witnesses only cover the no-row and committed-row cases). Plan plant (5) (standing-row profile replaced by `air-gap` alone) is not applicable until the 29.4 block exists.

**Evidence (observed, local, offline):** `cargo check` all five shapes exit 0 on the candidate; `cargo check --workspace --all-targets` Finished; `cargo test -p maos-bin --test operator_plane_24 --test cohort_daemon_smoke_13_5c --test egress_usage_26_3 --test fleet_26_1 --test worker_workspace_19_3 --test purge_residue_20_10 --test operator_r2_group_c_24_1`: 95/9(+1 ignored)/8/10/23/19/6 passed; `airgap_posture_23_6` 7/7 passed in default and in `--no-default-features --features network,wasm-host` (identity row positive, refused assertion no row, adapter-removal and default-control tests executed in their shapes); gates PASSED: check-ticket-tree, check-env-contract (218 vars), check-test-cost, check-dependency-closure, check-kernel-baseline (29,326), kloc-check (kernel 22,919; aggregate 289,081), check-service-boundary. The air-gap `run` refusal and default stdout/stderr byte comparison were not re-executed as a scripted before/after (default-behaviour parity rests on the diff review: only attributes, a verbatim function move and the SSO-payload branch under `network`, plus default-build tests unchanged and green) [INFERENCE for byte-identity].

**For the orchestrator at integration (29.4 block not in this tree, so `docs/testing/proof-contract.md` is untouched).** Append to the standing verification set this row, and extend the 29.4 inventory witness to require the exact flags:

```
air-gap | cargo check --locked --offline -p maos-bin --bin maos --no-default-features --features air-gap ; env -u CI cargo test --locked --offline -p maos-bin --test airgap_posture_23_6 ; env -u CI cargo test --locked --offline -p maos-bin --no-default-features --features network,wasm-host --test airgap_posture_23_6
```

Add `mod air_gap_build_29_6;` to the residual-closure test root. Residuals: purge-caller busy-slot and the `has_attributed_resolution_of` join are not witnessed here (above); one-shot operator admission (`operator_oneshot::real`) stays `network` + unix, so offline builds refuse direct one-shots rather than admit them; no signed-host or XFS proof is claimed.

**Standing-row plant 5 now run:** the air-gap row is in `docs/testing/proof-contract.md` and `verification_set_29_4.rs` requires its exact selections; `air-gap`-only posture, renamed feature and removed control row are red (see commands in the closing report).
