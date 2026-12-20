# Boot-Spirit manifest record before `Running` — fix evidence

Diagnosis: `diagnosis.md` (same directory). Failure: hosted run 43255653207,
`one_daemon_one_door_16_1::cold_swap_refuses_mira_before_unload` got
`cold_swap_predecessor_unknown` instead of `cold_swap_unrestorable`.

## Fix (`crates/maos-bin/src/main.rs`)

Both `maos run` boot arms now go through one helper, `admit_boot_spirit`
(`main.rs:10204-10241`), instead of calling `load_admit_start` and recording afterwards.

- The helper calls `load_admit_start(.., StartPolicy::StartNow, on_loaded)`. Its `on_loaded`
  callback runs `record_admitted_manifest(admitted_manifests, gated.spirit_id,
  gated.manifest_toml)` first, sets an `AtomicBool`, then runs the existing `pid_fixups`.
- If the admission returns `Err` and the callback had run, the helper removes the entry again.
  If the callback never ran, nothing was recorded, so nothing is removed.
- Call sites: topology arm `main.rs:5981-6000` (was `:5981-6006`); standalone arm
  `main.rs:6869-6890` (was `:6874-6902`). Both late `record_admitted_manifest(..)` calls
  (old `:6006`, `:6902`) are deleted.
- The `~:6006` topology arm had the same shape (start, then record), so it is fixed too.

## Ordering argument

1. `admit_inner` (`admission.rs:1218`) reaches the SCB through `scheduler.load_obj` (`:1270`).
   The SCB is `Loaded` after that, never `Running`.
2. It calls `on_loaded(pid)` at `admission.rs:1307`, synchronously, with no `.await` between
   `load_obj` returning and the callback running. The record is written there.
3. Only later, at `admission.rs:1410-1411`, does it call `scheduler.start(pid)`. That is the
   only caller path of the `Running` transition for this pid
   (`scheduler_loop.rs:410-413`: `start` does `transition(Running)`).
4. The cold-swap path reads the record via `PrivateOps::admitted_manifest` (`main.rs`
   `BinPrivateOpsImpl::admitted_manifest`) after `resolve_pid`. A Spirit that has been
   observed `Running` has therefore already had its record written, so the 409 reason can no
   longer be `cold_swap_predecessor_unknown` for a booted Spirit.
5. Before `on_loaded` the SCB is not `Running`. The `await_running` precondition in the
   test (`one_daemon_one_door_16_1.rs:175-189`) cannot be satisfied inside the old window.

## Rollback / consistency of other users of `AdmittedManifests`

`AdmittedManifests` has exactly three writers and one reader in `maos-bin/src`. Nothing
removes entries except the new path.

| Site | Behaviour after the change |
|---|---|
| `admit_boot_spirit` (boot, both arms) | Record in `on_loaded`; remove on `Err` iff the record ran. Admission failures after `on_loaded` are `bind_storage_identity` (rolled back), `admit_spirit` (rolled back), `scheduler.start` (rolled back, or `HookPanicked` where `handle_crash` owns teardown). Every one returns `Err`, so every one drops the record. Both boot arms then abort the run (`?`). |
| `load_spirit` (door `load`, `main.rs` ~10503) | Unchanged. `StartPolicy::LeaveLoaded`: the Spirit is never `Running` inside `load_admit_start`; the record follows a successful admission. |
| `load_spawned` (door cold-swap re-admit, ~10551) | Unchanged. See residual below. |
| `record_upgraded_manifest` (hot swap / migrator hop) | Unchanged. It overwrites an existing entry per committed hop. Boot-recorded entry is the entry it overwrites. |
| `admitted_manifest` (cold swap predecessor read + restore source) | Unchanged reader. Now sees the record for any booted `Running` Spirit. |
| Unload / crash teardown | Unchanged: they never removed entries (the map keys by id and the cold swap reads it only after `resolve_pid`, which has no pid for an unloaded Spirit). An unload during boot therefore sees either no record (failed admission, withdrawn) or the record of an admitted Spirit. |
| Duplicate topology id | The second entry's `load_obj` returns `AlreadyLoaded` before `on_loaded`, so it never records and the live incarnation's record is kept. This is why the removal is conditional on the callback having run. |

### Residual (outside this assignment's edit scope)

- `load_spawned` -> `admit_spawned` (`spawned_lifecycle.rs:679`, `StartPolicy::StartNow`) still
  records after the start, so a cold-swap *successor* that is a spawned component is `Running`
  slightly before its record. That path is serialized behind the swap that created it and is
  not the boot Spirit; fixing it needs an edit in `spawned_lifecycle.rs`/`admission.rs`
  callbacks. Not changed.
- `installed_spirits.rs:90` (installed components at boot) never records at all (existing
  behaviour; `spawned_installed_20_9` documents "no retained text at all").

## Witness

No deterministic witness added. A test that holds the boot Spirit between `Loaded` and
`Running` would need a delay seam in `on_start`/`start`, and the repo has no existing one; adding
one is a new production hook, which the assignment excludes. The existing test
(`cold_swap_refuses_mira_before_unload`) covers the post-fix behaviour on its normal path, and
the ordering argument above is by construction (no `.await` between `load_obj` and
`on_loaded`; `start` strictly after).

## Proof

| Check | Command | Result |
|---|---|---|
| Boot admission + cold swap | `cargo nextest run -p maos-bin --locked --test one_daemon_one_door_16_1` | 48 run, 48 passed, 1 skipped (includes `cold_swap_refuses_mira_before_unload`, `ac1_19_5_cold_swap_admits_the_successor_at_a_new_pid`, `ac1_19_5_a_refused_cold_swap_*`) |
| Other boot-admission binaries | `cargo nextest run -p maos-bin --locked --no-fail-fast --test spawned_swap_20_9 --test spawned_door_20_9 --test spawned_installed_20_9 --test topology_delegation_1a --test smoke_mira_nash_tcp_8_13 --test observer_live_17_4 --test cohort_daemon_smoke_13_5c ...` | all non-T3 tests pass |
| T3-requiring tests | `root_shutdown_unload_16_3` (10 fail), `worker_supervision_16_3`, `epic_halt_resume_19_4`, `smoke_cli_wrapper_8_12` | NOT run: panic `MAOS_T3_RUNTIME must select the provisioned runtime` (`t3_substrate.rs:27`) or `test fixture stale ... worker-cli-fixture` (`fixtures.rs:535`). Environmental; fixtures not rebuilt. |
| fmt | `cargo fmt --all -- --check` | clean |
| clippy | `cargo clippy -p maos-bin --locked` | no diagnostics in the changed hunks (`main.rs` 5981-6001, 6869-6892, 10204-10241) |
| `check-serde-error-handling --json` | xtask gate | passed, 0 violations |
| `check-kernel-baseline --json` | xtask gate | passed, 26062 = pinned |
| `check-service-boundary --json` | xtask gate | exit 0 |
| `invariant-lock --changed-files crates/maos-bin/src/main.rs --json` | xtask gate | no touched invariants, no regression |
| `kloc-check --json` | xtask gate | FAIL: maos-bin 38789 (pin 38767, +22), aggregate 203466 (hardfail 203445). `xtask/kloc.toml` not edited. |
