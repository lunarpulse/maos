# Epic 22 landing record (stories 22-1..22-6), 2026-11-24

Status: 22-1..22-6 are merged to `main` in **PR #54 as `576bce70`** (2026-11-24), after four hosted CI rounds. 22-7, 22-8, 22-9 are implemented locally on branches and are **not** landed. Epic 22 stays `in-progress`.
Marking: `[UNVERIFIED]` = not confirmable from the files I read; `[INFERENCE]` = my reading. The PR, merge and CI facts come from the orchestrator's brief of 2026-11-24; I ran no `gh` or `git` command against the product repo. Per-story facts (commits, tests, deltas) are from the story records in this directory (`22-N-*.md`, "Dev Agent Record" sections), which state what the story branches measured at commit time on 2026-11-23, not on the merged tree.

## 1. What landed

| Story | Branch commit(s) | Tests added (from the story record) | Kernel delta | kloc (tokei) at commit time |
|---|---|---|---|---|
| 22-1 host config and standing cast | `00696863` (32 files, +2034/-130), `84e1a5e7` | `maos-bin/tests/host_config_22_1.rs` (8 named cases), `region_reconcile_22_1.rs` (4 named cases), plus further files listed in the record | +0 (baseline 28324; kernel-core 22143) | maos-bin 43200, maos-cli 6661, maos-audit 8310, maos-registry 6367, maos-domain 10890, xtask 42680; env contract 156 registered, 0 violations |
| 22-2 service mode and probes | `bc9f2534` (22 files, +654/-1); merged with 22-1 as `b67b544f` | `maos-bin/tests/service_status_22_2.rs` (3), `xtask/tests/service_unit_22_2.rs` (3); four existing `maos-control` tests edited for the new struct field | +0 | maos-bin 43233, maos-cli 6708, xtask 42699, maos-control 1555 |
| 22-3 image, compose, Helm | `aa6ea0bd` (26 files, +991/-36); merged as `2e1e3d02` | `xtask/tests/container_packaging_22_3.rs` (6); `package_workflows_20_2.rs` extended (`ac5` pins both publish gates) | +0 | 0 delta in every crate (non-Rust files) |
| 22-4 directed task ingress | `4061c1d9` (21 files, +4096/-89), `9880226e` (8 files, +105/-2) | `ask_route_22_4.rs` (9), `ask_task_22_4.rs` (7), `task_registry_22_4.rs` (16), `directed_task_22_4.rs` (5 process tests, about 22 s) | +0 (28324 = pinned) | maos-bin 44419 (+1186 against a forecast of +400..760), maos-cli 6881, maos-control 1638, maos-iac 9578 |
| 22-5 agents list and session view | `ddfef360` (17 files, +2398/-25); merged with 22-4 as `a0e538d9` | `session_query_22_5.rs` (9), `agents_session_surface_22_5.rs` (7), `agents_cli_22_5.rs` (8), `agents_session_22_5.rs` (6) | +0 | maos-bin 44531, maos-control 1698 (trimmed from 1770) |
| 22-6 bounded audit store | `b95b8bc6` (32 files, +5287/-290), `3fa0d67f` (14 files, +223/-18) | `audit_rotation_22_6.rs` (15 at the first commit, edited later), `segment_verify_22_6.rs` (3, then a fourth), `host_config_22_1.rs` +2, `maos_uninstall_16_4.rs` case; plants AC1-AC6 proven red | +0 (28324 = pinned) | maos-iac 10,860 against a ceiling of 9,900, so `kloc-check` failed; operator ruled "increase the limit" 2026-11-23: maos-iac 9,900 -> 11,000 (`f9089003`), maos-bin 44,700 -> 45,500 and maos-control 1,700 -> 1,900 (`b7e8a5d5`) |

Kernel total for 22-1..22-6: **+0** (kernel-core stays at 22,143 tokei, above the 22,000 alarm and inside the 23,000 envelope). Closes FR77, FR76, FR78, FR71 (list, session), FR79, NFR-Ops-14 per the sprint rows.

What those story records said was NOT verified at commit time, and what the four hosted rounds in section 2 then exercised: live systemd and rpm legs (22-2), docker/compose/kind/helm/GHCR (22-3), `prepush` after the last test fixes (22-4, 22-6), form-record plants at the hello-shell and Worker sites (22-5). Tests added on the landing branch by the four fix commits are listed in section 2 only where I know them [UNVERIFIED beyond the commit ids].

## 2. The four hosted CI rounds

