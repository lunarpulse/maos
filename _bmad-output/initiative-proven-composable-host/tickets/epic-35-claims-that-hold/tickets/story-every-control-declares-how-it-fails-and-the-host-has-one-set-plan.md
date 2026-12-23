---
title: 'pch/35.1 Every control declares how it fails, and the Host has one settings shape'
type: feature
ticket: 1
created: '2026-12-20'
status: built
baseline_revision: '0b46de61b37541229fc24f20a87f8c61057166bf'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - docs/adr/ADR-071-host-configuration-file.md
  - docs/testing/proof-contract.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R6; epic R7 (settings view only); INV-5 (AD-11, fail closed); OKR-1 (all seven holes recorded `open`); AD-16, AD-17; C-1, C-2, C-8.

**Problem:** No machine-readable table says how each control fails, and Host settings carry no declaration of what an absent key means; SSO and the budget policy file are environment-only. E36, E43 and every later E35 story need both to add rows and keys.

**Approach:** Add `docs/controls/failure-modes.toml` seeded with today's five controls and seven open holes, plus `cargo xtask check-failure-modes` in `xtask-gates`. Give `HOST_SETTINGS` an absent class per key, TOML list values, the `sso_*` keys and `budget_policy_file`, and one effective-settings view shared by boot and `maos verify --offline`. No control's behaviour changes.

## Boundaries & Constraints

**Always:** INV-5. Existing `MAOS_*` names keep their meaning; a set variable beats its key; `maos run` reads no Host file; `door_bind` stays loopback with the default when absent. Invalid Host values refuse with a typed `host_config_*` code, exit 78, before any store opens. The budget policy file keeps every `read_installer_file` protection. Shared files (`main.rs`, `host_config.rs`, ADR-071, `verify_exercises.rs`, `failure-modes.toml`) get additions only, each in its own functions or rows. Kernel forecast 0 tokei; record the measured delta. One cargo session at a time. Plants follow `docs/testing/proof-contract.md`: at most one per AC, the real-tree plant once at close, restored with `git checkout --`.

**Never:** Add `budget_refusal`, `outbound_private`, `publisher_pins_file` or `[host.remote_door]` (stories 4, 2, 6, 9). Edit `RELEASE-HOLDS.md`. Flip a hole to `closed`. Touch `maos-kernel-core`. Execute tests from the new check. Push.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| R6-1 | Seeded table | real tree | five control rows, seven `open` holes, code families; check passes | unknown key or unreadable file fails the check |
| R6-2 | Drift, one planted change each | marker with no row; row with no marker; missing test fn; unlisted `"budget_planted"`; bad `unwitnessed_continue`; opening switch with no ruling; `open_hole` naming a closed or missing hole; dangling hole control; closed hole with no witness, missing witness fn, undefined or foreign leg; second site without marker | check fails naming the cause | exit non-zero |
| R6-3 | Absent classes | `HOST_SETTINGS` | every key has one class; values match the C-2 table | test fails on missing class, a `warn` other than `budget_refusal`, a switch key that is neither `closed` nor `budget_refusal` |
| R6-4 | List key | array of comma-free elements | env name gets them joined by `,`, in order | an element with `,` refuses boot (`host_config_setting`, 78) |
| R6-5 | SSO modes | none, static (file+issuers+audience), discovery, invalid | effective verifier equals the `MAOS_SSO_*` result; env wins; absent algs RS256,ES256 | other combination, comma issuer, JWKS file over 64 KiB or non-JSON refuses boot with the existing code |
| R6-6 | Budget policy file | key names a policy | same as `MAOS_BUDGET_POLICY_FILE`; env wins | empty path, untrusted owner, symlink, group/world-writable, oversize each refused |
| R7-1 | Verify view | Host file plus env override | legs receive what boot resolves, read-only | existing legs' verdicts unchanged |
| R6-7 | Contract | new keys | `check-env-contract` passes; ADR-071 amendment per key | — |

</frozen-after-approval>

## Code Map

