# maos-bin whole-suite comparison by test name (2026-12-18)

Method: one worktree, one target directory, three commands per revision, run back to back with no other builder active: `cargo build --locked --offline --workspace --bins`, `cargo run -q --locked --offline -p xtask -- build-test-fixtures`, `cargo test --locked --offline -p maos-bin --no-fail-fast`. Failing tests are the names of `test ... FAILED` lines.

| Revision | Passed | Failed |
|---|---|---|
| `e64da496` (epic 35 baseline, before any 35.x or 31.7 change) | 2082 | 8 |
| `4e712d26` (all of epic 35 built and fixed through round 3 plus 31.7 built) | 2129 | 8 |

Failing tests are the identical set of 8 names at both revisions; the set difference is empty in both directions:

- `admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode`
- `fast_t2_crash_then_restart_orders_one_downgrade_after_crash`
- `memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal`
- `resource_downgrade_append_panic_follows_live_child_observer_installation`
- `resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart`
- `resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row`
- `resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row`
- `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`

These 8 are environment-dependent reds present before any epic-35 or 31.7 change: the resource-downgrade and tier-2 spawn tests (they need cgroup and sandbox support not configured here) and one signed-manifest installation test. Neither set contains a test of a model, price, pin or continuation.

## Other affected crates: before (`e64da496`) and after (`3c243b86`)

Same method (workspace bins and test fixtures built first, `--no-fail-fast`); no test failed at either revision in these suites.

| Suite | `e64da496` passed / failed | `3c243b86` passed / failed |
|---|---|---|
| `maos-providers` (all targets) | 299 / 0 | 325 / 0 |
| `maos-domain` | 429 / 0 | 429 / 0 |
| `maos-bench` (lib) | 157 / 0 | 158 / 0 |
| `maos-eval` (lib) | 41 / 0 | 41 / 0 |
| `maos-journey-test` | 151 / 0 | 151 / 0 |
| `xtask` | 1,399 / 0 | 1,399 / 0 |
| `maos-bin` (8 identical environment reds at both) | 2,082 / 8 | 2,138 / 8 |

## Integration branch `integrate/maos-final` (merge of origin/main and the epic 31-36 branch)

The merge had kept this branch's `crates/maos-bin/src/workflow.rs`, which dropped origin/main's call-timing code (`CallTiming`, the debug-only timing override file, the 150 s call-token lifetime). Three `workflow_live_cli` tests (`timed::*`) failed as a result. `workflow.rs` is now origin/main's version, which already carries the reasoning-intent options this branch needs.

After the fix: `workflow_live_cli` 11/11, `workflow::call_token_tests` 1/1, `worker_terminal_facts_17_7` 36/36, `check-kernel-baseline` 29,349. Whole `maos-bin` (`--no-fail-fast`) fails exactly the same 8 names listed above (7 in `spawned_scope_17_3c`, 1 in `wasm_skill_authoring_20_8`); no new failure.