The mapping of each failure to a round follows the order in the brief [INFERENCE: the brief lists the failures and the four fix commits and run ids in order but does not label which failure each commit fixes; confirm against the commits]. "Evidence run" is the hosted run id the brief gives for that round [UNVERIFIED whether it is the failing run or the run that proved the fix; check `gh run view <id>`].

| Round | Failure | Root cause | Fix commit | Evidence run |
|---|---|---|---|---|
| 1 | `check-composition-root-completeness`: 22-4 network-gate compile error | the 22-4 code compiled with the default features but not in the feature combination that leg builds (a gate not behind the feature that owns it) | `9563181e` | 45346200282 |
| 2 | the deb never created the `maos` account | `dh_installsysusers` is not run at debhelper compat 13, so `maos.sysusers` was installed but never applied; the unit's `User=maos` could not start | `93591796` | 45357036009 |
| 3 | a tenant test lost legacy rows | with `MAOS_AUDIT_KEY` set in the CI environment, 22-6 sealed old rows into a segment at the first policy check, so the test's legacy rows left the live log | `a0c34a36` | 45369895537 |
| 4 | three failures: the 22-4 restart test, `witness-deb.sh` agents comparison, and config-files state after `dpkg -r` | (a) the restart test's "slow" task ended in about 1 s because of the 64-recall turn cap, so it was not in flight at restart; (b) 22-5 widened the `agents` columns, so the witness's whole-line comparison broke; (c) the 22-2 maintainer scripts leave config-file state that the witness's post-removal check did not expect | `b90fff5e` | 45378498126 |

Round-4 root causes for (b) and (c) are stated as in the brief; the exact script lines changed are not in the files I read [UNVERIFIED].

## 3. Lessons (apply to 22-7..22-9 and later epics)

1. **Feature-combination builds.** A story that compiles and tests green with the default features can break a leg built with other features (`check-composition-root-completeness`). Put code behind the feature that owns it, and build the feature combinations the hosted legs use before opening the PR.
2. **Hosted-only legs.** Some proofs run only on hosted runners: the deb witness (`packaging/witness-deb.sh`), systemd, rpm, the container legs. A green local `prepush` does not cover them. Treat their first hosted run as part of landing, budget a CI round for each, and keep witness scripts column-agnostic (compare the fields the contract names, not whole lines).
3. **Ambient CI environment.** `MAOS_AUDIT_KEY` is set in CI and changes behaviour (22-6 sealing). Tests that plant legacy rows or read the live log must set or clear the ambient variables they depend on, not assume an empty environment.
4. **System packaging is verified only by hosted runners.** A packaging mechanism that works under one tool version (`dh_installsysusers` is absent at compat 13) was found only by the hosted deb run. Do not mark a packaging story landed on local evidence alone.
5. **A "slow" test fixture must be slow by construction.** The restart test relied on a task that outran the 64-recall turn cap; derive the in-flight state from a gate the test holds, not from elapsed time.

## 4. State of 22-7, 22-8, 22-9 (not landed)

All three are `review` in `sprint-status.yaml`, implemented locally by `claude-sonnet-5-5`, nothing merged.

| Story | Branch | Commits | Open items |
|---|---|---|---|
| 22-7 domain Spirit kit | `e22-7-domain-spirit-kit-2026-11-23` | `2e1807cb`, `d8b247fa` | D-22-7-01..13 implemented at the recommended answers, **awaiting operator confirmation**; the three real agent runs (operator lane), `prepush`, and a delegated run with the shipped caps not done |
| 22-8 always-on scene | `e22-8-always-on-scene-2026-11-23` | `e105e7b6`, `f948d1b8`, on integration branch `e22-int-2026-11-23` (`bc807b3b`) | D-22-8-01..10 implemented at the recommended answers, **awaiting operator confirmation**; the first-30-minutes leg (AC3) is operator lane and not run; it creates the Epic 22 exit `journey_always_on` |
| 22-9 wasm form residuals | `e22-9-wasm-form-residuals-2026-11-23` | `bf664042`, `5eea1702`, `55e54594` | D-22-9-01..13 implemented at the recommended answers, **awaiting operator confirmation**, including **kernel growth +11 tokei (22143 -> 22154)**, also awaiting confirmation; F1 `OutOfFuel` not reproduced; owner rows for D-22-9-02, -12, -13 open |

Required before any of them merges:

