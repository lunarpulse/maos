---
title: Worker workspace size cap
type: feature
ticket: '4'
created: '2026-11-30'
status: in-review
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

## Implementation Notes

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
- Isolated substrate commissioned without host privilege: local QEMU TCG, Debian 13 Linux 6.12.118, rootless Podman 5.4.2/cgroup v2, Ed25519-verified OCI pin, XFS `prjquota` on the guest-only disk. Provisioned eight slots (project IDs 1001–1008), each with a 1 MiB block hard limit and 64-inode hard limit. Read-back confirmed the uncapped root and a 256 × 4 KiB scoped slot. Branch implementation and Worker witness are separate from this provisioning evidence.
- The eight slots cap charged workspace data at 8 MiB and 512 project inodes in aggregate on this test pool. Retained workspaces use slots until explicit purge. The global headroom check is sampled, not a storage reservation.
- The runtime deliberately receives no privilege for per-project administration. Guest-root commissioning checks actual hard limits and zero soft limits before publishing the read-only inventory; running `XFS_GETQUOTA` as the test daemon returned `EPERM`. The launch cross-check requires enforced XFS project scope and inherited limits. Operators must not change active pools' hard/soft limits independent of the inventory; take the pool out of service and recommission after changes.
- CI fixture setup now commissions a new per-job XFS image via the signed-T3 composite action. It verifies the separate hard and soft limits before exposing pool paths. A fixture home claims one pool by atomic reservation, passed explicitly to its Workers and same-home cleanup. The delegated runner forwards the two fixture paths without enabling a shared product root. The isolated VM commissioned 128 ordinary eight-slot pools and one 64-slot load-test pool; all 1,088 project records were re-verified with the test user's filesystem access.
- Commissioning authority is the approved option below, not per-spawn quota administration. The non-privileged daemon cannot read hard limits directly; `statvfs` alone cannot independently distinguish hard and soft limits.
- **Operator decision — option 1 approved:** At commissioning, the operator independently verifies XFS byte and inode hard limits and confirms both soft limits are zero before publishing the root-owned inventory. No live quota changes are permitted while the pool is in service. To change them, take the pool out of service, drain Workers, make the changes, re-verify the limits, and republish the inventory before reopening. This grants the daemon no quota privilege or live read-only authority and permits no uncapped fallback.

## Review Triage Log

- Follow-up fixed three review findings: an outer purge must preserve a nested quota root; a privileged fixture provisioner must reject an untrusted runner-temp ancestor before creating job files; and the substrate-refusal witness must use a mount without enforced project quota, not simply a different device.
- Resume review, fixed in `bdb2e174558513bdd4dcde8cc9151eb5f787b8ce`: an unsuccessful fresh-child rollback reports the path and cleanup error alongside the original validation error. The bounded reference selects the default from the same kind of verified image lock snapshot as the Worker, with no parse-only second read.

Local verification of the repair: `purge_residue_20_10` passed **19/19**, and all **3** ownership-sensitive quota purge cases passed in the isolated guest. The corrected provisioner commissioned **1,088** XFS project IDs with separate hard byte/inode limits and both soft limits zero. Artifacts: persistent `dev_ws/_bmad-output/archives/local-worktree-recovery/e264/`.

## Auto Run Result

**Status:** In review. Signed workspace target **23/23** without skips; the exact quota/refusal witness passed again after the final test-mount correction. Purge passed **19/19**, plus **3/3** ownership-sensitive cases inside the guest. Final commissioning attested 1,088 projects at 1 MiB and 64 inodes hard, both soft limits zero.

Combined with 26.2 on `e26-2-4-signed-integration`: signed workspace **23/23**, rootless canary **1/1**, lifecycle isolation **2/2**, purge **19/19** plus **3/3** guest ownership checks, and live uninstall **1/1**. An unlisted quota slot produces a signed coverage gap, not a false empty attestation; retained data is untouched. Logs and recovery bundle: persistent `dev_ws/_bmad-output/archives/local-worktree-recovery/e26-combined/`.

On `bdb2e174558513bdd4dcde8cc9151eb5f787b8ce`, rollback regressions passed 2/2 and the exact signed-T3 quota witness passed 1/1 without skips. The reference accepted 1,052,672 bytes; the capped Worker accepted and retained 1,048,576 with `ENOSPC` and the same-filesystem audit verdict remained readable. See `resume-quota-unit.log` and `resume-quota-signed.log` in the persistent combined archive. Post-run allocation is not a measured peak or formal committed planted-red proof.

**Landing gate:** Hosted signed-T3 matrix and committed proven-red evidence under the release proof contract. Hold 20 remains open; a per-run cap is not a global retention budget.
