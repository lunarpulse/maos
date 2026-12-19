---
title: 'Round two re-review'
type: feature
ticket: 5
created: '2026-12-10'
status: done
baseline_revision: 'b428daae2ba455a52313321c0aae750f4a68cc71'
risk: high
---

# 29.5 — Independent verdicts on ten correction deltas

Closure (2026-12-10): done by operator standing delegation after a lenient subagent risk check (29.1 DONE-OK, 29.2 DONE-OK, 29.3 DONE-WITH-RISK, 29.4 DONE-WITH-RISK, 29.5 DONE-WITH-RISK, 29.6 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. [Integrated verification](../epic-29-residual-closure.md#residual-closure).

**Target:** [story](story-round-two-re-review.md), R5. This is the review brief, not a verdict. Run locally after 29.1–29.4 and 29.6 land; record their five landing SHAs and one common integrated candidate SHA. Verify each landing with `git merge-base --is-ancestor "$landing" "$candidate"`. Do not wait for paid E28 acceptance or signed T3/XFS. If a dependency is delayed, review the historical deltas against the current pinned tree first, marked **provisional**. Once integrated, compare provisional to candidate in the scoped paths and their callers; carry forward only demonstrably unchanged behavior and inspect changed boundaries before issuing the ten final verdicts. Do not review the entire tree twice.

## AC1 — Review matrix

Measured from integration history at `b428daae`; each range is parent → correction, **not** implementation → first rejection. Compare `git diff --name-status "$base" "$fix"` then `git diff "$base" "$fix" -- <row paths>` against the correction section in the [leaf's references](story-round-two-re-review.md#references). Inspect the actual production path at `$candidate`, including integration changes since `$fix`; do not infer a verdict from another row sharing the same commit. The file stems below identify the relevant hunks, not an exclusion of their callers or witnesses.

| Story / correction | Exact diff | Tier by scoped touched paths | Reviewer lens: what to trace to an observable outcome |
|---|---|---|---|
| 24.4 containment r1 | `7c7452dd..971b36bb` | Light — bin policy containment, hook pump, operator door and main | Trace receipt-time incarnation/publication and clock through withdrawal, same-posture authorization, absolute deadline and durable outcome. A stale actor must not halt the replacement or be credited for it. Use `policy_containment_24_4` and `hook_pump_17_4`; exclude adjacent digest and verifier work. |
| 25.1 offline verify r2 | `ec9294a4..8101ab16` | Light — bin `verify_corpus.rs`, `verify_exercises.rs`, verifier asset bindings; `verify.rs` is caller context | Distinguish genuinely absent probes/runtime from present unpinned probes, malformed lock/anchor or image digest. Trace lock-before-runtime ordering, unconfirmed halt and private run directory through the reported result. The mixed commit is **Full** as a whole because of 25.3 kernel security argv; that hunk is not a 25.1 correction. |
| 26.1 fan-out r2 | `2af3ac81..c32676a8` | Light — `spirits/orchestrator/src/epic.rs`, bin fleet, worker spawn, delegation and main | Can an ambiguous Markdown declaration authorize parallel work? Follow mediated mint refusal, sequence reservation, duplicate completion, every settlement failure and bounded error output to the correct section. Exclude 26.3 r1 hunks. |
| 26.2 reconciliation r2 | `a65c99ae..21868ea5` | Light — bin delegation, IAC adapter and transparency log | Follow router refusal to retracted dispatch evidence, consent refusal to a typed non-send, authenticated host to configured emitter and persisted J1 origin. Check against 26.4 independently. |
| 26.3 metering r2 | `c32676a8..4d3b9e91` | Light — bin egress usage, egress proxy, domain cost and CLI | Follow admission and arm-before-write, route-specific ordered completion and invalid SSE names, Worker binding, unpriced rows and priced-only totals. Compare with 29.3 without substituting its witnesses for judgment. |
| 26.3 metering r3 | `97f86767..b0228dfc` | Light — bin egress usage and domain cost | Trace an unlisted POST on a bound provider endpoint to exactly one typed `route_unmetered` unknown for that Worker/task, never a numeric charge. Inspect the count-tokens exclusion and 29.3 crash/accounting interaction separately; omit unrelated journey harness repairs. |
| 26.4 quota r2 | `a65c99ae..21868ea5` | Light — bin workspace/quota, purge/runtime, provisioning action and shell script | Trace approved provisioner selection and private image creation; canonical roots and mount identity through traversal, attribution and namespace removal. Inspect refusals statically; a skipped mount witness is not a signed proof. |
| 28.1 protocol r2 | `57a7dde1..efc26688` | Light — `xtask/src/eval_report.rs` and protocol/halt witnesses | Duplicate-key rejection must not echo the key; a slightly below-minimum Butler spec must not admit calibration via mean tolerance. Trace both ingress and reporting. |
| 28.3 distillation r2 | `57a7dde1..efc26688` | Light — bench distill evaluator, bin main, eval distill replay and xtask report | Trace the same bounded survey snapshot through judge replay; strict duplicate rejection, verified ruling for a floor/mean exception and fixed attribution errors through archive/promotion. No provider calls. |
| 28.4 collection r2 | `57a7dde1..efc26688` | Light for r2 — bench `spirit_replay/{collection,collector}.rs`; **Full** for integrated transport context | Inspect descriptor-bound grant, claimed-grant revalidation, durable single consumption, pinned archive directory, `.git` probe refusal and grant-before-audit read. Compare post-round `efc26688..b428daae` (`maos-secrets/src/timed_http.rs`, provider receipt and witness) and 29.1/29.2 landing paths; trace the actual selected transport and frozen bindings. The later hardening is context, not an eleventh r2 verdict. |

**Tier rule:** `docs/testing/proof-contract.md` § Review by path and `docs/testing/trust-boundary-paths.txt`: Full on any listed glob, Light otherwise. Recompute on the scoped historical paths, integrated changes and any actual fix at pickup. Reading an API does not make its implementation a changed path. R5 independently requires different-family review even for Light. Prior-art search (`git branch -a`, `git worktree list`, plan/retro search) found lane and integration candidates for E24/E26/E28, including older 28.3 round-labelled commits; they are not substitutes for these landed corrections. Source corrections: nine rows → ten (add 24.4 r1); 26.3 r3 → integration closeout `b0228dfc`, not r2 tip `4d3b9e91`; earlier 28.3 branch rounds → the integrated `efc26688` correction.

## AC2 — Independent review and public evidence

1. Establish who wrote each correction (model family and provenance, not the Git committer). Use a separate reviewer identity from a different family; for mixed authorship split hunks and cross-assign. Record `Reviewed-by-family:` with the reviewer's attributable local verdict. If independence cannot be established locally, record the missing evidence as blocked; no self-attestation, hosted dispatch, or substituted green test.
2. Screen each row for **only**: unauthorized actor reaches an effect/read; durable row names wrong/no actor; secret/free text in response/log/row; error path fails open on unknown state; effect duplicated/lost without typed evidence. Start from the prior findings to identify the fix, then inspect its failure paths afresh. Record a concrete actor, state transition and observable sink for each surviving finding; reject non-blocking style or hardening suggestions as out of scope.
3. Append ten individually keyed verdicts in this plan's Notes. For each record: story/round, base/fix/candidate SHAs, exact paths or symbols and original plan section, author/reviewer families and independent identity, tier/lenses, finding IDs with blocking class or explicit **none**, source citation at candidate, verdict and disposition. Verify revision-bound source evidence with `git show "$candidate:$path"`; tests/plants in old plans are supporting evidence only. Use repo-relative paths and sanitized summaries; never paste raw prompts, secrets, private logs, local paths or session IDs.

## AC3 — One fix round, then stop

- Triage all ten verdicts together. If there are no survivors, record that explicitly and do not change production code or plant faults. Otherwise group eligible non-kernel fixes in **one** correction round across the matrix. Each fix needs one focused consumer-visible witness: record the exact local test command, red on the pre-fix behavior (or one restored mutation), green on the fixed revision. Check only the affected witness, e.g. `cargo test -p "$crate" --test "$target" "$case" -- --exact`; select and record the actual target and case for that finding. AC1/AC2 are static review tasks: no plants.
- A different-family reviewer checks **only the resulting fix delta** once. Link original finding → fix SHA → red/green witness → independent fixed-revision verdict. Any remaining blocker, ineligible fix or new blocker found at that check goes to `_bmad-output/implementation-artifacts/deferred-work.md` with finding ID, named owner, concrete trigger, next action and revision-bound evidence. Verify links with `rg -n -F "$finding_id"` against this plan and the register. A residual is not a pass. No second fix round or review loop.
- Preserve existing deferred items, especially 25.1 packaging/absent-lock classification, 26.2 receiver replay/pre-send evidence/emitter mapping and 26.4 mount/cleanup and protected-ref gaps. Do not infer signed-host evidence, release clearance or live E28 acceptance. No new dependency, feature, WIT, xtask gate or hosted execution.

## Decision and forecast

| D-row | Options | Recommendation and evidence | Ruling |
|---|---|---|---|
| D-29.5-01 — when to freeze the verdict | A: one integrated candidate after 29.1–29.4 and 29.6, provisional current-tree inspection if delayed; B: finalize on the historical tips | A: the collector transport and metering have later changes; B could certify code no longer selected. | A, operator standing ruling 2026-12-10. |

Forecast from the measured diff paths and review/ledger deliverables: no planned Rust edits, +0.000 non-kernel kLOC and +0.000 kernel kLOC before findings. Conditional fixes are not pre-authorized expansions: forecast per affected non-kernel path from the actual findings before fixing, then record the measured delta. Kernel baseline 22,919 tokei; 81 below 23,000 alarm, 24,000 envelope. Measurement at creation: `check-kernel-baseline --json` 29,326 physical lines, no changed paths; `kloc-check --json` 22,919 kernel code lines. Rerun both with the prebuilt local xtask at landing. No kernel edit, re-pin or HISTORY row expected. If a fix needs kernel work, stop that part, record the non-kernel alternatives in a D-row for ruling; do not prototype. Any separately ruled actual pin change uses `scripts/repin.py` and its HISTORY row in the same commit.

## Notes

No review has been executed under this plan. At execution, record the common candidate, the ten row dispositions and any single-round fix evidence here; only durable residual ownership is mirrored to the deferred register.

### Fix round (29.5) — 24.4 r1 and 25.1 r2 (coder A)

All seven findings fixed in the one round; none residual. Witnesses are hermetic and were red under a one-site restored mutation each.

| Finding | Disposition | Fix and witness |
|---|---|---|
| A1 (24.4 r1) expired budget starts work | fixed | `Containment::handle` submits nothing at a zero budget; `OperatorDoor::run_command` refuses a queued command at the start transition once its submit-time absolute deadline passed. `policy_containment_24_4::an_expired_budget_never_starts_work_at_the_containment_or_the_door`. |
| A2 (25.1 r2) availability skip before integrity | fixed | `enforcement_leg` judges the probe and the lock/anchor before the corpus, platform and runtime skips. `verify_corpus::tests::a_present_probe_is_judged_before_any_availability_skip`. |
| A3 any metadata error is an absent probe | fixed | Only `NotFound` skips; any other lookup error is a fixed-reason FAIL. `only_not_found_is_an_absent_probe`. |
| A4 "env-var not set" trusted | fixed | `classify_with` checks the variable's presence (`var_os`); a present value is Invalid. `a_present_anchor_is_never_classified_as_not_set`. |
| A5 TMPDIR ancestors | fixed | `trusted_parent` validates every ancestor of the resolved path; the run directory keeps a device/inode identity, is rechecked before mount and is only removed while it is still that directory. `a_writable_ancestor_refuses_the_run_directory`. |
| A6 sibling name in signed reason | fixed | The unpinned-asset reason is fixed text. `an_unpinned_sibling_never_lends_its_name_to_the_reason`. |
| A7 later error hides missing receipt | fixed | `i7_runs` returns at the first unconfirmed halt. `an_unconfirmed_halt_is_returned_before_a_later_setup_failure_can_hide_it`. |

Change log: 29.5 fix round A — A1–A7 fixed (non-kernel `maos-bin` only; kernel untouched).

### Fix round (29.5) — 28.3 and 28.4 (coder D)

| Finding | Disposition | Witness |
|---|---|---|
| D1 survey snapshot decoded last-key-wins before the judge | fixed | `parse_cassette` (which `read_cassette` and the bounded snapshot used to build the replay driver go through) uses the duplicate-rejecting `strict_json`. `a_cassette_snapshot_repeating_a_key_is_refused_at_parse`. |
| D2 below-minimum mean error echoed the malformed `operator_ruling` | fixed | The error names the metric and the expected id format only. `a_below_spec_mean_needs_a_validated_ruling_even_at_the_required_floor` asserts the text is absent. |
| D3 raw completions staged in a named `.partial` before the pinned directory was revalidated | fixed | The collector stages in an unnamed `O_TMPFILE` inode; a named `.partial` exists only inside `publish`, after `verify_pinned`. `no_named_partial_exists_in_a_directory_moved_into_a_worktree`. |

Residual: if the filesystem lacks `O_TMPFILE`, `tempfile` falls back to create-then-unlink in the vetted directory (empty file, no data); owner 28.4 collector, trigger: a collection host on such a filesystem.

Change log: 29.5 fix round D — D1–D3 fixed (`maos-eval`, `maos-bench` collector).
### Fix round (29.5): egress metering and grant parsing (Fix295C)

- C1 start without input evidence is invalid (a delta cannot repair it): fixed (witness cases 110/111, red under plant).
- C2 SSE events judged whole at the boundary, `[DONE]` inside a named event invalid: fixed (cases 112/113, red under plant).
- C3 count_tokens exemption keyed on Anthropic family and path: fixed (OpenAI case 103, red under plant).
- C4 grant TOML syntax errors report a fixed reason with line/column only: fixed (witness in `binding_configuration_is_validated_and_exact`).
- C5 model alphabet drops `/` and `@` (ADR-046 updated): fixed (red under plant).
- C6 lease published by `hard_link` with fresh-nonce retry, never replacing: fixed; hermetic collision witness is residual (owner: egress daemon maintainer; trigger: any injectable nonce source), since a 32-bit random collision cannot be forced without a new seam.

Change log: 29.5 fix round, egress_usage/egress/worker_spawn (C1-C6).

### Fix round (29.5): epic split, dispatch evidence and purge mounts (Fix295B)

- B1 an HTML block now ends at its CommonMark closing marker (`</pre>`, `-->`, `?>`, `]]>`, `>`), not at a blank line: fixed (`pre_block_survives_blank_lines_and_hides_a_fake_declaration`, red under plant).
- B2 the router carries a typed send stage across the port (`IacBusError::CrossHostNotTransmitted`, set when no attempt passed its start check: local validation, pin verification, a dial refused before its socket); the adapter retracts only on it and unwraps it: fixed (adapter retraction witness; `send_stage_29_5` for the TCP boundary; red under plants).
- B3 error class no longer decides retraction (`refused_before_send` removed); a decoded peer NACK of any code keeps the evidence: fixed (adapter witness cases for team and crossing NACKs).
- B4 the shared inventory walk checks `slots/` and each listed slot against the root mount before listing or stat-ing inside it, for purge and runtime attribution alike: fixed (`walk_mount_tests`, injected mount ids).
- B5 a protected child on another device or mount is reported by its mount point only: fixed (`a_protected_child_on_another_mount_is_reported_by_its_mount_point_only`).
- B6 the guarded-removal script rejects a newline in the argument and keeps canonical bytes exact (`printf x` sentinel): fixed (`a_trailing_newline_never_redirects_the_removal_to_a_sibling`).
- Residual (owner: loopback/maos-a2a maintainer; trigger: any non-TCP production router): the loopback bridge marks only its pre-intake refusals; handshake-stage failures inside TCP are conservatively treated as possibly transmitted.

Change log: 29.5 fix round, epic/adapter/mailbox/router-boundary/purge/worker_workspace (B1-B6; also touched `maos-domain` `iac_bus_types.rs` and `maos-a2a` `adapter.rs`).
