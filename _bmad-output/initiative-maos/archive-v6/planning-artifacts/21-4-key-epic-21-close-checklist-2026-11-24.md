# 21-4 key: Epic 21 close prerequisites checklist (2026-11-24)

Placement note: the assignment asked to append this to the 21-4 story file. **No `21-4-*` story file exists** (`find` over the docs worktree finds none): 21-4 was "DROPPED AS A STORY 2026-11-13 (SCP 2026-11-13 §2), KEY KEPT" (`_bmad-output/implementation-artifacts/sprint-status.yaml:417`), so this is a standalone checklist. If the operator wants a story file, move this section into it.

Why the key matters: `epic-21` cannot be `done` while `21-4-one-instrument-and-env-registry` is a key; the key is removed "when nothing names it" (`sprint-status.yaml:411,417`). Ten `deferred-work.md` rows and decision-register rows D4b/D4c/D11/D13 (`planning-artifacts/epics/epic-14-preflight-decisions.md:69-79`) name it; removing it earlier reds `check-dev-record-completeness` and `check-decision-register`.

Sources: `epic-21-residual-dispositions-2026-11-23.md` (sheet, recommendation only), `epic-21-closure-matrix-2026-11-23.md` (matrix), `ga-evidence-record-518435c3-2026-11-24.md`, `deferred-work.md`, `RELEASE-HOLDS.md` (read from `/home/lunarpulse/dev_ws-gadocs`). Nothing was run. `[UNVERIFIED]` = not confirmable from those files.

## A. Rows that name the 21-4 key (the removal condition)

