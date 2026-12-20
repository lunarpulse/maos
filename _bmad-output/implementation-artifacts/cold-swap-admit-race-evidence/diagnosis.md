## Verdicts

| Failure | Verdict | Rerun honest? |
|---|---|---|
| 1. `cold_swap_refuses_mira_before_unload` in `check-multi-tenant-loom` | Rare real race, product and test. The product refuses with the wrong reason. It is fail-closed, transient and retryable. A slow hosted runner exposed it. | Yes, as environmental. It is not a pure flake: the window is real and unfixed. |
| 2. `check-test-budget` overruns | Hosted variance. No regression. | Yes. |

## Failure 1: `cold_swap_predecessor_unknown`

**What records the "admitted manifest".** `record_admitted_manifest` (`crates/maos-bin/src/main.rs:10208`) writes an in-memory `AdmittedManifests` `RwLock` map. `PrivateOps::admitted_manifest` reads it at `main.rs:10605`. The cold-swap path `operator_door.rs:1486` does `scheduler.resolve_pid`, then `admitted_manifest` at :1500, and returns `cold_swap_predecessor_unknown` (409) at :1502 if the map is empty. There is no journal, channel or async write here.

**Order for the boot Spirit.** Mira is the boot manifest of `maos run`, written at `main.rs:6902`. The sequence is:
1. `load_admit_start` (`main.rs:6874`) calls `scheduler.start(pid)`. In `scheduler_loop.rs:410-431` this does `transition(Running)`, then a TL insert, then `dispatcher.fire_on_start(...).await`.
2. `admit_inner` then runs `authorize_principal_writes`, loads the posture ceiling, and returns.
3. Only after that does `main.rs:6902` call `record_admitted_manifest`.

The SCB is therefore `Running` and visible to `maosctl spirit inspect` before the manifest is recorded. The window spans the `on_start` hook await, the TL insert, and the return path. The test's precondition is `await_running` (`one_daemon_one_door_16_1.rs:175-189`), which reads that same SCB state. `pid_of` and `lifecycle_state` read it too. Nothing makes the test wait for the record.

**Why this run.** The `maos-bin-whole-package-parallel-isolation` leg runs plain `cargo test -p maos-bin` with default parallelism (`xtask/src/check_multi_tenant_loom.rs:1855-1864`). Many daemons run in one process tree at once. A daemon's main task can be starved between `start()` returning and the record. The test's own gap between `await_running` and the upgrade call is only about 30-100 ms: a file read, `write_fixture`, a `pid_of` subprocess, and `tl_frames`.

The `load` door path is not affected. It uses `StartPolicy::LeaveLoaded` and records right after (`main.rs:10503`), and the start is a separate door call. Only the boot arm has the gap. The `main.rs:6006` boot arm needs a quick check, but it has the same shape.

**Did fe44017a or 08608151 change it?** No.
- `git show --stat fe44017a` touches `spawned_lifecycle.rs`, `spirit_session.rs`, `supervision.rs`, wasm-host files and tests, with no change to `operator_door.rs`, `admission.rs` or the record ordering.
- 08608151 changes only `supervision.rs` and a root-shutdown test helper, plus a 9-line `main.rs` hunk at about :4940 (`declare_once_pass`). Its `State.Running` readiness change is in `root_shutdown_unload_16_3.rs`, not this test.
- `git diff 1acac36e 80b5b931` is exactly one line in `docs/runbooks/provisioning-checklist.md`. The failing and passing runs have identical code.

**Evidence table.**

| Run | Sha | `check-multi-tenant-loom` | Mira test in nextest junit |
|---|---|---|---|
| 43255653207 | 80b5b931 | FAIL, `cold_swap_predecessor_unknown`, 47 passed / 1 failed in 7.12 s | 0.729 s |
| 43243673212 | 1acac36e | pass | 0.434 s |
| 43236109451 | 582f9509 | pass | 0.452 s |
| 43215484029 | 23b2200b | pass | 0.439 s |
| 43211291217 | fe44017a | FAIL, but a different test (`ac4_v3b_sigterm…`) | 0.423 s |
| 14 other main runs, 43104682092 to 43186583280 | | no loom failure or Mira failure | 0.42-0.46 s |