- `crates/maos-bin/src/host_config.rs` -- `HOST_SETTINGS` (tuple list) becomes key, env, absent class (`Closed`, `Default(&str)`, `Warn`); `HostSection`, `setting()`, `validate_setting()`, `env_overlay()`; add list values, `budget_policy_file`, `sso_*`, effective-settings view. Absent-class unit test lives here.
- `crates/maos-bin/src/main.rs:15325-15350` -- `boot_host_config` applies the overlay; build it from the same view. `:1876` area is the unrelated backup `verify`; the verify verb dispatches to `verify::run_main`. `xtask`-side: `main.rs` additions live in `xtask/src/main.rs`.
- `crates/maos-bin/src/enterprise_identity.rs:1982-2240` -- `SsoEnv::from_lookup`, `build_sso_identity`: the reference result AC6 compares against; do not change its rules.
- `crates/maos-bin/src/budget_policy.rs:14,196-225` -- `POLICY_FILE_ENV`, `from_var` (empty refused; `read_installer_file`): the key reuses it through the env name.
- `crates/maos-bin/src/operator_trust.rs:700` -- `read_installer_file`.
- `crates/maos-bin/src/verify.rs:189-250,346-380`, `verify_exercises.rs:36-46` -- `Args`, `parse_args`, `evaluate`, `Spec.produce: fn(&Path)`. Add read-only settings to the producer call (smallest diff: second parameter on the producers).
- `crates/maos-bin/tests/host_config_22_1.rs`, `verify_25_1.rs` -- extend per key; keep existing assertions.
- `xtask/src/check_failure_modes.rs` (new), `xtask/src/main.rs:67,707,1516` -- pattern of `check_env_contract.rs` (syn visitors, in-file fixture tests) and `check_composition_root_completeness.rs`; register the subcommand additively.
- `.github/workflows/discipline.yml:115-340` -- `xtask-gates`: outputs list, step, gate count comments. Also enrol where `check-env-contract` appears: `xtask/gate-registry.toml:188,578`, `xtask/src/check_ship_gate_completeness.rs:94,177,965`, `xtask/src/prepush.rs`.
- Marker sites (`// maos-control: <id>`): outbound policy `crates/maos-domain/src/outbound.rs`; budget guard `crates/maos-bin/src/budget_control.rs` and `budget_policy.rs`; door `crates/maos-control/src/lib.rs`; pin `crates/maos-bin/src/installed_spirits.rs` and `admission.rs`; A2A pin store fence, find it via the existing pin-persistence tests (`crates/maos-a2a-tcp`, `maos-bin` cohort pin persistence).
- `docs/adr/ADR-071-host-configuration-file.md` -- append one amendment per key; `docs/controls/failure-modes.toml` (new).

## Tasks & Acceptance

**Execution:**
- [x] `docs/controls/failure-modes.toml` + `xtask/src/check_failure_modes.rs` -- table, markers, family scan; fixture tests, one planted case each (R6-2) -- AD-16
- [x] marker comments on the five seeded controls; run the check on the real tree until green -- R6-1
- [x] `xtask/src/main.rs`, `discipline.yml`, gate-registry and ship-gate lists -- wire `check-failure-modes` into `xtask-gates` -- AC2
- [x] `host_config.rs` -- absent classes, list joining, `budget_policy_file`, `sso_*` keys, effective-settings view; unit and `host_config_22_1.rs` tests -- R6-3..6
- [x] `verify.rs`, `verify_exercises.rs` -- `--config <host.toml>` and the read-only view to producers; test equality with boot -- R7-1
- [x] ADR-071 amendments; `check-env-contract` green -- R6-7
- [x] Measure kernel tokei delta; run focused suites; one real-tree plant (`"budget_planted"`), record per-plant wall-clock

**Acceptance Criteria:**
- AC1-AC9 of the story hold as written; each I/O row has a test that ran.
- WHEN the real tree is checked, `cargo xtask check-failure-modes` shall exit 0, and fail on the planted literal.
- WHEN `maos serve` boots with SSO keys, the effective verifier configuration shall equal the environment-driven one.
- Kernel tokei delta shall be 0 and recorded in Implementation Notes.

## Implementation Notes