- **Merge with `main` at `576bce70`.** These branches were cut from the pre-landing integration tree (`bc807b3b` lineage), not from the landed code, and `main` now carries the four CI fix commits (`9563181e`, `93591796`, `a0c34a36`, `b90fff5e`) plus the 22-1..22-6 ceiling raises. Expect conflicts in `supervision.rs`, `main.rs`, `installed_spirits.rs`, `operator_door.rs`, `witness-deb.sh` and `RELEASE-HOLDS.md` [INFERENCE from the files each story names as touched].
- **Apply the lessons of section 3:** gate new code by features and build the hosted feature combinations; expect hosted-only witness scripts to need a round (22-8 touches the deb/compose path, if any packaging or scene script is added); set or clear ambient env (`MAOS_AUDIT_KEY`) in every test that reads the audit log.
- **Operator confirmation of the D-rows** of all three, and of the 22-9 kernel +11 tokei (a kernel change needs the envelope ruling; kernel-core would be 22,154).

## 5. Claim-boundary line still owed to `RELEASE-HOLDS.md` (product file, not edited here)

`RELEASE-HOLDS.md` is a product file and was not touched. It still needs this one claim-boundary line for 22-6:

> A Host with an audit signing key seals audit rows older than `audit_rotate_days` (default 30) into a signed segment at its first policy check after boot, so legacy history leaves the live log.

