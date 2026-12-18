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

These are the known environment-dependent reds (the `crypto_real_boot_20_13`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8` and `directed_task_22_4` targets and their siblings). Earlier builder reports of 16 to 139 failing tests came from stale fixture binaries and a half-built target directory while builders ran concurrently; after `build-test-fixtures` the failing set is these 8 at both revisions. A baseline taken from a second worktree sharing the target directory was discarded as contaminated.
