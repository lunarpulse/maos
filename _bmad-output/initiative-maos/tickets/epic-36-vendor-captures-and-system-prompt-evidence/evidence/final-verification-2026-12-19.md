# Epic 36 final offline verification (2026-12-19)

Revision under test: branch `bmad/31.4-one-resolver` at `cd455129` (code), ticket commits up to `90fc3492`. Scope: operator decision of 2026-12-19 (36.4-36.7 cancelled; 36.1 and 36.3 finish; 36.2 stays done). No live vendor call, credential or spend was used. Vendor interoperability is UNVERIFIED (not failed, not verified).

## Method
One worktree and one target directory, run back to back with no other builder active: `cargo fmt --all --check`; `xtask check-kernel-baseline`; `cargo test -p xtask --no-fail-fast`; `cargo build --workspace --bins`; `xtask build-test-fixtures`; `cargo test -p maos-bin --no-fail-fast`; `cargo test -p maos-providers -p maos-domain`. All with `--locked --offline`.

## Results
| Check | Result |
|---|---|
| `cargo fmt --all --check` | pass |
| Kernel baseline | pass: `maos-kernel-core/src` = 29,349 lines, pinned 29,349 |
| `xtask` whole | 1,421 passed, 0 failed |
| `maos-providers` lib | 325 passed, 0 failed |
| `maos-domain` and other targets of those two packages | all `ok`, 0 failed |
| `maos-bin` whole | 2,139 passed, 8 failed |

## Baseline comparison (`maos-bin`)
The 8 failing names are identical to the 8 recorded in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md` (measured at `e64da496` and at the epic 35 head with identical sets). The set difference is empty in both directions, so there is no new regression:

- `admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode`
- `fast_t2_crash_then_restart_orders_one_downgrade_after_crash`
- `memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal`
- `resource_downgrade_append_panic_follows_live_child_observer_installation`
- `resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart`
- `resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row`
- `resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row`
- `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`

They are environment-dependent (cgroup/sandbox support and one signed-manifest installation test) and unrelated to model, price, pin, continuation, system-prompt or capture code.

## Independent review outcomes (retained stories)
- 36.2: independent review of the three evidence notes, round 2 ACCEPT-WITH-FIXES, remaining fix applied.
- 36.3: independent review ACCEPT-WITH-FIXES, then round 2 ACCEPT at `9426f1f7` (resumed-transition witnesses through the real drivers; planted reds recorded).
- 36.1: code review and privacy review rejected three rounds; the final blocker-only round (five concrete offline blockers, then one regression) was fixed at `8c332f4a` and `cd455129`; the code reviewer confirmed its two blockers, the privacy reviewer returned ACCEPT on the last confirm pass. Residuals are recorded in the plan and the runbook (approval authenticates record contents relative to a trusted commit, not a person; conservative schemas refuse valid but unlisted vendor fields; only base64, base64url, hex, percent and JSON-escape encodings are examined; numeric header values are exempt only by known counter names).

## Not run
`xtask prepush`, hosted CI and the container image size measurement. These are not required by the revised criteria and were not performed.