Loom job logs checked: 12 earlier main runs from 43140995903 to 43243673212, plus this one. The nextest junit for Mira shows no failure in any of 15 runs. In the failing run the Mira test took 0.729 s versus 0.42-0.46 s normally, which fits a slow runner. This is the first hosted occurrence I found. I only scanned the last 15 or so runs.

**Fix options.**
- **Product fix (recommended, minimal):** record the manifest before the Spirit can read as `Running`.
  - In `main.rs:6892`, the `&mut |pid| { for fixup in … }` closure is the `on_loaded` callback. Admission calls it after the pid is assigned and before `start`. Add `record_admitted_manifest(&admitted_manifests, &gated.spirit_id, &gated.manifest_toml)` there.
  - Remove the entry again on the `Err` path at `main.rs:6899`, because an unadmitted Spirit must not leave a stale record (admission rolls back the SCB).
  - Delete the now-redundant call at :6902.
  - Effect: the refusal reason is always right for any Spirit that has an SCB. The cost is one extra map remove on the failure path. It touches `main.rs`, so it needs the usual cutover review. I did not check the file's size-limit gates.
- **Test-only alternative:** in `Root::spawn` (`one_daemon_one_door_16_1.rs:171`), after `await_running`, also wait until `spirit upgrade --policy cold-swap` stops returning `cold_swap_predecessor_unknown`. That is a workaround and leaves the wrong-reason window in production. I do not recommend it as the only fix.
- **Do nothing:** acceptable for rc.1. The effect is a transient 409 before unload with no state damage. It is still a real wrong operator-visible reason in a narrow window after boot.

**Rerun.** A rerun of `check-multi-tenant-loom` is honest. The identical tree passed on 1acac36e and the failure correlates with a slow runner. Do not describe it as "flaky test with no cause"; the race is real.

## Failure 2: `check-test-budget`

**Gate semantics** (`xtask/test-budgets.toml:1-16`):
- Each binary's time is the sum of its tests' junit `time`, not wall span.
- The default budget is `default_seconds = 30`.
- `total_seconds = 1440`.
- A binary over its budget is a finding unless it has an `[[exception]]` with `binary`, `seconds`, `reason` and `owner`.
- Existing rows include `erasure_million_20_11` at 78 s, with owner `20-11-erasure-inventory-closure`. Its reason says it was calibrated on 62.321 s × 1.25.
- `one_daemon_one_door_16_1` has no row, so it gets the default 30 s.
- A row whose binary is absent from the junit is itself a finding.

**Evidence.** These are Σ per-test seconds from the `workspace-test-suite-junit` artifact of each run, 15 runs in all.

| Run | Sha | `erasure_million_20_11` (budget 78) | `one_daemon_one_door_16_1` (budget 30) | Suite Σ (budget 1440) |
|---|---|---|---|---|
| 43255653207 | 80b5b931 | **85.75** | **30.17** (48 tests) | 1395.9 |
| 43243673212 | 1acac36e | 67.60 | 19.65 | 1136.8 |
| 43236109451 | 582f9509 | 45.27 | 19.88 | 1229.3 |
| 43215484029 | 23b2200b | 42.30 | 19.63 | 996.0 |
| 43211291217 | fe44017a | 41.14 | 18.85 | 1000.6 |
| 43186583280 | 44cf4f99 | 47.27 | 19.91 | not extracted |
| 43175946640 | 637721bf | 48.61 | 18.59 | not extracted |
| 43155033280 | 5fe97eda | 34.82 | 17.93 | not extracted |
| 43153299381 | 257a0fd7 | 59.56 | 19.04 | not extracted |
| 43150757804 | d00802aa | 44.26 | 18.94 | not extracted |
| 43149216081 | 6bb4f339 | 49.42 | 18.38 | not extracted |
| 43143326211 | e1a44cd5 | 49.44 | 19.32 | not extracted |
| 43140995903 | 9996fe09 | 42.81 | 18.10 | not extracted |
| 43133211598 | 456793ca | 44.53 | 19.42 | not extracted |
| 43104682092 | 1fd26dcc | 48.21 | 18.68 | not extracted |

