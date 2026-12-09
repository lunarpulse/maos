---
title: Worker workspace size cap
type: feature
ticket: '4'
created: '2026-11-30'
status: done
baseline_revision: '040b47ef5f84838d26462caa431e83a2d2f88835'
route: full
route_source: auto
risk: medium # raised from imported low: a wrong quota or backing mount can lose retained output or starve the audit store
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: ['{project-root}/RELEASE-HOLDS.md']
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

26.4 / epic R4. Row 20 requires: “A per-workspace size cap (filesystem project quota, or a size-capped mount with copy-out) enforced at the T3 Worker spawn, with a committed proven-red vector showing a Worker that writes past the cap cannot exhaust the host filesystem.” `RELEASE-HOLDS.md:100` (archived `:94` → leaf `:98` → current `:100`). The default workspace shares a filesystem with the Transparency Log. Relocation and the post-run 1 GiB warning are not controls.

## Boundaries & Constraints

`epic-26-worker-fleet-w11.md:24-37,49-52`: this refinement is the preflight instead of the E25 retrospective for the pulled-forward bundled release; no E25 waiver for 26.1/26.3. Separate operator plan approval before implementation. Row 20's original hold text stays authoritative; D-26.4-01 and D-26.4-02 stay open operator decisions. Preserve the existing T3 launch contract, effect evidence and retained output; no new gate, privilege grant or kernel grant. A per-run cap does **not** bound the sum of retained workspaces, reserve audit capacity on an already-full disk, or authorize eviction. Keep that residual in the hold disclosure.

## I/O & Edge-Case Matrix

| State | Required result |
|---|---|
| Fresh workspace, verified cap, under-budget write | Worker runs; retained file, path, effect counts and verdict agree. |
| Write crosses budget | Storage refuses further allocation in that workspace; already-written data stays accounted for. Do not infer completion from quota refusal. |
| Missing backend, invalid limit, insufficient headroom or failed setup | Refuse before bridge launch; name the failing prerequisite, clean unused allocation. No uncapped fallback. |
| Exit, cancellation or failed retention | Release transient resources after custody ends; never report a missing/partial copy as successfully retained. Preserve/report residue. |

</frozen-after-approval>

## Code Map

Observed at baseline (paths below relative to `crates/`):

- `maos-bin/src/main.rs:5978,6708` and `maos-bin/src/delegation.rs:940` call the manifest runner. `maos-bin/src/worker_workspace.rs:20-26,41-125,127-159`: configured absolute root or home default; private owned 0700 root, fresh 0755 child, empty-only failure cleanup and stderr warning.
- `maos-bin/src/worker_spawn.rs:1173-1196,1230-1252`: create/snapshot before `T3Launch.workspace` and `spawn_and_bridge`. `maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs:688-704` forwards the path; `maos-kernel-core/src/security/sandbox/t3/argv.rs:76-91,102-105` binds it `rw,U` as cwd, not a capped mount.
- `maos-bin/src/worker_spawn.rs:1340-1349,1424-1433,1479-1488`: diff and journal the retained host directory **in place**; no copy-out today. `maos-bin/src/purge.rs:73-102,1561-1566,1588-1677`: both roots enumerated; selective deletion then user-namespace fallback or reported subuid residue, respecting protected paths and device boundaries.

## Open Questions

| Operator decision | Options and recommendation (not rulings) |
|---|---|
| D-26.4-01 — supported substrate | **A:** operator-provisioned project-quota filesystem with a host facility assigning, enforcing and reading back a distinct inherited hard limit per run. **B:** individually size-capped host mount visible to the rootless runtime, with bounded copy-out before teardown. Recommend A if provisionable: existing bind survives `:U` and no second copy is needed. Ordinary rootless Podman cannot be presumed to administer host quotas or create host-visible mounts. B requires evidence of mount visibility, mapped-UID read access and lifecycle cleanup. Neither backend is established by the repo. |

## Tasks & Acceptance

- [ ] `crates/maos-bin/src/worker_workspace.rs`, `crates/maos-bin/src/worker_spawn.rs`: enforce and verify the selected backend before payload access, including on relocated roots. Pre-admission headroom is a **sampled refusal check only** (refuse when free space is unsafe at that instant), not aggregate accounting: concurrent runs may each pass it, so the per-run hard limit is the control. D-26.4-01 B only: replace in-place retention (`crates/maos-bin/src/worker_spawn.rs:1340-1349`) with bounded copy-out (staging plus retained bytes; no link following, no mount crossing). A: retained output stays in place under the quota.
- [x] `crates/maos-bin/src/purge.rs`: keep both roots enumerated (`:73-102`) and preserve removal for legacy Workspaces; empty retained quota slot contents without deleting operator state.
- [x] `crates/maos-bin/tests/worker_workspace_19_3.rs`: add the AC1 witness beside the existing retention proof.
- [x] **Local AC1 (row 20) witness:** The disposable T3 fixture limits the one write to one quota plus one allocation block. The same signed image succeeds on an uncapped reference directory and receives an in-scope refusal on XFS, while a fresh `worker.completion-verdict` is committed in the same-filesystem audit DB. No global disk fill, provider call, or application bypass.
- [ ] Cover the other matrix rows, including no payload invocation on unsupported hosts. Record the exercised filesystem/runtime and limits in row 20; a skipped substrate is not evidence. Independent review before closure.

## Verification

Future, on a provisioned host only (`tests/harness/t3_substrate.rs:9-39`). Existing control: `cargo test -p maos-bin --test worker_workspace_19_3 t3_runs::claude_that_writes_into_its_workspace_completes -- --exact` (retention and TL read-back at `crates/maos-bin/tests/worker_workspace_19_3.rs:697-728,765-791`). Proposed AC1 in that target: `cargo test -p maos-bin --test worker_workspace_19_3 t3_runs::workspace_hard_limit_preserves_audit -- --exact`; require one executed witness. Original epic exit remains `cargo test -p maos-journey-test --test journey_fleet`; target absent at baseline, creation and integrated exit belong to 26.1, not this proof.

