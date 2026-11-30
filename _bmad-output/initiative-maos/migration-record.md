# MAOS E23–E28 migration record

## Scope and authority

- Approved operation: migrate the registered remaining epics into BMad Method's v7 ticket tree in the isolated migration worktree; stop before implementation. This is not the upstream all-output v6 mover. The latter would move legacy paths that MAOS release and CI tools still read. No legacy path, gate, code, release branch, remote issue or external tracker is changed by this operation.
- Destination: branch `bmad-v7-migration`, product base `41e9cd612217f012ecd406ccecadfa1c3dbe57c4`. Installed packs: BMad `6.13.0-next` / v7 preview at `e435a22574fe55722841086e5566420178b98df3`.
- Source: `dev_ws-course28` working files at migration time (its Git base `008a385683459d7e149bbc00c4e1e2a9cf26edec` does **not** identify their uncommitted contents). The original status authority for this import is the copied `archive-v6/implementation-artifacts/sprint-status.yaml`, not stale status headers in older story and epic drafts or the destination checkout's older `sprint-status.yaml`.
- `archive-v6/SHA256SUMS` records the byte-exact scoped input snapshot. It includes the source tracker, split epic planning files, PRD, applicable decisions, preflight, runbook, build records and duplicates, and WIP evidence copies from `dev_ws-e231`, `dev_ws-e234`, `dev_ws-e237`, `dev_ws-e283m` and `dev_ws-course28`. Archived prose and its historical paths remain verbatim; an archived hyperlink is not a new active reference. Evidence already present in the destination checkout stays at its existing location. References to local-only or hosted evidence do not convert it to landed proof.
- The initiative is the BMad working representation of this migration scope; the archived inputs are frozen provenance. The original tracker and paths remain in place for current MAOS release/CI tooling. This import is not a production CI cutover or bidirectional synchronization; do not start editing two trackers for the same story.

## Identity and state crosswalk

All registered `N-M-<slug>` keys map to ticket `N.M` and keep `v6_key` in the epic breakdown. `23.0` and `23.0b` are distinct. Historical filenames for `23-2` OIDC and `23-8` KMS are archived separately, not counted as separate tickets. The initiative has six epics and 28 tickets; a retrospective is neither a story nor automatically done when stories land.

| Epic | Ticket refs | Imported source state | Closure or gating witness |
|---|---|---|---|
| 23 | `23.0`, `23.0b`, `23.1`–`23.8` | 4 done, 3 in progress, 1 ready-for-dev, 2 backlog | `interop_session_23` / `23.5` AC5; `21-8` absorbed, not duplicated. E22 preflight and release boundaries stay explicit. |
| 24 | `24.1`–`24.6` | 6 backlog | `operator_plane_24`; prior retrospective, `27.2` for `24.6` only. |
| 25 | `25.1`–`25.2` | 2 backlog | `maos verify --offline`; historical E21 `21-10` predicate obligation is external, not marked fulfilled. |
| 26 | `26.1`–`26.4` | 4 backlog | `journey_fleet`; prior retrospective, `27.2` for `26.3` only. |
| 27 | `27.1`–`27.2` | 2 done; epic still open | `manifest_model_pin_s1`, `usage_s2`. S3a–S9 are unfiled design slices, not tickets. |
| 28 | `28.1`–`28.4` | 1 done, 2 in progress, 1 backlog | Protocol plus class replay, with 28.3 T2 findings unresolved; no T4/T5 authority. |

The native plan keeps `done`, `in-progress`, or `ready-for-dev`, as recorded. Backlog stays unstarted (no build plan). Existing active implementation records retain their status but expose a blocked timestamp/reason; an operator explicitly lifts the implementation pause, not a status import. Any leaf still needing refinement is not build-ready. E27/E28 appear before the Enterprise-Fit lane in the breakdown to resolve per-story links without reordering W8→W11 or making either parallel epic a lane-wide gate. `after` is not proof of merge, hosted checks, an operator ruling, a completed retrospective, or a released tag. Requirements maintain stable parent/epic `R` identifiers linked to original ACs and source IDs; archived copies retain exact language when the native leaf summarizes it. No current HEAD is manufactured into a historical baseline.

## Pause and verification contract

- Do not set `core.active_initiative`, invoke Build/Build Auto, edit a legacy tracker, change a product branch, dispatch a workflow, or start paid evaluation as part of this migration. Inspect using the explicit initiative path.
- Before resuming, respect the blockers in each ticket. In particular: `23.1` and `23.4` are fix-first; `23.3` requires the accepted `23.4` cursor; `23.5` requires the landed MCP/OIDC pieces and prior size measurement; `23.6` requires the release tag; `23.7` requires the outstanding operator wording/repair decision and implementation approval. `28.3` requires trustworthy T2 evidence and eligible independent review; separate approval still governs T4 and T5.
- Migration verification: archive hashes; original key/status parity; requirement and reference closure; BMad `tickets.py status`, `next`, and exact `find` lookups; zero ready-to-start entries, and no dependency drift or order conflicts. These are migration checks, not new product acceptance results.