I only pulled suite totals from the `check-test-budget` logs of the first five runs. The test count in `one_daemon_one_door_16_1` is 46 before 637721bf's neighbours and 48 from 43186583280 on. That is +2 tests, which is not enough to explain the jump.

**Reading.**
- `one_daemon_one_door_16_1` sat at 17.9-19.9 s for 14 runs, including 1acac36e (19.65), which has identical code to 80b5b931. It then reads 30.17 s, about +54%. Individual tests run about 1.7x slower in the same run: Mira 0.729 s versus 0.434 s, and the slowest test 1.55 s versus 1.23 s.
- The suite total in this run is 1395.9 s, against 996-1229 s in the nearest four runs. That is +14% to +40%, and just 3% under the 1440 s budget. It is a uniformly slow runner, not one binary.
- `erasure_million_20_11` has a wide natural range of 35-68 s, against a 62.3 s calibration. 85.75 s is the largest I saw, and 78 s is the budget. The previous run had already reached 67.6 s.
- fe44017a and 08608151 are not responsible. 08608151's State.Running readiness change is in `root_shutdown_unload_16_3.rs`, not these two binaries. fe44017a's `SESSION_END_WAIT` is in `spawned_lifecycle.rs`/`spawned_swap_20_9.rs`. Evidence: the one_daemon_one_door_16_1 and erasure sums are flat across 23b2200b, fe44017a, 582f9509 and 1acac36e (18.9-19.9 s), with no step when either commit landed.

**Fix options.**
- **Honest default: rerun `check-test-budget`**, or the whole workflow, since the junit comes from `workspace-test-suite`. Expect a pass on a normal runner, since the budget is judged on junit and not re-executed. Rerunning only the budget job re-judges the same junit artifact. A rerun of `workspace-test-suite` (which passed) is what produces fresh timings.
- **Do not add an exception for `one_daemon_one_door_16_1`.** It has about 1.5x headroom normally (about 19 s against 30 s).
- **If the owner wants an `erasure_million_20_11` change:** the existing row is `xtask/test-budgets.toml:89-93`. Raise `seconds = 78` and amend the reason with the new hosted observation: run 43255653207 at 85.754 s, ×1.25 ≈ 107, so about 108. Keep the owner `20-11-erasure-inventory-closure`. I'd advise against doing that on this single outlier. The two datapoints 67.6 s then 85.75 s are worth a look, because the earlier calibration run of 62.3 s may now be the low end, and a second slow observation would justify it.

[async-result] mkdir -p lg && for r in 43255653207 43243673212 43236109451 43215484029 43211291217 43186583280 43175946640 431550332...

## assistant

→ bash(cd /tmp/lg && gh api repos/lunarpulse/maos/actions/jobs/130568237079/logs --allow-escape-sequences > l130568237079.log;…) ⇒ error · 15 lines — 677:2026-11-11T14:34:32.9698738Z - /home/runner/work/maos/maos/spirits/mira/Cargo.toml

## assistant

The late job results change nothing in the verdicts.

- **Run 43034068630 (c2beedb4, 2026-11-11):** `check-multi-tenant-loom` failed on a different test, `ac6_running_t3_worker_uninstall_proves_live_inventory` (`erasure_live_20_11.rs:190`). It is not the Mira failure.
- **Same run, test budget:** `erasure_live_20_11` took 62.981 s against the 30 s default. That is another binary and an older story, so it doesn't bear on the two overruns here.
- **Run 43143326211 (e1a44cd5):** The jobs API returned a 502, so I never scanned its loom job log. Its nextest junit shows `cold_swap_refuses_mira_before_unload` passing at 0.453 s.
- **Scan coverage:** I checked 13 hosted loom job logs for a Mira failure. They were the 12 runs from 43140995903 to 43243673212 that I fetched, plus this run, and only 43255653207 has one.

Everything else in my earlier report stands.