Local verification: build `cargo test --locked --offline -p maos-bin --test worker_workspace_19_3 --no-run` and run that executable in the isolated signed-OCI T3 guest. **23 passed, 0 skipped.** One 1,052,672-byte request returned XFS `ENOSPC` with unscoped headroom. File size, allocated blocks and charged workspace use each measured 1,048,576 bytes; the uncapped reference accepted all 1,052,672. The audit DB confirmed `not_completed:turn_failed`, including the retained partial effect; another slot succeeded independently. The same target verifies no bridge for missing, unverified, or mismatched quota admission.

`purge_residue_20_10`: **16 passed**. An isolated XFS smoke verified purge removed retained quota and legacy output but kept the root-owned inventory and the slot's project ID on disk. The smoke command exited nonzero because the credential backends were unavailable; that is not a green result for purge as a whole. `check-env-contract`: **PASS** (166 variables).

CI-equivalent guest verification: the shared action's provisioner was executed on a new guest-local loop image and `verify` read back the final pools. On that layout: `worker_workspace_19_3` **23/23**, `smoke_cli_wrapper_8_12` rootless canary **1/1**, `worker_terminal_facts_17_7` S5 isolation **2/2**; all ran on the signed image. `cargo check --locked --offline` passed for the touched maos-bin test targets, journey_j1 and xtask. The composite's YAML and both embedded shell steps parsed; the delegated environment check forwarded only fixture paths. No hosted workflow was executed.

Fanout custody check (10-second fixture, eight concurrent Workers): **10/10** distinct container launches and exits, no drops, with only eight retained-workspace slots available. The exact empty, finished fixture workspace was released on each success; product retention is unchanged. The five-worker setting admitted 8/10 in the local QEMU TCG guest; the eight-worker run also exceeded the advisory P99 budget. Neither run is a hosted or soak performance claim.

Forecast by reading the workspace preparation, bridge and purge seams above: kernel Δ 0 LOC / 0 kLOC; all proposed enforcement is host-side before the existing bind. No surface change or kernel grant assumed.

### Verification record (2026-12-06)

After the review fixes, orchestrator-observed in the local verification run (hosted CI not run): `cargo test -p maos-bin --lib worker_workspace` passed; `--lib delegation` passed 14; `--test worker_workspace_19_3` passed 23, with seven quota tests skipping without the XFS substrate; `maos-iac approval_log_is_distinct_table` and the ticket tree check passed. The skipped tests are not sampler evidence. Fixes include the restored eleven-name closed table list, allocated-block sampling in `PeakSampler`, the E2 byte-arm assertion, the `parse_lsattr` vector and the E6 non-enforcing-directory fallback.

E1, E2a, E2b, E3, E4, E5, E6, E7 and E9 each went red on its intended test in the plant table below: nine plants, run in place one at a time, each 3–6 seconds wall-clock with lib-only relink. Hashed restoration verified byte-identical. D-26.4-03 option B is **RULED**, subject to the four conditions in section 7: conditions (1) and (2) are satisfied; conditions (3) and (4), concerning E8, remain open. E8 and the peak measurement are **[blocked: needs substrate]**: orchestrator-observed on 2026-12-06, this host has no XFS project-quota mount and no writable cgroup, so neither can run locally. Story 26.4 remains `in-review`, not done.

## Implementation Notes

**Closure (2026-12-10):** Epic 26 stories 26.1-26.4 are done by operator standing delegation after a lenient subagent risk check (26.1 DONE-WITH-RISK, 26.2 DONE-WITH-RISK, 26.3 initially NOT-OK on two points then fixed/recorded: unlisted provider routes now write a typed `route_unmetered` unknown row; crash-before-observer-finish accepted as residual with revisit trigger write-ahead attempt journal story; 26.4 DONE-WITH-RISK), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward. Live Worker overlap (26.1), crash cuts (26.2), egress live legs (26.3) and quota witnesses (26.4) were NOT demonstrated: this host has no signed-T3/XFS substrate and they skip; RELEASE-HOLDS rows 10 (26.2) and 20 (26.4) stay OPEN. The epic hermetic exit `cargo test -p maos-journey-test --test journey_fleet` passes with live legs skipping (hermetic witnesses green). Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

