---
title: 'Worker workspace size cap'
type: feature
ticket: 4
created: '2026-12-09'
status: ready-for-dev
baseline_revision: '8233ef9d5647ccb2a9fb25ecbce6c74b166c1deb'
route: full
route_source: pinned
risk: low
review: full
review_source: pinned
lenses_ran: []
review_loop_iteration: 0
context: []
---

# 26.4 — Worker workspace size cap

[AC1: writes stop at the workspace boundary](story-worker-workspace-size-cap.md#requirements). Independent preflight replaces the E25 wait under the 2026-11-30 pull-forward; no new `after` edge. Ready for development, not evidence that row 20 is closed. Apply the operator's rulings below.

## Preflight at `8233ef9d56`

- The live **Worker workspaces** hold is `RELEASE-HOLDS.md:100` (`:94` at original refinement source → `:98` at the November remeasurement → `:100` now). The unrelated pin-file row is not this hold. Provenance only: archive-v6 epic 26 lines 62–67, sprint-status line 479 and archived hold line 101. The row calls for **“a per-workspace size cap (filesystem project quota, or a size-capped mount with copy-out) enforced at the T3 Worker spawn, with a committed proven-red vector showing a Worker that writes past the cap cannot exhaust the host filesystem.”** It specifies neither a capacity nor a preferred backend.
- `crates/maos-bin/src/worker_workspace.rs:21–61,66–125,127–158` resolves the default or absolute configured root, creates a fresh directory inside a private root, removes unused directories and warns *after* a run below 1 GiB. `worker_spawn.rs:1214–1236,1272–1292,1384–1389` (same directory) creates/snapshots that directory, passes its path to `T3Launch`, bridges the spawn, then diffs and warns. `crates/maos-bin/tests/worker_workspace_19_3.rs:271–344,734–796,867–916` covers root selection, freshness and retained effects. Neither free space nor the snapshot entry-count bound enforces disk capacity.
- `crates/maos-kernel-core/src/security/sandbox/t3/argv.rs:72–94,103–109` binds that host directory read-write at `/workspace`, sets the working directory, and creates the digest-qualified image with `--pull=never`. The path already crosses the boundary; establish the bound on its backing storage **before** passing it across. No changes to 25.3, runtime image acquisition, registry access, credentials, network or kernel launch contract. A skipped confined run is not a passing quota witness.

## Decisions (operator ruled)

| ID | Options | Recommendation and evidence | Operator ruling |
|---|---|---|---|
| D-26.4-01 — storage backend | A. Provision a dedicated filesystem project per workspace with enforced hard block **and inode** quotas. B. Provide a host-side size- and inode-bounded mount per run, with bounded safe copy-out for retained results. Both refuse spawn if the backing facility is absent or unverifiable. | **A**: preserves the current retained directory, effect walk and subuid-aware purge. Check enforcement, inheritance and identity on the actual backing filesystem; do not assume a rootless daemon can administer quotas. Document trusted provisioning. B needs space for both copies and correct cleanup across failed spawn and crash. Both fit the existing bind-mount port. | **A, ruled 2026-12-10** under the standing “as recommended” instruction: per-workspace project quota rather than a bounded mount with copy-out. |
| D-26.4-02 — effective capacity | A. Require an explicit positive hard-cap profile from the operator, refusing absent/invalid configuration. B. Ship a finite default profile with a validated operator override (operator to name the byte/inode limits before landing). | **A**: row 20 supplies no workload-derived limit. The 1 GiB value measures *free space after exit*, not allowable Worker usage. A makes provisioning explicit; B avoids an extra setting on suitably provisioned hosts. Neither permits unlimited or advisory-only operation. | **A, ruled 2026-12-10** under the standing “as recommended” instruction: explicit operator-provisioned limits; refuse launch if absent or unverifiable. |

## Landing and proof

1. Own the workspace preparation/finalization path; coordinate the narrow call-site change with the other fleet lane. No new dependencies, Cargo features, WIT or xtask gates. On either root, bind verification to the specific fresh directory and run; do not share a quota identity with another live or retained workspace. Enforce cumulative allocated data **and metadata**, independent of file count, shape, tmpfs memory limits or CLI cooperation. Admit only if the bound leaves backing capacity for host/audit writes: account for outstanding admitted writers or use independently reserved capacity. A racing free-byte sample is not a reservation. This does not promise unlimited retention: refuse new work when safe backing capacity is unavailable. Never delete another run to make space.
2. Fail before spawning if provisioning, reservation, bound verification or cleanup state is unknown. Preserve retained evidence and existing purge/residue semantics, do not follow Worker links outside the workspace, and do not introduce unbounded copy-out. Preserve default root, override, warning and no-pull behavior; update obsolete wording that says no cap exists. Document prerequisites and what refusal means on unsupported hosts.
3. **One batch, three plants (cap eight).** AC1: bypass the actual hard limit on the path handed to the Worker. Inside a disposable bounded fixture with backing capacity greater than the small test cap, have the Worker write and sync non-sparse data across multiple files, below and then beyond the cap, with a finite attempted total well below fixture capacity. Observe committed bytes, a storage-limit refusal on the excess, retained successful output, remaining backing space/inodes and a successful independent audit append. Green with enforcement; red because excess persists without it. Never fill a real host. Extra **unknown backing**: allow unverified setup to launch; the no-start/absent Worker marker assertion turns red. Extra **shared identity**: assign two runs one storage budget; filling one must not consume the other's admitted allowance. Capture each named red assertion and clean rerun; commit the fixture and reproducible vector, not active bypasses.
4. Use the real filesystem enforcement boundary for the over-cap proof, not an argv assertion, mock writer, post-run warning or quota read-back alone. Keep the epic fixture offline and hermetic; 26.1 creates `journey_fleet`, then integrate its AC1 regression in that target (coordinate ownership; no second exit). Run `cargo test -p maos-journey-test --test journey_fleet`. If the local environment cannot exercise confined T3 on the chosen backing store, report the missing leg separately and keep the live hold open until actual Worker enforcement evidence exists. This is not a request to reopen E25's accepted no-skip residual. Amend **only the live Worker row** with evidence and remaining retention limits at closure; leave the archive frozen.
5. At build time run the focused workspace/effect tests and **one** full `cargo test -p maos-bin --no-fail-fast` per story; compare with known reds `spawned_scope_17_3c` and `wasm_skill_authoring_20_8`. The separate known A2A flake is `maos-a2a-core::manifest_refusal_wire_23_7::denial_releases_the_shared_gate_before_the_slow_rejected_journal_append`; it excuses no new failure. Full review tier (storage enforcement at a trust boundary): one different-family review, at most two correction rounds, blocking classes only: unauthorized actor reads/acts, wrong/missing durable actor, secret in response/log/row, unknown state fails open, or effect duplicated/lost without typed evidence. Stop build at `built`; `done` requires separate delegated acceptance.

## Kernel and KLOC forecast

Reading the workspace creation, launch path, retained-output handling and existing argv builder above: **kernel Δ0**. Host filesystem enforcement through an existing path needs neither T3 argv changes nor kernel prototypes. Measured `kloc-check --json`: kernel **22,919 → 22,919**, 81 below alarm 23,000, ceiling 24,000. Forecast (recommended backend; not a measurement of future code): `maos-bin` **64,804 + 100–250** production lines for provisioning verification, capacity accounting, refusal and release; other production crates **+0**; aggregate **269,314 → 269,414–269,564**, excluding tests. Reforecast if the operator selects copy-out.

At landing measure `check-kernel-baseline --json` and `kloc-check --json` with the prebuilt xtask. Check exact pins with `scripts/repin.py --check`. With the planned zero source change, do not rewrite pins. For an actual kernel source change, reforecast first, follow `scripts/README-repin.md` (`scripts/repin.py --apply --story 26.4`, then `--check`), rebind the 25.1 I9 record and manifest on a hash move, and record the before/after HISTORY row in the same landing commit. Never raise the alarm or envelope in this story.