| # | Prerequisite | State | Evidence / owner |
|---|---|---|---|
| A1 | OQ-1 pin history, OQ-3 four `src_lines` readers | **Done by recorded disposition** (dissolved by lean WP-01); landed on main [INFERENCE: matrix lists #41 "lean WP-01/02" as merged; the sheet itself says WP-01 landing was UNVERIFIED] | sheet rows OQ-1, OQ-3; fallback ACCEPT-A (`deferred-work.md:941,1062`). Action: operator confirms WP-01 landed, then the two `deferred-work.md` rows get closure notes (orchestrator) |
| A2 | OQ-2 `EXPECTED_GATES` | **Open (conditional)**: dissolves only when WP-07 lands (may slip past GA); otherwise ACCEPT-A | sheet row OQ-2. Owner: lean-gates WP-07 / operator (Fable decision 3 gates WP-06 then WP-07) |
| A3 | OQ-4, OQ-5, OQ-7, OQ-13 (accept as documented limits) | **Recorded, closure notes not yet written in `deferred-work.md`** | sheet "Documented limit text" lines. Approved with the 2026-11-23 ruling that approved the carry-over items (`ga-candidate-checklist-2026-11-23.md` header) [INFERENCE that "approved" covers the sheet]. Action: orchestrator writes the four closure notes (no operator decision) |
| A4 | OQ-6, OQ-8, OQ-9 (home-root), OQ-14 (ADR-069 review) transfers | **Claim boundary done; fix open**: boundary is `RELEASE-HOLDS.md` row 12 (OQ-6/8/9) with owner `22-1-host-config-and-standing-cast`; `22-1` is `review`, held until the GA tag (`sprint-status.yaml:429`). OQ-14: architect (Winston) ADR-069 GA review agenda line: not evidenced | Action: operator/Winston for OQ-14; `22-1` merge after the tag for OQ-6/8/9 |
| A5 | OQ-10 legacy `/tmp/maos/crl` | **Done as a ruling** (recommended B; `RELEASE-HOLDS.md` row 10 states the limit "operator-accepted", residual OQ-10); the `deferred-work.md:1132` row closure note still to be written | Action: orchestrator note |
| A6 | OQ-11 (D4b register `MAOS_REGION_HOME`) | **Already ruled A on 2026-11-23; no new decision needed.** | Dated correction below. Registration landed under 22-1 (PR #54, `576bce70`); decision-register bookkeeping is separate. |
| A7 | OQ-12 (D4c classification) | **Ruled C in effect**: RELEASE-HOLDS row 11 "operator-accepted limit (residual OQ-12, option C)" | evidence `RELEASE-HOLDS.md` row 11. Action: orchestrator closes the D4c register row |
| A8 | Decision-register rows D4b, D4c, D11 (OQ-13 / E11-A6), D13 (OQ-14) still read OPEN | **Open** | `epics/epic-14-preflight-decisions.md:69,70,77,79`. Action: orchestrator edits each row to point at its disposition once A6 is ruled; D13 needs the Winston review (A4) |
| A9 | D4a (boot reconciliation of `MAOS_REGION_HOME` against the signed `TeamEntry.region`) | **Open by design**: stays open pending `22-1` production proof (`sprint-status.yaml:417`); `22-1` in `review`, held until the GA tag | Owner: `22-1-host-config-and-standing-cast` (post-GA). Epic 21 close must either wait for this or an SCP must re-route D4a [operator decision] |
| A10 | Remove the `21-4-one-instrument-and-env-registry` key from `sprint-status.yaml` | **Open**, depends on A1-A9 and on whether `check-dev-record-completeness` / `check-decision-register` still exist (lean WP-06 may delete them, sheet "Dependencies") | Action: orchestrator after A1-A9 |

## B. Other Epic 21 close prerequisites (matrix "GA-blocking" list)

| # | Prerequisite | State | Evidence / owner |
|---|---|---|---|
| B1 | 21-12 AC4 record closure (`deferred-work.md` forget row and redirect row) | **Done 2026-11-24** (closure notes added, not deleted) | `_bmad-output/implementation-artifacts/deferred-work.md` rows beginning "No cross-store transaction in the forget cascade" and "The kernel IO adapter follows redirects". The `:719` dated re-run line is **not** added (needs the AC1 witness re-run to exist) and the `:720`/`:734` rows stay with their `v25-*` owners. Open: orchestrator for `:719` |
| B2 | 21-3 pin-file name ruling | **Done** (per-host name, 2026-11-23) | `ga-evidence-record-518435c3-2026-11-24.md` section 6 item 2. Remaining doc edits (`RELEASE-HOLDS.md` row 20 already uses the per-host name; `config.rs:43`, `error.rs:182`, `repin_door.rs:74` and the AC text) are product files: [UNVERIFIED whether done on main] |
| B3 | 21-10 14/14 `guaranteed` bar | **Done by ruling**: amended to 14/14 `asserted` with non-claiming witnesses; exit line 2 stays 0 of 14 by design | `RELEASE-HOLDS.md` claim boundary row 9; evidence record section 6 item 1. Action: epic file / tracker exit text still says 14/14 `guaranteed` (`sprint-status.yaml:411`): orchestrator reword |
| B4 | 21-10 I14 owner names the 21-9 key (21-10 AC7 breaks when 21-9 is `done`) | **Open**: the sheet names no I14 owner; recorded `owner: unassigned (operator to name)` in `deferred-work.md` (under the two I14 rows) | Action: **operator names the owner**, then `docs/invariants/I14.md` frontmatter is edited (product file) |
| B5 | 21-10 AC10 / I9 production T3 caller | **Open**, or covered by asserted I9 + RELEASE-HOLDS row 9 (I9 witness scanner-only) [UNVERIFIED which] | Action: operator confirms the claim boundary suffices or commissions the design choice |
| B6 | 21-9 AC8e whole pre-warm budget witness | **Open** unless moved to `22-9` by SCP; no record found | matrix 21-9 row 8e. Action: **operator** (accept as limit via SCP, or witness) |
| B7 | Proven-red / plant runs (21-6 AC4, 21-12 AC1 plus three plants, 21-7 AC1, 21-3 AC1.g, 21-10 AC5) | **Open**; none recorded as run | matrix "GA-blocking" item 6. Owner: agent/orchestrator if the proof contract is kept; **operator** if waived |
| B8 | Non-GPT D-E20-6 B security reviews (21-3, 21-7, 21-10) | **Treated as met by ruling** (gpt-6.1/6.2-sol reviews of Claude-authored code, 2026-11-23) | evidence record section 6 item 3 |
| B9 | Hosted evidence on the candidate SHA (discipline, T3, rehearsal) | **Done**, tag pending | `ga-evidence-record-518435c3-2026-11-24.md` section 2. Closes 21-7 F9 (hosted witness) only if the witness job ran in that discipline run [UNVERIFIED] |
| B10 | Carry-over claim boundaries for 21-3/6/7/9/12 and 21-10 F2/F7/F9 | **Done**: rows 13-21 approved and present in `RELEASE-HOLDS.md` | evidence record section 6 item 4 |
| B11 | 27-1 S1 unregistered-provider pin (ruling A/B) | **Open**; not GA-blocking by the Grand Plan | matrix "27-1 S1"; Action: **operator** ruling |
| B12 | Tracker `epic-21` row and per-story rows (still `backlog`/`in-progress` in the docs worktree; main reads `in-progress`) | **Open**, orchestrator after the tag | `sprint-status.yaml:411-424` |

## C. What needs the operator (short)

The list above is the 2026-11-24 snapshot, except A6 (corrected below). The 2026-11-25 disposition supersedes its outstanding operator questions where noted.

## D. 2026-11-25 operator dispositions (“as recommended”)

**Dated correction (S-2):** A6 previously said no ruling was recorded. OQ-11 / D4b was already ruled **A on 2026-11-23**, not 2026-11-22 or 2026-11-25 (`sprint-change-proposal-2026-11-22.md` §6, 2026-11-23 answer; 22-1 D-22-1-06). 22-1 landed the registration in PR #54 (`576bce70`); the deferred-work row points to 22-1. No new S-2 decision.

| Ruling | Disposition |
|---|---|
| S-1 **B** | `later-i14-hot-swap-cutover` owns the production cutover race and both formerly ownerless I14 rows. I14 stays `asserted`. Product-file owner references are separate. |
| S-2 **already A** | See dated correction above. |
| S-3 **A** | Close D13 as transferred to the ADR-069 review (Winston), non-blocking; do not wait for the review. The grant-validator proposal stays retired. |
| S-4 **A** | Close D4a on 22-1 AC4 (merged PR #54, `576bce70`) and `region_reconcile_22_1.rs`; cite the hosted receipt once located. Leave the v1.0.0 claim unchanged. |
| S-5 **B** | Mark 21-9 AC8e MET only after citing its hosted run ID. `c8d41f6c` supplies the Linux-only bridge-writer release and child-reap witness; the whole pre-warm path is supported by composition with the accounting tests. |
| S-6 **A** | Move 21-10 AC10 / I9 production T3 caller to `later-24-1-i9-operational-t3-caller` (Epic 24), per D-21-10-06 A, with non-GPT security review. I9 stays `asserted` until the built-binary proof; 21-10 need not wait. |
| S-7a **A**, fallback **B**; S-7b **B** | Validate known-provider pins regardless of registration, or document the admission limit under 27-1 if A requires a model list for unregistered providers. Accept the four existing reviews as the review record; the 2026-11-21 GLM review does not count as independent. Shell-entry negative control (`main.rs` around line 4593) remains a documented LOW gap. 27-1 stays `review`. |
| S-8 **C** | Run 21-6 AC4 and 21-3 AC1.g (re-detection) plants. Waive the three 21-12 AC1 plants and the 21-7 AC1 binary-level plants, with **one** next-release claim-boundary row disclosing that those witnesses were not shown to fail when the controls were removed. |
| S-9 | F6-revert and F4 schema-floor work are covered by merged 22-9 (PR #55, `0c1048d4`); native/kernel keep-or-narrow remains a limit, and schema ratification and the removal-sensitive admission test are still outstanding. F7 remains an unscheduled next-ABI boundary; F8 adds no row; F9 needs the frozen-SHA hosted consent-witness receipt. Park F3 residual under `later-21-7b-f3-residual`. |
| S-10 **C** | Accept E20-A8 catalog drift as a recorded residual, no owner. The catalog is stale, not wrong; revisit FR36 narrowing only if the report is run again. |

**Open as of 2026-11-24 — do not close 21-4 or Epic 21 on this snapshot:** the separate plants lane owes the 21-6 AC4 and 21-3 AC1.g results; the receipts lane is locating the PR #54 D4a hosted region-test receipt and the hosted 21-9 AC8e receipt; `22-9-manifest-schema-9` was awaiting ratification (ratified 2026-11-26; see below); 27-1 needs its S-7a disposition and two post-fix GPT-family reviews from a different family than the implementer. F9 has no hosted consent-witness receipt in the original snapshot. The 21-4 story was dropped, so the retained tracker key stays `backlog` until its outstanding ledger/register references are resolved; it is not a development story in `review`.
The I14 product-file owner updates and the next-release plant-waiver row are not made in this worktree.
The earlier A1–A10 bookkeeping not superseded here remains tracked separately; these dispositions do not remove the 21-4 key.
See [deferred-work.md](../implementation-artifacts/deferred-work.md#epic-21-close-dispositions-operator-2026-11-25-as-recommended).

## E. Code-side close evidence — PR #65 (`3cf16e2a`)

This merge supersedes the evidence gaps in §D only as listed below. It does not remove the 21-4 key or close Epic 21.

| Checklist items | Landed disposition |
|---|---|
| A9 / S-4 — D4a | Hosted `region_reconcile_22_1` (22-1 AC4) passed in run `45551558726`, job `138993694324`. This supplies the production-proof receipt; the v1.0.0 claim is unchanged. |
| B3–B4 / S-1 — ledger and I14 | The amended ledger bar is 14/14 `asserted`, not `guaranteed` (`RELEASE-HOLDS.md` row 9). I14 ownership moved to `later-i14-hot-swap-cutover`. `crates/maos-kernel-core/tests/fixtures/invariants/i14_adversarial.jsonl:7` adds the partial-receipt case; `tests/coverage-matrix.yaml` FR53 records the transfer and the remaining cutover gap. I14 stays `asserted`; the corpus does not exercise the production race. |
| B6 / S-5 — 21-9 AC8e | MET under S-5 B. `frame_bridge_poll_17_3c` passed in run `45551558726`, job `138993694324`. This is the Linux bridge-writer witness, supplemented by the accounting tests, not a single pre-warm integration run. |
| B1, B7 / S-8 — plants | 21-6 AC4 and 21-3 AC1.g ran red and restored green on the developer workstation, not the named `ubuntu-24.04` image (`epic-21-owed-plants-evidence/README.md` in the code tree). AC1.g re-detection is pin-store level, not a daemon dial. `RELEASE-HOLDS.md` row 23 records that the 21-12 AC1 rerun and three plants and the two 21-7 AC1 plants were waived, not run; their positive witnesses stand. |
| B9 / S-9 — 21-7 F9 and F4 | Hosted run `45551558726`, job `138993694324`: `consent_gate_21_7` — `PASS [4.343s] (914/6718)`. The run was on `6534038f`, not frozen GA SHA `518435c3`. F4 code landed in 22-9. The operator ratified `22-9-manifest-schema-9` on 2026-11-26 (`xtask/abi-ratifications.toml:354` was still `proposed` at ruling time); the removal-sensitive admission test is still absent. |
| B11 / S-7 — 27-1 | Superseding record: PR #66 merged at `4c167d7f`; tracker `done`. The author's `maos-bin` run passed 1,240 tests; the shared `/tmp` cold-swap snapshot sidecar P2 is recorded separately. |

Keep the 21-4 key in `backlog` until the remaining ledger and decision-register references are cleared. The AC8e and I14 receipts do not close the rest of 21-9 or the 21-10 ledger work.

## F. Residual ownership reconciliation (2026-11-26)

- D4a/D4b/D4c register rows closed: 22-1 AC4's hosted region receipt above, 22-1's `UserFacing` registration with integrity wording and workspace scan, and OQ-12 C's separate bundle-verification claim boundary. No `maosctl` proof or new crypto claim.
- OQ-1/OQ-3: WP-01/02 [PR #41](https://github.com/lunarpulse/maos/pull/41) merged at `897709e2`; history now uses version control and readers compare the separately computed pin. OQ-2: `check_ship_gate_completeness.rs` still contains `EXPECTED_GATES` at `41e9cd61`; apply the previously approved fallback A (hand-maintained roster with reverse check), not a claim of workflow derivation. OQ-13/E11-A6: forecast rule accepted, no new mechanical gate.
- D13(b): S-3 A transferred the crate-set policy decision to Winston's ADR-069 review. The obsolete grant validator is retired; review execution is not established.
- Keep the dropped 21-4 reference key until all remaining live owner cells and deadlines have a supported disposition. Keep Epic 21 open: local S-8 plants are not the specified hosted-image evidence; F9 is not on `518435c3`; F4 removal-sensitive admission proof is absent. The releases and their original claims are unchanged.