Integrated verification is recorded in the [Epic 26 retrospective](../epic-26-worker-fleet-w11-retrospective.md#epic-summary-and-evidence-inventory).

## Plan Change Log

- 2026-11-30: operator approved local development. Use the recommended D-26.4-02 A: require an explicit positive per-run limit rather than ship an unmeasured default. Base `040b47ef5f84838d26462caa431e83a2d2f88835`; branch `e26-4-worker-workspace-cap-2026-11-30`.
- Blocked before source edits: the pinned BMad renderer could not obtain `jinja2>=3.1` under `UV_OFFLINE=1`. Separately, D-26.4-01 needs an authorized host facility and its allocation/read-back interface. The observed workspace and build mounts are Btrfs; no XFS/ext4 mount or configured per-run quota allocator was identified. Podman and the existing T3 image harness do not provide that quota contract.
- Prefer a verified project-quota facility as drafted. Supply its location/interface and the intended per-run budget for the witness, or identify an already authorized capped-mount and copy-out facility. Do not take a privilege grant, change kernel code, or disable existing Worker launches on the strength of this preflight. No quota enforcement, bounded refusal or audit-liveness witness has been run.
- Offline BMad rendering now succeeds; only the enforcement substrate and D-26.4-01 remain open. The persistent mounts are Btrfs, `/tmp` is overlay, and `/dev/shm` is shared. No FUSE or loop-control device is present; an unprivileged user/mount-namespace probe returned `EPERM`. The existing T3 fixture verifies the OCI image, not a filesystem limit. No new privilege was requested.
- **Proposed D-26.4-01 A: pre-provisioned XFS project-quota slots on an isolated, authorized T3 runner.** The operator provisions a disposable filesystem with project quota enforcement enabled, two or more lockable slots in a trusted parent, unique nonzero project IDs, inherited project flags, hard byte **and inode** limits with no soft limits, and a read-only inventory of slot identities and limits. MAOS gets ordinary access to the directories, not mount privileges, quota administration, or a privileged helper. The audit DB is outside the projects on the same disposable filesystem.
- **Read-back before launch.** Require the runner's quota inventory, XFS project accounting and enforcement (`Q_XGETQSTATV` for `PRJQUOTA`), exact inherited project identity on both slot and fresh child, and project-scoped block and inode limits from `fstatvfs` that match inventory and are strictly below unscoped filesystem totals. The [Linux quota permission check](https://github.com/torvalds/linux/blob/master/fs/quota/quota.c) permits status reads without granting project quota administration; [XFS scoped stats](https://github.com/torvalds/linux/blob/master/fs/xfs/xfs_qm_bhv.c) report the lower filesystem/project totals and prefer soft limits when nonzero. Confirm kernel, seccomp, `:U` ownership handling, and actual mount binding on the fixture before selecting this interface. Reject anything unverified. Exclusive slot reservation must survive a crash via retained occupancy; don't recycle a slot until purge verifies the original directory is empty. Count baseline directory metadata and cap inode consumption as well as payload bytes.
- **Witness.** In the private fixture only, provision a 1 MiB project limit and 4 KiB blocks. Make one bounded 1 MiB + 4 KiB write request, sync it, record refusal and allocated blocks, and read a newly committed `worker.completion-verdict` from the audit DB. Use the same bounded write on an uncapped reference directory in that fixture, not an enforcement bypass in MAOS. Verify a second slot is independently bounded, and that a missing/occupied/mismatched slot refuses before Worker launch. The limit is per workspace; disclose the aggregate pool/retention budget separately.
- **To proceed:** provide the isolated T3 runner, quota root and operator-owned inventory (slot count, project IDs, byte/inode limits); confirm that D-26.4-01 A supersedes warn-only ruling `r19_3_disk` for this backend. No quota implementation or runtime witness is claimed. Neither a shared tmpfs, a post-run sample, nor an OCI overlay quota caps the bound workspace.
- Operator approved D-26.4-01 A and requested an isolated T3 runner. Use XFS project-quota slots; this supersedes the warn-only workspace ruling for T3. Keep the explicit positive per-run limit ruling. Do not grant additional privileges to the MAOS daemon or change kernel grants.
- 2026-12-10 (reconciliation with the Epic 24/25 line): the standing "as recommended" ruling re-states D-26.4-01 A (project-quota backend, refuse spawn if the facility is absent or unverifiable) and D-26.4-02 A (explicit positive operator limit, no default); both agree with the 2026-11-30 approvals above, so no ruling is changed. The frozen Boundaries text still lists D-26.4-01 and D-26.4-02 as open; that wording predates the approvals and the approvals govern. Cites re-measured against the integrated tree: live `RELEASE-HOLDS.md` row 20 `:100`, delegation row 10 `:90`. Kernel (integrated, `kloc-check`): 22,919 tokei, 81 below the 23,000 alarm; this story forecasts and measures +0 and the merge adds no kernel change.
- Isolated substrate commissioned without host privilege: local QEMU TCG, Debian 13 Linux 6.12.118, rootless Podman 5.4.2/cgroup v2, Ed25519-verified OCI pin, XFS `prjquota` on the guest-only disk. Provisioned eight slots (project IDs 1001–1008), each with a 1 MiB block hard limit and 64-inode hard limit. Read-back confirmed the uncapped root and a 256 × 4 KiB scoped slot. Branch implementation and Worker witness are separate from this provisioning evidence.
- The eight slots cap charged workspace data at 8 MiB and 512 project inodes in aggregate on this test pool. Retained workspaces use slots until explicit purge. The global headroom check is sampled, not a storage reservation.
- The runtime deliberately receives no privilege for per-project administration. Guest-root commissioning checks actual hard limits and zero soft limits before publishing the read-only inventory; running `XFS_GETQUOTA` as the test daemon returned `EPERM`. The launch cross-check requires enforced XFS project scope and inherited limits. Operators must not change active pools' hard/soft limits independent of the inventory; take the pool out of service and recommission after changes.
- CI fixture setup now commissions a new per-job XFS image via the signed-T3 composite action. It verifies the separate hard and soft limits before exposing pool paths. A fixture home claims one pool by atomic reservation, passed explicitly to its Workers and same-home cleanup. The delegated runner forwards the two fixture paths without enabling a shared product root. The isolated VM commissioned 128 ordinary eight-slot pools and one 64-slot load-test pool; all 1,088 project records were re-verified with the test user's filesystem access.
- Commissioning authority is the approved option below, not per-spawn quota administration. The non-privileged daemon cannot read hard limits directly; `statvfs` alone cannot independently distinguish hard and soft limits.
- **Operator decision — option 1 approved:** At commissioning, the operator independently verifies XFS byte and inode hard limits and confirms both soft limits are zero before publishing the root-owned inventory. No live quota changes are permitted while the pool is in service. To change them, take the pool out of service, drain Workers, make the changes, re-verify the limits, and republish the inventory before reopening. This grants the daemon no quota privilege or live read-only authority and permits no uncapped fallback.
- 2026-12-09 (review round 1, different-family review REJECTED): eight blocking findings fixed in code, provisioner and action (see "Review round 1" below); `status` stays `in-review`. Residuals recorded, not fixed.
- 2026-12-09 (review round 2, delta review): seven findings fixed (see "Review round 2" below); `status` stays `in-review`. Residuals recorded, not fixed.

## Review Triage Log

- Follow-up fixed three review findings: an outer purge must preserve a nested quota root; a privileged fixture provisioner must reject an untrusted runner-temp ancestor before creating job files; and the substrate-refusal witness must use a mount without enforced project quota, not simply a different device.
- Resume review, fixed in `bdb2e174558513bdd4dcde8cc9151eb5f787b8ce`: an unsuccessful fresh-child rollback reports the path and cleanup error alongside the original validation error. The bounded reference selects the default from the same kind of verified image lock snapshot as the Worker, with no parse-only second read.

Local verification of the repair: `purge_residue_20_10` passed **19/19**, and all **3** ownership-sensitive quota purge cases passed in the isolated guest. The corrected provisioner commissioned **1,088** XFS project IDs with separate hard byte/inode limits and both soft limits zero. Artifacts: a private local evidence bundle (not part of the repository).

## Auto Run Result

**Status:** In review. Signed workspace target **23/23** without skips; the exact quota/refusal witness passed again after the final test-mount correction. Purge passed **19/19**, plus **3/3** ownership-sensitive cases inside the guest. Final commissioning attested 1,088 projects at 1 MiB and 64 inodes hard, both soft limits zero.

Combined with 26.2 on `e26-2-4-signed-integration`: signed workspace **23/23**, rootless canary **1/1**, lifecycle isolation **2/2**, purge **19/19** plus **3/3** guest ownership checks, and live uninstall **1/1**. An unlisted quota slot produces a signed coverage gap, not a false empty attestation; retained data is untouched. Logs and recovery bundle: a private local evidence bundle (not part of the repository).

On `bdb2e174558513bdd4dcde8cc9151eb5f787b8ce`, rollback regressions passed 2/2 and the exact signed-T3 quota witness passed 1/1 without skips. The reference accepted 1,052,672 bytes; the capped Worker accepted and retained 1,048,576 with `ENOSPC` and the same-filesystem audit verdict remained readable. See `resume-quota-unit.log` and `resume-quota-signed.log` in the persistent combined archive. Post-run allocation is not a measured peak or formal committed planted-red proof.

**Landing gate:** Hosted signed-T3 matrix and committed proven-red evidence under the release proof contract. Hold 20 remains open; a per-run cap is not a global retention budget.

## Peak Measurement, Planted-Red Equivalent And Pre-Push Handoff (2026-12-06)

Status unchanged: `in-review`. Hold 20 stays open. Sections 1–6 describe the measurement and proposed vectors; the verification record and section 7 record the subsequent observed plants. No host was filled, no enforcement was disabled, no mount or quota was administered.

### 1. Peak measurement (implemented, not run)

What is measured, and what is not claimed. The earlier evidence is the post-run allocation only. `crates/maos-bin/tests/worker_workspace_19_3.rs`, `t3_runs::workspace_hard_limit_preserves_audit` starts `PeakSampler` before the one `run_live` and joins it after: a bounded background thread (stop flag raised when the run returns; `Drop` raises it too) that, every 5 ms and once more after the stop flag, reads for every workspace under `<pool>/slots/*/` (a) the project-scoped `statvfs` total and used (a **scope** check: `used <= total` holds by arithmetic, so it says nothing about allocation) and (b) the sum of `st_blocks * 512` over the workspace's non-directory entries, **which the quota does not clip**. No real exhaustion is possible: the only write is the existing bounded 1 MiB + 4 KiB request.

It asserts, in the same run as the existing assertions: at least one workspace sample was taken while the Worker could still write (`samples_before_stop > 0`) and exactly this run's one workspace was seen; every sample was project-scoped (`total_min == total_max == 1 MiB`); the allocation high-water is `<= 1 MiB` and `>=` the final allocation. It prints `26.4 peak: samples=… before_stop=… workspaces=… file_blocks_peak=… scoped_used_peak=… final_allocated=… limit=… request=…`. It runs only under the quota fixture (see the receipt rule in section 7: a host without the substrate prints `SKIP:` and passes without running it).

Limits: a **sampled lower bound** (5 ms period; a shorter transient is not observable); `[UNVERIFIED]` whether XFS `st_blocks` counts delayed-allocation blocks of a write still in flight, so the high-water may equal the post-flush allocation; no monotonicity is asserted (delayed-allocation reservations may be released after a refused write, `[INFERENCE]`). The assertion can fail for a named bug: a workspace not under the project limit accepts the whole request, so the allocation high-water reaches 1,052,672 > `LIMIT` (and `total` equals the filesystem's). It has never run; the earlier "Gap closed" claim is withdrawn: the sampler is a measurement that can fail, not yet a measured peak.

### 2. Planted-red: what row 20 and the plan formally require

Row 20 / plan Intent: "a committed proven-red vector showing a Worker that writes past the cap cannot exhaust the host filesystem". The plan's Auto Run Result keeps the formal requirement open pending committed proven-red evidence under the release proof contract. `docs/testing/proof-contract.md` specifies one plant per AC and one image; for this uncommitted candidate, restore from the saved byte-identical copy and touch.

Why the concern about a shared host is narrower than it looks: the witness never issues an unbounded write. Its only write is the 1,052,672-byte request, and the uncapped reference in the same run already shows an uncapped directory accepting all of it. Disabling enforcement therefore cannot exhaust anything *for this witness*; what is unsafe on a shared host is only running a plant where the pool shares the operator's filesystem or where a different (unbounded) Worker is used. Both stay excluded.

### 3. The vectors

**In-process (observed).** `crates/maos-bin/src/worker_workspace/quota.rs`, `mod decision_tests`: pure text and a throwaway `0700` temp dir, no mount, no quota call, no write past any limit. They mutate the *decision*, not the host.

| Id | Mutation (in place, one line) | Test that must go red |
|---|---|---|
| E1 | `scope_mismatch` returns `None` unconditionally (an unscoped directory is accepted as the cap) | `an_unscoped_or_mismatched_directory_is_never_accepted_as_the_cap` |
| E2 | `scope_mismatch`: delete either arm of `scoped.0 >= root.0 \|\| scoped.1 >= root.1` (the byte arm needs the `(gib, 64)` assertion added 2026-12-06) | same test |
| E3 | `mount_enforces_project_quota`: accept `pqnoenforce`, a non-XFS type, or the shallowest mount | `only_an_enforcing_xfs_project_quota_mount_is_accepted` |
| E4 | `parse_limit`: default an unset limit, accept `0`, signs, suffixes or overflow | `the_limit_is_explicit_decimal_and_positive_with_no_default` |
| E5 | `parse_inventory`: skip the duplicate, zero-value, trailing-field or empty checks | `a_malformed_or_ambiguous_inventory_is_refused_not_skipped` |
| E6 | delete the `mount_enforces_project_quota` call in `create_capped_in` | `a_root_on_a_mount_that_cannot_enforce_is_refused_before_anything_is_created` (panics rather than passing if neither the temp dir nor `/dev/shm` is on a non-enforcing mount) |
| E7 | create a missing root instead of refusing | `a_missing_root_is_refused_and_not_created` |

Not covered in-process, stated so it is not counted: see the extended list in section 7 (headroom floor, limit-to-slot match, inventory owner/mode, slot occupancy, the `lsattr` subprocess).

**Bounded guest plant (ruled, not run) — E8.** On the isolated QEMU guest only (its disk is disposable, the request is bounded, so the plant cannot exhaust anything):

1. Fixture: commission one pool with the project-ID/inherit step omitted for its slots (the step is part of "Provision per-job XFS project-quota pools", `.github/actions/provision-t3-test-substrate/action.yml`), inventory still publishing 1 MiB / 64 inodes.
2. Source, in place: make `verify_project` and `verify_scope` in `crates/maos-bin/src/worker_workspace/quota.rs` return `Ok(())` as their first statement. Admission then accepts an uncapped slot, the intended failure of a disabled enforcement. Restore from the saved byte-identical copy and touch.
3. Run once: `cargo test --locked --offline -p maos-bin --test worker_workspace_19_3 t3_runs::workspace_hard_limit_preserves_audit -- --exact --nocapture` in the guest.
4. Expected first red `[INFERENCE]`: `assert_eq!(scoped_total, LIMIT, …)` ("statvfs of the workspace is the project limit", an unprojected slot reports the filesystem's totals), reached after the `26.4 witness:` line showing `accepted=1052672`. The allocation high-water assertion is unreachable after that panic.

### 4. Operator decision D-26.4-03 — what satisfies row 20's "committed proven-red vector"?

| Option | What it proves | What it does not | Cost / risk |
|---|---|---|---|
| **A.** In-process E1–E7 (and E9) only | The admission decisions fail closed when mutated, once each plant is observed red | That a real write past a real cap is refused; no run where enforcement is absent. **It does not by itself deserve the label "named equivalent"** | None on any host; weakest |
| **B.** A plus the bounded guest plant E8, recorded as `26.4-EQ-1` + `26.4-EQ-2` (with the four conditions in section 7) | Additionally: the signed witness itself goes red when the workspace is uncapped, with the bounded request fully accepted | The hosted image (the contract names one image; XFS quota is image-specific, so the guest is the available one); not a Worker "exhausting the host" because the request is deliberately bounded | One guest start, one rebuild with two source mutations and a fixture change (a named exception to one plant per AC), one restore; no host risk (disposable disk, bounded request) |
| **C.** Formal literal: the plant on the hosted signed-T3 matrix at landing | The contract's own image and a committed record | Nothing extra; blocked until a push and hosted dispatch are authorised | Needs a pushed plant commit and a hosted run, neither authorised now |

Comparison to the formal text: none of A or B shows an *unbounded* Worker failing to exhaust a filesystem; that sentence is shown by the kernel quota (positive witness: 1,048,576 accepted of 1,052,672 with `ENOSPC`, audit verdict readable) together with the uncapped reference (all accepted). B supplies the missing "red" half on the real substrate with a bounded write; A supplies it only for the decision layer. **RULED 2026-12-06: B**, subject to all four conditions in section 7. The formal requirement remains open until the outstanding conditions are met. Hosted landing work is not permission to dispatch now.

### 5. Pre-push handoff (verbatim-runnable on a writable-delegation runner)

Identical to the handoff in `story-crash-safe-delegation-reconciliation-plan.md`, section "Planted-Red Vectors And Pre-Push Handoff"; copied here so this plan stands alone.

Failing list from the recorded `prepush` receipt (exit 1, 965 s, tree `04998a71`; the only red leg is `scoped-nextest`):

| # | Test | Why it failed | Substrate it needs |
|---|---|---|---|
| 1–7 | `maos-bin` `spawned_scope_17_3c`: `admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode`, `fast_t2_crash_then_restart_orders_one_downgrade_after_crash`, `memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal`, `resource_downgrade_append_panic_follows_live_child_observer_installation`, `resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart`, `resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row`, `resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row` | `MAOS_17_2_CGROUP_MODE` unset (`cgroup_test_mode()` panics) | an explicit mode; `delegated` for the delegated branch |
| 8 | `maos-bin` `wasm_skill_authoring_20_8` `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper` | `declared CPU or PID cap requires a writable delegated cgroup` | writable delegated cgroup v2 with `cpu memory pids` |

So "eight cgroup-substrate failures" is seven declaration failures plus one delegation failure. Recorded: an `undelegated` declaration passed 1–7 (7/7); that proves only the undelegated branches.

**Repaired approval-log assertion (reversed 2026-12-06):** `crates/maos-iac/tests/support/transparency_log_unit.rs`, `approval_log_is_distinct_table`: the earlier `count == 2` replacement was withdrawn (it could not fail independently and removed the only closed-schema tripwire). The closed list is restored with an eleventh name, `transparency_log_delegation_recovery` (Story 26.2: routing identities only, outside the audit segment machinery by design, nothing deletes from it; confirmed by reading `transparency_log.rs`). The earlier reason "a closed list cannot survive additive schema work" was wrong: the list was edited for 9.3b, 17-8 and 22-6. In the working tree, **not in `04998a71`**. The repaired assertion passed in the local verification run.

**Runner prerequisites:** (1) systemd PID 1 and a non-root user with `sudo` for `systemd-run` (transient unit with `Delegate=yes`, run as that user); (2) cgroup v2 at `/sys/fs/cgroup`, unit cgroup exactly `/system.slice/<unit>.service`, `cgroup.type` `domain`, controllers `cpu memory pids`; (3) the unit user may create the `daemon` leaf and write `+cpu +memory +pids` to `cgroup.subtree_control`; (4) the final-tree checkout with the pinned toolchain, `cargo-nextest` and the tools `prepush`'s triggered legs need; (5) `env -u CI -u GITHUB_ACTIONS`. The agent container fails all of 1–3 (read-only cgroup mount, no systemd manager).

Commands, from the repository root (`[INFERENCE]`: composed from the harness's argument parser; not executed here):

```
# 1. Focused: the eight failing tests in delegated mode.
env -u CI -u GITHUB_ACTIONS python3 scripts/run_cgroup_ceiling_17_2.py run \
  --mode delegated --unit maos-17-2-e26-focused --timeout 3600 -- \
  cargo nextest run --locked -p maos-bin --test spawned_scope_17_3c \
  --test wasm_skill_authoring_20_8 --no-fail-fast

# 2. The gate.
env -u CI -u GITHUB_ACTIONS python3 scripts/run_cgroup_ceiling_17_2.py run \
  --mode delegated --unit maos-17-2-e26-prepush --timeout 5400 -- \
  cargo run --locked -p xtask -- prepush
```

Accept only on a `CGROUP-17-2 delegated membership=… controllers=cpu,memory,pids` line, all eight names `ok` without `SKIP`, and `prepush` exit 0; record exit and wall-clock here. An undelegated pass is not delegated proof.

The `worker_workspace` library tests passed locally; the signed-T3 quota-fixture peak measurement still requires execution with `--nocapture` and the `26.4 peak:` receipt.

### 6. Not closed by this pass

E8 and the peak measurement [blocked: needs substrate]; the "Cover the other matrix rows" task; independent review; the hosted signed-T3 matrix on the final tree; `prepush` exit 0; Hold 20. D-26.4-03 is ruled, but its outstanding conditions are not yet met.

### 7. Review closure and plant status (2026-12-06, after the independent review)

**State.** The orchestrator reports `--lib worker_workspace` passing, `--lib delegation` passing 14 and `--test worker_workspace_19_3` passing 23 locally. Seven quota tests, including the witness, return before their body without the substrate, so that result is **not** evidence for the peak sampler or witness. E1, E2a, E2b, E3, E4, E5, E6, E7 and E9 were observed red; E8 was not run. See the verification record for restoration and timings.

**Receipt rule for the signed witness.** A receipt counts only if it was taken on the signed-T3 quota fixture with `--nocapture` and its output contains both the `26.4 witness:` line and the `26.4 peak:` line. A host without the substrate prints `SKIP:` and the run is green without exercising the body; that is documented local profile, not evidence. (A declared-CI runner, or one with `MAOS_T3_RUNTIME` set but `MAOS_TEST_QUOTA_BASE` missing and `CI` unset, differ: the first fails closed, the second still skips.) This replaces the earlier sentence that the sampler "cannot pass silently without the substrate".

**D-26.4-03 refined.** Option A alone does **not** deserve the label "named equivalent of a planted-red": E1–E7 mutate admission parsing and decisions, whereas row 20's sentence is about a Worker writing past the cap, and no option-A vector runs with enforcement absent. **B is the recommended minimum**, on four conditions: (1) each of E1–E7 is planted once, in place, and the red recorded with wall-clock; (2) the M1 fix (below) is in before that, so E2 is red for each arm; (3) E8's first expected red is `assert_eq!(scoped_total, LIMIT, …)` at `crates/maos-bin/tests/worker_workspace_19_3.rs` (the `statvfs of the workspace is the project limit` assertion, about line 1400), with the `26.4 witness:` line printed just before it showing `accepted=1052672`; the new allocation high-water assertion is unreachable after that panic; (4) E8 is recorded as **two source mutations plus a fixture change** (both `verify_*` functions, and a pool commissioned without project IDs), which is a named exception to "at most one plant per AC" in `docs/testing/proof-contract.md`. C remains the landing obligation. No equivalent is self-approved.

**Findings closed in the code:** The local tests and plants described in the verification record ran; the substrate-dependent peak measurement remains unverified.

- *Allocation gauge (review H1).* The first sampler asserted `used <= LIMIT` on `(f_blocks - f_bfree) * f_frsize` against `total == LIMIT`, which cannot fail. The sampler now also sums `st_blocks * 512` over the workspace's non-directory entries in every pass (`allocated_bytes`) and asserts that high-water `<= LIMIT` and `>=` the final allocation; the `statvfs` total is kept as a scope check (`total_min == total_max == LIMIT`) only. `[UNVERIFIED]` whether XFS `st_blocks` includes delayed-allocation blocks of a write still in flight; if not, the high-water is the post-flush allocation, which the plan's earlier evidence already had. Section 1 above is reworded accordingly.
- *In-run samples (M3).* `samples_before_stop > 0` is asserted, so a sample taken only after the Worker exited cannot satisfy it; `total` is tracked as min and max, not overwritten. The sampling period is 5 ms; the 900 s ceiling is removed (`Drop` ends the thread).
- *E2 (M1).* Added `assert!(scope_mismatch((gib, 64), (gib, 1000), &slot(gib, 64)).is_some())`: deleting the byte arm `scoped.0 >= root.0 ||` now turns `an_unscoped_or_mismatched_directory_is_never_accepted_as_the_cap` red. Earlier text claimed `>=`→`>` alone was killed; that held only if both arms were mutated.
- *E6 (M2).* The vector no longer prints `NOT RUN` and returns green: it takes a throwaway directory on a non-enforcing mount from the default temp dir, else `/dev/shm`, and **panics** if neither exists. The message assertion, not the "created nothing" assertion, is what kills the plant (the next prerequisite, the missing inventory, also refuses before creating anything).
- *`parse_lsattr` (M5).* New vector `lsattr_output_must_name_the_path_a_numeric_project_and_the_inherit_flag`; plant: `flags.contains('P')` → `true`.

**Runnable plant table for E1–E7 (plus E9).** Each: restore from the saved byte-identical copy and touch, then rebuild; one plant at a time; all in `crates/maos-bin/src/worker_workspace/quota.rs` (line numbers are those of the tree this note was written against; the anchor text is authoritative). Run: `cargo test --locked --offline -p maos-bin --lib <filter>` with the filter shown.

| Id | Anchor (verbatim) | Mutation | Test that must go red | `<filter>` |
|---|---|---|---|---|
| E1 | `    if scoped != (slot.bytes, slot.inodes) {` (~396, first statement of `scope_mismatch`) | insert `if true { return None; }` on the line before it | `an_unscoped_or_mismatched_directory_is_never_accepted_as_the_cap` | `worker_workspace::quota::decision_tests::an_unscoped` |
| E2a | `    if scoped.0 >= root.0 \|\| scoped.1 >= root.1 {` (~402) | delete `scoped.0 >= root.0 \|\| ` (the byte arm; the inode arm remains) | same test (red only through the `(gib, 64)` assertion) | same |
| E2b | same line | delete ` \|\| scoped.1 >= root.1` (the inode arm; the byte arm remains) | same test (the inode-equal-to-root case) | same |
| E3 | `    if options.contains(&"pqnoenforce")` (~259) | replace with `    if false && options.contains(&"pqnoenforce")` | `only_an_enforcing_xfs_project_quota_mount_is_accepted` | `worker_workspace::quota::decision_tests::only_an_enforcing` |
| E4 | `        Some(limit) if limit > 0 => Ok(limit),` (~81) | replace with `        Some(limit) => Ok(limit),` | `the_limit_is_explicit_decimal_and_positive_with_no_default` | `worker_workspace::quota::decision_tests::the_limit` |
| E5 | `            .any(\|slot\| slot.name == name \|\| slot.project == project)` (~141) | replace with `            .any(\|slot\| slot.name == name)` | `a_malformed_or_ambiguous_inventory_is_refused_not_skipped` | `worker_workspace::quota::decision_tests::a_malformed` |
| E6 | `    mount_enforces_project_quota(&mountinfo, &canonical)?;` (~451) | delete the line | `a_root_on_a_mount_that_cannot_enforce_is_refused_before_anything_is_created` | `worker_workspace::quota::decision_tests::a_root_on_a_mount` |
| E7 | `    match std::fs::symlink_metadata(root) {` (~436, first statement of `create_capped_in`) | insert `let _ = std::fs::create_dir_all(root);` on the line before it | `a_missing_root_is_refused_and_not_created` | `worker_workspace::quota::decision_tests::a_missing_root` |
| E9 | `            Ok((project, flags.contains('P')))` (~282) | replace with `            Ok((project, true))` | `lsattr_output_must_name_the_path_a_numeric_project_and_the_inherit_flag` | `worker_workspace::quota::decision_tests::lsattr_output` |

**Observed:** every red in this table, including both E2 arms. E1 uses `if true { return None; }` rather than a bare `return None;` to avoid an unreachable-code diagnostic.

**Not covered in-process (extended list, so none is counted):** the sampled headroom floor (inline, `available < limit + HEADROOM_RESERVE_BYTES`, ~468); the limit-to-slot match (`slots.iter().filter(|slot| slot.bytes == limit)`, ~453); the inventory file's owner and mode check in `read_inventory` (~181-190, needs root-owned files); slot occupancy (`taken`, ~518-525, needs a real slot directory and the `flock`); and the `lsattr` subprocess itself (`project_of`). All stay with the signed witness, which covers the limit mismatch and missing/unverified root refusals.

**Handoff command 1, CI shape (supersedes the focused command in section 5).** The seven declaration failures and the eighth delegation failure are run exactly as in the 26.2 plan, subsection "Handoff command 1, in the shape CI uses": `run_cgroup_ceiling_17_2.py run --mode delegated … -- bash -euo pipefail -c 'cargo nextest run --locked -p maos-bin --test spawned_scope_17_3c --no-capture --test-threads 1 2>&1 | tee <log>; test ${PIPESTATUS[0]} -eq 0'`, followed by `check-log --exit-code 0 --expected-count 24 --required-test <each of the seven names> <log>` (24 matches the `#[tokio::test]` count in that binary and CI's own `--expected-count 24`); and for the WASM test `cargo test --locked -p maos-bin --test wasm_skill_authoring_20_8 -- --nocapture` with `check-log --expected-count 2 --required-test installed_signed_manifest_journals_verified_publisher_and_rejects_tamper` (`2` is `[INFERENCE]` from two `#[test]` attributes; confirm on first run). `check-log` refuses explicit `SKIP` lines and a run count different from the expected one, which is what "no skipped witness" means mechanically. The "all eight names `ok` without `SKIP`" wording in section 5 is withdrawn because passing tests hide stderr under nextest's default.

## Review round 1 (2026-12-09)

A different-family review rejected the story. Each finding has a host-independent witness that was red without its fix (one mutation at a time from green, hash-restored, rebuilt unmutated). The provisioner and action have no unit witness; `bash -n` only.

| # | Finding | Fix | Witness (red plant) |
|---|---|---|---|
| 1 | Admission verified one directory, handed Podman a pathname under replaceable ancestors | `verify_stable_ancestors`: every component from `/` is a real directory owned by root or the daemon user, not group/other writable unless sticky; the returned path is the canonical one, re-bound to the held slot descriptor (`verify_bound_to_lock`) | `a_root_under_a_replaceable_ancestor_is_refused_at_admission` (delete the call) |
| 2 | Same-filesystem bind mount passed `same_device` | Mount ID (`statx STATX_MNT_ID`) compared at the workspace, every directory entry and after every open; the `podman unshare rm --one-file-system` fallback refuses any tree with a mount point strictly below it (`mount_point_strictly_under`, mount table unreadable = refuse) | `a_same_device_bind_mount_is_a_mount_crossing`, `the_fallback_refuses_a_tree_with_a_mount_below_it`, `only_mounts_strictly_below_the_tree_count` |
| 3 | A slot was purged while its container was not confirmed absent | `Inventory::remove` returns the slots whose container removal was not confirmed (or slot busy/unverifiable); the filesystem purge keeps them | `a_slot_whose_container_is_not_confirmed_removed_stays_held`, `a_slot_whose_container_is_not_confirmed_absent_is_never_emptied` |
| 4 | Metadata errors read as absence | Only `NotFound` is absence (`confirmed_absent`); every other error is residue, never an "emptied" receipt | `a_metadata_error_that_is_not_not_found_is_residue_never_absence` |
| 5 | Root reopened the image by name under a test-user-owned parent | `ci-image` builds the job tree under a root-controlled `--work-root` (default `/var/lib/maos-t3-quota`, every ancestor root-owned and not writable by others), records the image's device:inode at creation, checks the loop device's backing inode, and re-checks the job directory identity before cleanup. `--runner-temp` is removed | not unit-testable here |
| 6 | Pool and slot ownership went to the test account before root finished | Pools are built, assigned, limited, inventoried and attested root-private under `base/.stage`, then handed over and published by one rename each | not unit-testable here |
| 7 | PR jobs ran the provisioner from the candidate checkout under sudo | The action exports the script with `git show` from a pinned trusted revision (input `trusted-ref`; default the PR base commit, else `github.sha`) into a root-owned `/opt` directory and runs it from there | not unit-testable here |
| 8 | Refusals echoed the raw limit or a whole inventory line | Field, line number and rule only | `refusals_report_field_line_and_rule_never_the_value` |

**Residuals (recorded, not fixed).** The quota witnesses skip on a host without the signed-T3/XFS-quota substrate, so the allocation peak and the exhausted-quota verdict persistence/attribution are not independently established. D-26.4-03 E8 red and restored-green receipts remain outstanding. Hold 20 stays open. A PR that adds or changes the provisioner is provisioned by the base's version until a maintainer passes a reviewed `trusted-ref`. The path handed to Podman is the canonical one under non-replaceable ancestors; no fd-bound mount source exists in the T3 launch contract.



## Review round 2 (2026-12-09)

| # | Finding | Fix | Witness (red plant) |
|---|---|---|---|
| 1 | A full SHA proves identity, not approval; PR jobs ran candidate Python before the root script was exported | The action provisions the pools FIRST, from an isolated repository fetched by SHA under `RUNNER_TEMP`; on `pull_request`/`pull_request_target` the revision is always the base commit and `trusted-ref` is ignored (warning); the candidate substrate script runs after. The action file itself is still loaded by `uses: ./` on PR events: a workflow that must resist a hostile PR references it from a protected ref | not unit-testable here |
| 2 | The raw XFS image was created 0644 | Created under `umask 077` and verified mode 0600 on the open descriptor | `bash -n` only |
| 3 | Ancestor check covered the canonical root but later operations used the original pathname | `create_capped_in` rebinds `root` to the verified canonical root for inventory, slot, child, chmod and rollback | not unit-testable here |
| 4 | Podman got the canonical source while purge compared lexically under the configured root | `attribute_source` matches either spelling and reports the configured-root path, so slot retention keys agree | `a_canonical_mount_source_attributes_through_a_symlinked_root_ancestor` |
| 5 | Mount-ID check began at the workspace parent | Every opened directory (`slots/`, slot, workspace) must carry the ROOT's mount ID (`on_root_mount`) | needs a bind mount; not unit-testable here |
| 6 | A mount crossing was enumerated by `collect_leaf_files` | Only the mount-point path is recorded; never descended | `a_mount_crossing_is_recorded_by_its_mount_point_and_never_enumerated` |
| 7 | The `podman unshare rm` fallback checked only the daemon's mount table | The removal runs a guard script inside the unshare namespace that refuses (exit 3/4) on any mount at or below the path in THAT namespace's table before `rm` | `the_namespace_removal_refuses_a_mount_in_its_own_table` |

**Residuals (recorded, not fixed).** The quota witnesses skip on a host without the signed-T3/XFS-quota substrate, so the allocation peak and the exhausted-quota verdict persistence/attribution are not independently established. D-26.4-03 E8 red and restored-green receipts remain outstanding. Hold 20 stays open. The guard in finding 7 is check-then-remove inside one namespace, not an in-kernel mount-ID boundary during deletion.