- **Kernel delta: 0.** No file under `crates/maos-kernel-core` changed (`git diff -- crates/maos-kernel-core` empty; tokei Rust code lines 56,783 before and after).
- **`maos verify --config <host.toml>`** (the open design point): additive flag, `--config=<path>` also accepted. It loads the file with `HostConfig::load` (a file `serve` would refuse exits 78, no leg runs, no report) and passes `HostConfig::effective_settings(process env)` to every producer as a second parameter. Without it the view is the `MAOS_*` process environment alone. A build without `network` refuses `--config` (exit 78).
- **One resolver.** `effective_settings.rs` (new, ungated) holds the read-only `MAOS_*` name→value view; `HostConfig::env_overlay` is the single conversion (lists joined, JWKS file read, relative paths resolved from the Host file) and both boot's `set_var` loop and `effective_settings` read it, so boot and verify agree by construction. `main.rs` `boot_host_config` is unchanged.
- **`HOST_SETTINGS`** rows are `(key, env, Absent)`; `Absent::{Closed, Default(&str), Warn}`. `door_bind` is `closed` (absent: loopback default). The SSO mode check runs at load over file keys plus the environment (a set variable counts as its key) and only when the file sets an `sso_*` key; refusals use `host_config_setting`.
- **Failure-mode table.** Seeded rows for the five controls, seven open holes, families `outbound_`, `budget_`, `installed_publisher_`. The scan skips `maos-kernel-core` (frozen, no markers), `#[cfg(test)]` items and out-of-line `#[cfg(test)] mod x;` files. `ignore` on `budget_`: `budget_ms`, `budget_warning`, `budget_exceeded`, `budget_policy_file` (Host key). Marker sites: `outbound.rs`, `timed_http.rs`; `budget_control.rs`, `operator_door.rs`; `maos-control/src/lib.rs` (bearer match); `installed_spirits.rs`, `admission.rs`; `maos-a2a-core/src/tofu.rs` (`PinPersistence`, the fence).
- **Wiring.** `check-failure-modes` is a step of `xtask-gates` (output, step, summary row, `REQUIRED_XTASK_STEPS`), in `gate-registry.toml`, `release-ready-required.toml` and prepush `GATES`.
- **Plants.** One real-tree plant (`"budget_planted"` appended to `budget_policy.rs`): the check failed `code-unlisted`; restored with `git checkout --`; plant + restore + green re-run about 33 s wall-clock.
- **Not covered by a test:** the "untrusted owner" refusal of `read_installer_file` needs a second uid; the existing reader's own tests carry it.
- **Prepush** (434 s wall): three reds, none from this change: `check-pub-field-constructors` (`maos-domain/src/ports/inference.rs`), `fmt` (`xtask/src/main.rs` `eval_report`/`dsa_score` module order), `scoped-nextest` (`erasure_live_20_11.rs` E0382). The scoped-nextest stop means the dependants' tests did not run under prepush.
- **Review pass 1 patches** (quick lens, gpt-6.2-astra; implementation by claude-sonnet-5-5): relative `--config` paths are made absolute; `HostConfig::check_budget_policy()` runs in `boot_host_config` right after the overlay (typed `host_config_setting`, exit 78, before any store opens), so the earlier note that `boot_host_config` is unchanged no longer holds; SSO refusal text carries the verifier's `SsoDownReason` code; NUL bytes refused; failure-modes rows made truthful; holes 1 to 7 required and family and leg patterns tightened; per-key SSO precedence test; `verify_25_1` test gated on `network`.
- **Final verification after patches:** `cargo test -p xtask check_failure_modes` 14 passed; `check-failure-modes`, `check-env-contract`, `check-ticket-tree` exit 0; `maos-bin --lib host_config` 2 passed; `host_config_22_1` 20 passed; `verify_25_1` 9 passed. Prepush rerun 125 s, exit 1 with the same three reds as above (none touched by this change).

## Plan Change Log

- **Evidence amendment (2026-12-22):** `Pch351Quick` is the independent reviewer of the findings triaged below; the plant and its green rerun are recorded above.

## Review Triage Log

Pass 1 (quick lens, 16 findings): high 0, medium 7, low 3, false 2, maybe-false 0; 4 rejected or deferred as noted. Routes: 10 patch, 1 defer, 5 rejected.