Note: the 22-6 record says expiry is off by default with a 90-day floor; that governs deleting sealed segments (`audit_keep_days`), not sealing, and is separate from this line [INFERENCE from the story record's delivered list; the default of 30 is from the brief, not confirmed against `host_config.rs`].

## 6. 2026-11-25 — PR #55 lands 22-7..22-9

[PR #55](https://github.com/lunarpulse/maos/pull/55) (`epic-22-789-landing-2026-11-24`) merged to `main` as `0c1048d42a4e4237ed874d5ec21b7e53cb353d10` on 2026-11-25. This supersedes the landing status in the 2026-11-24 snapshot above: the tracker marks all three stories `done`. Epic 22 remains `in-progress` and its retrospective remains `backlog`; the release-numbering D-row and the I14 owner proposal (22-10) still need operator decisions. The account below is from the orchestrator's 2026-11-25 session.

### Hosted rounds

| Round | Head | Failure or outcome | Root cause | Fix commit |
|---|---|---|---|---|
| 1 | [UNVERIFIED] | Multi-thread runner SIGSEGV under T2 `RLIMIT_AS` | The multi-thread runner crashed under the T2 address-space cap; exact crash mechanism [UNVERIFIED]. | `d9b42530` (guest timers explicitly unsupported, `guest_timers_unsupported`; RELEASE-HOLDS 22-9.h) |
| 2 | Failing head [UNVERIFIED]; `0ee634da` is the previous passing arm head compared below. | `example-spirit-ts-tests` hit the three-minute domain Spirit ask limit; `maos_uninstall_16_4` also failed. | Slow dev-profile Wasmtime/Cranelift execution; separate pre-existing uninstall startup race. | `0ee634da`: `[profile.dev.package.*] opt-level = 3` for 17 Wasmtime/Cranelift crates, RELEASE-HOLDS K6, and wait for the REPL banner in the uninstall test. |
| 3 | `a3bab4b5` | `a_successors_swap_in_console_log_is_journaled_as_a_diagnostic` failed in both `workspace-test-suite` and `check-multi-tenant-loom`. The arm failure in this round is separate (below). | Two readers (stdout and stderr) feed one channel: the stdout reply could be dequeued before stderr the guest had written earlier. | `332c32cf`: runner writes `maos-stage-end` to stderr before each lifecycle reply (`maos-frame-codec` `STAGE_END_SENTINEL` / `split_stage_end`); host drains stderr through the marker within the stage deadline and never journals the marker. Reported 15/15 under 16 busy loops; the red plant failed 5 of 10 tests. Guest output before `Ready` is not covered. |
| Next after round 3 | `09a13235` | The same arm job passed on a new head (`main` merged plus fixes), not a re-run. | The pass does not identify the cause of the earlier arm failure. | None established for the arm failure. |
| Timeout round (number [UNVERIFIED]) | [UNVERIFIED] | `check-reza-production-path` hit its 15-minute job timeout just after printing `passed:true`. | Cold build with the opt-level 3 profile; cache not saved on failure. | Job timeout raised to 30 minutes; commit [UNVERIFIED]. |

PR #56 (decision 11, WP-23) merged first as `3ef5e913`: `kloc.toml` lost 53 non-kernel rows, the kernel alarm/row became 23,000/24,000, and `xtask bless` was applied. `a3bab4b5` was the merge into the PR #55 branch.

### Unexplained hosted observations

**Ubuntu 24.04 arm T2 startup/idle failures — not fixed.** In [run 45460459761](https://github.com/lunarpulse/maos/actions/runs/45460459761) at `a3bab4b5`, `wasm-host-tests (ubuntu-24.04-arm)` failed two `spawned_scope_17_3c` tests; x86 24.04/26.04 and arm 26.04 passed. Compared with the previous passing `0ee634da` round:

| Test | Previous | Failing arm job |
|---|---:|---:|
| `admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode` | 14.0 s | 28.6 s |
| `memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal` | 1.8 s | 19.5 s |
| `resource_downgrade_append_panic_follows_live_child_observer_installation` | 1.8 s | 20.8 s |
| `wasm_delivery_is_refused_when_its_issuance_window_is_exhausted` | 2.0 s | 22.4 s |
| `resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart` | 3.1 s | 30.6 s, `Deadline("startup")` |
| `repeated_mailbox_exports_survive_idle_without_an_active_task_or_stall` | 12.8 s | 11.1 s, `Elapsed(())` |

Local runs with the hosted CI environment, including `MAOS_17_2_CGROUP_MODE=undelegated`, passed 24/24 three times at 12.7 s. The same hosted job passed on `09a13235`, which does not establish cause or a fix. [INFERENCE] arm 24.04 runner noise is possible; instrument runner startup phases if it recurs.

**S5 unload-panic teardown stall — test hang mitigated, underlying stall unexplained.** PR #58's `epic-17-exit (ubuntu-24.04)` (reported run `45447011202`, [UNVERIFIED]) failed `worker_terminal_facts_17_7::unload_scenes::s5_on_unload_panic_before_stop_keeps_planned_container_ownership`: the 30 s join returned `Elapsed`, then the process hung ~17+ minutes until the job timeout. `#[tokio::test]` runtime drop waits on `spawn_blocking` without a bound. Merged PR #60 (`cab31015`) made the S5 scenes plain `#[test]` with a 240 s hard bound and `shutdown_timeout(5 s)`, and added `stall_diagnostics` (thread wchans, pipe holders, `ps --forest`, CID inspect). Why `run_task` did not return in 30 s remains unknown. [INFERENCE] A descendant of the killed podman client may have held a child pipe open; `pump_to_journal` waits for both pipes to reach EOF (`runtime.rs:1172-1234`). The local host cannot run rootless podman. An earlier PR #55 `epic-17-exit (ubuntu-26.04)` job ran >67 min before the next head replaced it; no shared cause is established.

### Other repair and hosted lessons

- **Replay witness:** PR #59's hosted round exposed `replay_determinism_two_process_byte_identical` (`crates/maos-audit/tests/replay_schema_test.rs`). The child was a no-op unless `MAOS_REPLAY_DB` was set, and the parent never set it. Comparing libtest stdout also compared `finished in 0.0Xs`; separately, `query_with_redaction` rejects a log with a `-wal` file. Merged PR #61 fixed the test with two red plants. Compare replay bytes, not the harness output, and prove the child actually ran the query.
- **Runner contention:** The repo has 20 runner slots. Several concurrent PR rounds plus post-merge `discipline` runs on `main` (~100+ jobs each) compete for them; a round taking ~1 h alone took 2–3 h under contention. The orchestrator cancelled the redundant docs-only PR #57 post-merge run (`45472151062`, [UNVERIFIED]) and the stale PR #58 run (`45447011202`, [UNVERIFIED]). Run one large PR at a time and stagger pushes. Whether to add `paths-ignore` for docs-only pushes to `main` is still open.
- **Watchers:** Continue to require **`aggregate` AND `release-ready`**; `aggregate` appears late in the list. Watchers must outlive a full round (the first expired after ~2 h). At session close PR #58 (`container.yml`, GHCR-only; head `45e01027`) was open, waiting for a main merge and a new round; PR #59 (23-0, head `8baeb057`) was in a new round.

### Evidence still missing

[UNVERIFIED] The PR #55 page and failing arm run are the evidence references supplied for this landing; other reported run IDs and per-job receipts were not independently verified. The first two failing heads and timeout-fix SHA were not supplied. No new evidence was supplied for 22-7's three real agent runs, local `prepush`, or delegated run with shipped caps; 22-8 AC3's operator-lane first-30-minutes leg; or 22-9's F1 `OutOfFuel` reproduction. The 22-9 D-22-9-02/12/13 owner rows remain open. Neither a subsequent green arm job nor S5's test-harness bounds establish the cause of the respective stall.

## 7. Operator rulings 2026-11-26

- **Epic 22 release:** v1.1.0 (candidate ruled 2026-11-26; NO tag without an explicit go).
- **Manifest schema:** the operator ratified `22-9-manifest-schema-9` on 2026-11-26. The registry entry (`xtask/abi-ratifications.toml:354`) was still `proposed` at ruling time; the 21-7 F4 admission sites still lack removal-sensitive proof.