| # | Finding | Verdict | Route | Evidence |
|---|---------|---------|-------|----------|
| 1 | Relative `--config` leaves `budget_policy_file` relative; `check_ancestors` refuses non-absolute | medium | patch | `load` joins the key onto `path.parent()`, which stays relative for `conf/host.toml`; the reader rejects relative paths. |
| 2 | Bad policy is refused at `main.rs:2600`, after stores open, not as a typed 78 | medium | patch | `BudgetPolicy::from_env` runs after `PrincipalNamespaceIndex::open`; ADR-071 §4 wants refusal before any store opens. |
| 3a | SSO refusals lose the existing diagnostics (`sso_key_sources_exclusive`, `sso_tuning_without_discovery`) | medium | patch | AC6 says "its existing code"; refusals are free text under `host_config_setting`. |
| 3b | Unsupported `sso_algs`, or a discovery issuer absent from `sso_issuers`, passes load | low | rejected | The environment route gives the same result today; AC6 lists no such combination; the fix would duplicate verifier rules. |
| 4 | A TOML string with an escaped NUL reaches `set_var` and panics | medium | patch | `std::env::set_var` panics on NUL; a boot must refuse with a typed code instead. |
| 5 | `from_process` drops non-UTF-8 values, so a set override reads as unset | low | rejected | Unlikely input; a faithful fix changes the view's value type. |
| 6 | `maos verify --config` takes `home` and the audit signer from the ambient process | low | rejected | AC8 covers the settings legs receive and leaves every existing leg's verdict unchanged; widening `--config` to `home` is a separate decision. |
| 7 | `--config` does not run `reconcile_older_files`, yet docs say it refuses what `serve` refuses | low | patch | Direct fix: state in the docs that verify applies the load-time refusals only. |
| 8 | `inference_mode` absent label ignores the cassette precedence | low | patch | `ResolvedInferenceMode::resolve` picks replay when a cassette is set; the label must say so. |
| 9 | `failure-modes.toml` overstates `outbound_policy`, leaves door `codes` empty, and `a2a_pin_store` claims no pin applies past a failed fence | medium | patch | `tofu.rs::pre_fence` degrades the store but still narrows in memory; the door returns `unauthorized`; hole 1 is open because some adapters bypass the policy. AC1 requires a truthful table. |
| 10 | The scan excludes `maos-kernel-core`, hiding `io/mod.rs:131` (`outbound_unbound_refused`) | medium | defer | A marker comment would break the kernel physical pin; the plan forbids touching the kernel. The gate needs an explicit accounting mechanism, which the contract does not define. |
| 11 | `has_fn` and `spec_ids` are textual | false | rejected | C-1 specifies the file-contains-`fn <name>` check; `SPECS` is the only `id:` list in `verify_exercises.rs`. |
| 12 | `markers_of` reads markers inside `#[cfg(test)]` | low | rejected | Unlikely; a fix needs a second parse path. |
| 13 | Deleting hole 7 or the `budget_` family passes the gate | medium | patch (holes) | AC1 lists seven holes; require ids 1 to 7. The family-deletion half is rejected as low. |
| 14 | Strict schema not enforced: missing list fields default; family prefix and leg pattern accept digits and `__` | medium | patch (patterns) | The contract patterns are `^[a-z]+(_[a-z]+)*_$` and `claim.hole<id>.[a-z_]+`; the missing-field half is rejected as low. |
| 15 | The R6-5 test compares debug strings and covers only audience and issuers for precedence | medium | patch | AC6 requires each key alone and with its variable set. |
| 16 | `verify_25_1` config test has no `network` feature guard | low | patch | `resolve_settings` returns the unsupported-build error without it; `host_config_22_1` guards its file. |

## Design Notes

- One resolver, two callers: `effective_settings(file: Option<&HostConfig>, env)` returns env value else key value per setting. Boot applies it as the overlay; verify passes it read-only. Equality then holds by construction.
- `maos verify` has no Host-file input today; the design leaves how it finds one open. Decision: additive `--config <host.toml>` (same spelling as `maos preflight --config`); without it, settings come from the environment alone. Report it to the operator.
- `sso_jwks_file`: read at load (64 KiB bound, JSON parse), its JSON placed in `MAOS_SSO_JWKS`; set variable wins. Mode check (exactly none, static or discovery) runs at load; the verifier's own rules stay the authority for existing codes.
- Families: list only prefixes needed by the five seeded rows, each with an `ignore` list for non-code literals; widen later stories' rows, not this one.

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo test -p xtask check_failure_modes` -- expected: pass
- `cargo run -p xtask -- check-failure-modes` -- expected: exit 0
- `cargo run -p xtask -- check-env-contract` -- expected: exit 0
- `env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --test host_config_22_1 --test verify_25_1` and `cargo test -p maos-bin --lib host_config` -- expected: pass
- `cargo run -p xtask -- check-ticket-tree` (fallback `./target/debug/xtask check-ticket-tree`) -- expected: exit 0
- `cargo run -p xtask -- prepush` -- expected: exit 0, record wall-clock
