---
title: Crash-safe delegation reconciliation
type: bugfix
ticket: '2'
created: '2026-11-30'
status: done
baseline_revision: '040b47ef5f84838d26462caa431e83a2d2f88835'
route: full
route_source: auto
risk: medium
review: thorough
review_source: pinned
lenses_ran: [adversarial, edge-case-hunter, verification-gap]
review_loop_iteration: 1
context: []
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

Host B can accept a J1 delegation durably and stop before starting its Worker. A replay then returns `Duplicate`, leaving host A without either execution or an orphan notification. Reconcile accepted assignments at receiver boot, keyed by the original 16-byte frame ID, without requiring A to resubmit.

## Boundaries & Constraints

Epic 26 R2 only. The operator pulled 26.2 into the next bundled release: this refinement replaces the E25 retrospective preflight; it does not authorize implementation. Preserve authorization, admission, normal duplicate suppression and at-most-once launch. No change to digest replies, epic-section retries or fleet fan-out. No new xtask gate. Kernel forecast **0 lines / 0 kLoC**: file inspection puts the changes in user-space root, persistence and transport adapters and the local fixture.

## I/O & Edge-Case Matrix

| Receiver state on boot | Observable behavior |
|---|---|
| Accepted; launch provably never claimed | Resolve by the operator-selected AC1 branch. A racing replay still gets `Duplicate`, not a second launch. |
| Launch possible; no durable verdict | Do not infer non-execution. Deliver an orphan identifying the original assignment; never run it again or report success. |
| Matching real Worker outcome exists | Leave it alone, including non-success verdicts. Duplicate and subsequent boots produce no further work or orphan. |
| Orphan owed; origin temporarily absent | Retain the obligation across boots; settle only against durable origin receipt. Repeated delivery attempts have one logical effect. |

</frozen-after-approval>

## Code Map

Observed at `baseline_revision` (Rust paths below relative to `crates/`):

- `maos-bin/src/delegation.rs:665–738`: `accept_inbound` checks the address, strips destination host, calls `deliver_typed`, stops on `Duplicate`, drains the goal only on `Written`. `maos-iac/src/adapter/transparency_log.rs:211–225` exposes spirit IDs and **redacted** payload, not a replay envelope or verified return host.
- `maos-bin/src/delegation.rs:900–911,939–971`: `handle_one_inbound` passes `WorkerTask::Delegation { frame_id }` into `run_cli_wrapper_manifest`; only **after return** does `journal_inbound_outcome` persist the real label under the derived ID (`:768–807`). `maos-bin/src/worker_spawn.rs:936–964,1033–1035,1247–1271`: admission, supervision binding, then actual spawn. Neither acceptance nor binding proves execution; a missing outcome does not prove no spawn.
- `maos-bin/src/main.rs:13341–13376,13417,13642–13670`: `run_cohort_a2a_daemon` wires the host-B context and starts `serve_host_b_intake` before readiness. This is the boot interlock; the existing drain (`delegation.rs:980–999`) waits for new frames, not old rows.
- `maos-bin/src/main.rs:5873–5904`: host A records **routed**, not returned. `maos-bin/src/supervision.rs:331–344,2777–2796`: `deliver_orphan` requires a locally loaded originator; `delegation.rs:1187–1215` builds a hostless address. Neither is a J1 return channel. The 19.6 `orphan_recorded`/`dispose_orphan` decision consumes a crashed Worker's evidence in the active section loop, not a reboot (`orchestrator_root.rs` old `:742–778,:945–968` → `maos-bin/src/orchestrator_root.rs:967–982,984–1061`; caller `main.rs:6045–6058`).
- Hold provenance: historical `RELEASE-HOLDS.md:84` → `:88` → **`:90`** (live delegation row 10; archived copy `:91`). Fixture selection `maos-bin/src/worker_cli.rs:934–944`.

## Tasks & Acceptance

- [x] `crates/maos-bin/src/delegation.rs`, `crates/maos-iac/src/adapter/transparency_log.rs` — At verified host-B admission, persist original frame key and authenticated origin host/spirit with the acceptance evidence, without a second-write gap. Scope the boot scan to accepted **inbound J1** assignments across boot nonces; page it and join exact outcome IDs. For pre-upgrade rows without provable origin, retain and surface unresolved evidence rather than guessing the peer or replaying redacted input.
- [x] `crates/maos-bin/src/main.rs`, `crates/maos-bin/src/delegation.rs`, `crates/maos-a2a-core/src/router.rs` — Wire reconciliation before the first live intake on restart. For option B below, retain authorized replay input and durably claim launch **before** spawning on either path; use the same Worker admission path. In either branch, persist orphan obligations and wire a verified, correlated return to A's originator with durable receipt/deduplication. Neither a local row nor a transport ACK is delivery. Do not overwrite a real verdict with an orphan.
- [x] `crates/maos-bin/tests/two_host_delegation_2b.rs` — Add the local crash witness described below. Record the frame key, actual Worker run count and origin receipt or recovered execution; no release-hold closure on inferred delivery.

**AC1 (command): Given** a kill between `journal(Written)` and the spawn, **when** host B next boots, **then** it re-dispatches the task or delivers `task.orphaned` to the originator. Source: adjacent story `:21–25`; parent R2; `RELEASE-HOLDS.md:90`, delegation row 10.

## Implementation Notes

**Closure (2026-12-10):** Epic 26 stories 26.1-26.4 are done by operator standing delegation after a lenient subagent risk check (26.1 DONE-WITH-RISK, 26.2 DONE-WITH-RISK, 26.3 initially NOT-OK on two points then fixed/recorded: unlisted provider routes now write a typed `route_unmetered` unknown row; crash-before-observer-finish accepted as residual with revisit trigger write-ahead attempt journal story; 26.4 DONE-WITH-RISK), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward. Live Worker overlap (26.1), crash cuts (26.2), egress live legs (26.3) and quota witnesses (26.4) were NOT demonstrated: this host has no signed-T3/XFS substrate and they skip; RELEASE-HOLDS rows 10 (26.2) and 20 (26.4) stay OPEN. The epic hermetic exit `cargo test -p maos-journey-test --test journey_fleet` passes with live legs skipping (hermetic witnesses green). Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

Integrated verification is recorded in the [Epic 26 retrospective](../epic-26-worker-fleet-w11-retrospective.md#epic-summary-and-evidence-inventory).

- Host B binds the original route to the accepted frame in one transaction. A restart reconciles by the original assignment ID, preserving real verdicts (including non-success) and reporting unbound legacy evidence without guessing or re-executing. The minimal routing and deduplication metadata survives audit payload retention.
- The origin's cohort daemon must reopen its original database. Its J1 originator sees `task.orphaned`, and `j1_orphan_inbox` on restart. Host B settles only after the specific, authenticated durable reply, never an intake queue ACK. Unavailable origins, incompatible peers, and ordinary policy or pin refusals leave the obligation pending. No broad permission was added.

## Plan Change Log

- 2026-11-30: operator approved local development. Proceed on the recommended D-26-2-01 A: durable `task.orphaned` delivery to the originator, with no automatic replay. Base `040b47ef5f84838d26462caa431e83a2d2f88835`; branch `e26-2-delegation-reconciliation-2026-11-30`.
- Blocked before source edits: the pinned BMad renderer's isolated dependency resolution could not obtain `jinja2>=3.1` under `UV_OFFLINE=1`. No trusted local wheel source is configured. Supply the renderer dependencies through an authorized source; the operator does not need to repeat approval.
- Static preflight: A2A `delivered: true` acknowledges intake, not a persisted origin receipt (`crates/maos-a2a-core/src/router.rs:1703–1722`). The initiating `maos run` does not wait for completions (`crates/maos-bin/src/main.rs:5873–5926`); the local orphan constructor has no recipient host (`crates/maos-bin/src/delegation.rs:1192–1215`). The implementation must bind any recovery exchange to the original assignment and authorized peers, keep pending obligations while A is unavailable, and obtain a durable origin receipt without adding a blanket grant. No runtime witness was run.
- Resumed on operator request after successful offline BMad render from the persistent local Jinja2/MarkupSafe wheelhouse. Implement D-26-2-01 A only; no automatic replay, new blanket permissions or kernel changes.
- 2026-12-10 (reconciliation with the Epic 24/25 line): the standing "as recommended" ruling re-states D-26-2-01 A (authenticated `task.orphaned` to the original sender, no re-dispatch), identical to the 2026-11-30 ruling above, so nothing changes. Boundary carried from Epic 24.5: spent request IDs are lost on receiver restart, so an authenticated pinned sender may resubmit within its lifetime; this story reconciles an already admitted J1 frame and does not restore spent IDs. Cites re-measured against the integrated tree: live `RELEASE-HOLDS.md` row 10 `:90`, row 20 `:100`. Kernel (integrated, `kloc-check`): 22,919 tokei, 81 below the 23,000 alarm; forecast and measured +0, and the merge adds no kernel change.
- 2026-12-09 (correction round 1, after the different-family full review rejected the merge): five blocking findings fixed with host-independent in-process witnesses; D-26-2-01 A, the 24.5 digest delegation window/replay semantics and the 23.7 boot-admission behaviour are unchanged. See "Correction round 1" below. `status` stays `in-review`.
- 2026-12-09 (correction round 2, the last permitted round): three delta-review findings fixed with host-independent witnesses (dispatch evidence retracted on a pre-send router refusal; a local-consent-refused outgoing assignment is a typed refusal, never `SentCrossHost`; the J1 origin must be the configured emitter for the authenticated host); survivors are recorded residuals. See "Correction round 2" below. `status` stays `in-review`.

## Review Triage Log

- Two independent static passes found and corrected nonce/canonical-address validation, originator inbox visibility, continued processing after Worker-manifest removal, retry task custody, routing-state retention, exact duplicate detection and false outbound success. Genuine outcome and pending/settled checks remain distinct.
- Post-launch witness review: replaced stdout/label-based cleanup with B's exact process-owned CID receipts and a durable `SandboxApplied` launch count after both private B processes were stopped. Final signed-T3 suite ran with no skips.
- Independent BMad v7 re-review returned changes required: gate intake until reconciliation succeeds; verify the assignment-derived durable receipt instead of a generic ACK; persist ingress recovery claims only after complete local admission; separate loopback evidence from cross-host receipts; bind inbox replay to the local host as well as spirit.
- Replace the pre-launch witness's test-subprocess acceptance cut with real receiver intake, and measure zero launches in its lifecycle journal and private launch receipts. Add negative authentication and settlement checks. See the main workspace's persistent archive `e262/review-v7.json` for all lens findings; the previous passing local run remains historical evidence, not approval.

- Repair pass moved reconciliation before intake, made origin settlement depend on the exact durable receipt, and bound live intake, recovery and inbox handling to the daemon's configured host. Legacy canonical assignments get dedupe-only records while their audit evidence still exists; those records never authorize an orphan notice. Both crash witnesses now use the real receiver and count durable launch events, with private container custody restricted to the fixture daemon incarnation.
- Resume review at `84d65f00e624cf63f9272c9af85e4e6a7d4887b6`: the archived 6/7 failure used the early liveness assertion. The rebuilt witness waits for B's journaled start marker and durable `SandboxApplied`, then checks the same CID is live and no verdict exists. The rebuilt binary and signed 7/7 receipt were verified in the a private local evidence bundle (not part of the repository) archive. The original container state was not captured; no additional 26.2 source change or rerun. Hold 10 remains open.

### Correction round 1 (2026-12-09)

Five blocking findings from the post-merge review, each fixed with an in-process witness that was observed red with the fix removed (one mutation at a time from green, file hash restored, then rebuilt unmutated):

1. **Receipt eligibility is separate from audit intent.** The `Outgoing` row stays the audit intent and replay claim, but no longer authorizes a receipt. Host A also records recovery-only `Dispatched` evidence (id = assignment id with bit `0x08` flipped, now reserved at intake; no audit row, so emit-row counts are unchanged) only when local consent accepted the sole destination and a transport is installed, written ahead of the transport send. The receiver and the inbox scan require both rows on the same route. Witnesses: `outgoing_dispatch_evidence_requires_local_admission_and_a_transport`, `an_orphan_receipt_needs_dispatch_evidence_not_the_outgoing_row`.
2. **`real_outcome`**: a bound (route) ingress accepts only the exact typed `WorkerOutcome` association; an unbound row counts as a verdict only for legacy ingress. Witness: `an_unbound_row_on_the_outcome_id_is_not_a_genuine_verdict_for_a_bound_route`.
3. **J1 origin binding**: the sender must be the Orchestrator role with a well-formed Spirit id (`[a-z0-9][a-z0-9.-]{0,63}`, not the Worker, not a pseudo-sender) before anything is written; the boot scan also refuses to owe an orphan to a persisted unauthorized origin. Witnesses: `j1_inbound_from_an_unauthorized_origin_is_refused_before_journaling`, `a_persisted_unauthorized_origin_is_unresolved_not_owed_an_orphan`.
4. **Retry log**: the line carries the assignment id and a closed class only; an orphan NACK becomes a typed error holding only its numeric code, never the peer's message. Witnesses: `the_retry_log_line_carries_only_an_id_and_a_closed_class`, `orphan_nack_error_carries_no_peer_free_text`.
5. **One wire refusal**: every recorder refusal (missing, unbound, wrong-peer, wrong-recipient) returns the same NACK; the typed reason is logged locally. Witness: `orphan_recorder_refusals_are_indistinguishable_on_the_wire`.

Residuals recorded, not fixed: the signed-T3 live crash witnesses (zero-launch pre-spawn cut; one-launch, no-relaunch post-spawn cut) skip on this host, so they are not runtime evidence here; the 24.5 receiver-restart replay limit (spent request ids lost on restart) is unchanged. Hold 10 remains open.

### Correction round 2 (2026-12-09)

Three delta-review findings, each witnessed in-process and observed red with the fix removed (one mutation at a time from green, hashes restored, rebuilt unmutated):

1. **Dispatch evidence vs. the router's send policy.** The write-ahead `Dispatched` row is still written before the transport send (a crash after the wire write must find it), but when the router refuses with a local pre-send error (send allowlist, consent classification, cohort verdict/team, configuration) the adapter retracts that row and returns the typed refusal unchanged, so a peer allowed to send notices gets no orphan receipt for an assignment the outbound router denied. Errors that can follow a real send (transport failure, timeout, peer answers) keep the evidence. Witness: `a_router_refusal_before_send_retracts_the_dispatch_evidence`.
2. **Consent refusal is not a send.** A sole destination refused by local consent keeps its audit row and rupture but now returns `CrossHostIntentDenied { direction: Send }` instead of `Written`, so `DelegationLeg::delegate` can no longer report `SentCrossHost`. Witnesses: `outgoing_dispatch_evidence_requires_local_admission_and_a_transport`, `an_orphan_receipt_needs_dispatch_evidence_not_the_outgoing_row`.
3. **Authorized origin.** TLS binds the host, not the Spirit, so a well-formed id with a self-asserted Orchestrator role is no longer enough: the origin Spirit must equal the J1 emitter configured for the authenticated origin host (`FROM_SPIRIT`), at intake and again in the boot scan. Witnesses: `j1_inbound_from_an_unauthorized_origin_is_refused_before_journaling`, `a_persisted_unauthorized_origin_is_unresolved_not_owed_an_orphan`.

Residuals recorded, not fixed: the signed-T3 live crash witnesses skip on this host; the retraction is a synchronous in-process step, so a crash between a pre-send refusal and its retraction leaves the evidence of an unsent assignment (the same window as a crash before the wire write); the configured emitter is the single fixed Orchestrator identity, not a per-host table.

## Verification

Local branch check: `cargo test --locked --offline -p maos-bin --test two_host_delegation_2b --test repin_hold_19_7 -- --nocapture` with CI flags unset. The two targets reported 5 and 9 passed; two of the five returned early because signed T3 was not provisioned. The new crash witness ran: B was killed after the fixture used the production acceptance API, recovered while A was offline, then settled after both audit segments expired and A returned. Assignment `0100000000000000ba02000000000000` → origin receipt `0100000000000010ba02000000000000`; zero confirmed Worker launches. The real receiver accepted a duplicate without creating a second receipt; A reopened the inbox with a different daemon control identity. The non-success control was journaled by the fixture.

Final isolated-runner check: build `cargo test --locked --offline -p maos-bin --test two_host_delegation_2b --no-run`; run that exact executable in the Debian 13 guest with the source-matched Worker fixture and the Ed25519-attested OCI pin. **6 passed, 0 skipped**, including both crash windows and the prior duplicate control. Post-launch: one confirmed Worker (`ca3a2c926c17cc5f0eab2cafeec4f8ff9117567ece36424d74c9284f19c0d103`), no Worker outcome, restart produced no second `SandboxApplied`, one durable origin receipt. Local evidence is not a landing CI result or release-hold closure.

### Verification record (2026-12-06)

After the review fixes, orchestrator-observed in the local verification run (hosted CI not run): `cargo test -p maos-bin --lib delegation` passed 14, including V1–V5; `--lib worker_workspace` passed; `--test worker_workspace_19_3` passed 23, with seven quota tests skipping without the XFS substrate and therefore not providing sampler evidence. The `maos-iac approval_log_is_distinct_table` test and ticket tree check passed. The approval assertion uses the restored eleven-name closed table list; the workspace fixes include allocated-block sampling, the E2 byte-arm assertion, the `parse_lsattr` vector and the E6 non-enforcing-directory fallback.

P1 and the V1–V5 plants were not run. **RULED 2026-12-06, D-26.2-02:** P1 in an isolated signed-T3 guest now, followed by the hosted plant inside the already-approved landing dispatch; this is not permission to dispatch now. P1 is **[blocked: needs substrate]**: orchestrator-observed on 2026-12-06, this host has no XFS project-quota mount and no writable cgroup, so the plant cannot run locally. Story 26.2 remains `in-review`, not done. The 26.3 response-body visibility question is **DEFERRED until transport inspection**.

## Auto Run Result

**Status:** In review. `two_host_delegation_2b` passed **7/7**, no skips, on signed T3. The live pre-launch cut had zero launches; the post-launch cut had one launch and no relaunch; each settled only after the origin had one durable receipt. A genuine `not_completed:process_crash` outcome survived restart with no orphan and no relaunch. Legacy rows without a provable outgoing route are reserved against duplicate launch, not replayed or delivered as orphans.

**Landing gate:** Hosted signed-T3 matrix and committed proven-red evidence under the release proof contract. Hold 10 remains open.

Related caller checks: F4 pairing **7/7**, cohort SIGTERM with and without a Worker **2/2**, re-pin retry **9/9**.

Combined with 26.4 on `e26-2-4-signed-integration`: real-intake T3 **7/7** with no skips, F4 **7/7**, affected shutdown **9/9**, re-pin **9/9**. Logs and recovery bundle: a private local evidence bundle (not part of the repository).

**Local pre-push triage (26.2/26.4):** The archived `prepush` failure list contains seven `spawned_scope_17_3c` cases that lacked the required `MAOS_17_2_CGROUP_MODE`, one signed WASM test that requires writable delegated cgroup v2, and `approval_log_is_distinct_table`. On the current integration tree, `cargo nextest run --locked --offline -p maos-bin --test spawned_scope_17_3c` filtered to those seven cases, with `MAOS_17_2_CGROUP_MODE=undelegated`, passed 7/7 (archived receipt `unblock-e26-undelegated.log`, not committed). This does not validate the delegated branches. The approval-table test fix has its own 1/1 archived receipt and is present in the working tree, not in `04998a71`. Do not dispatch against that stale revision.

The `main` plan records operator approval for hosted signed-T3 and negative-proof work; no dispatch occurred. This container's cgroup mount is read-only. Do not rerun full `prepush` here or count an undelegated pass as delegated proof. Use the pre-push handoff section below for the final tree once the required environment is available. The two Holds, committed proven-red, and `prepush` exit 0 remain open; no change to `verify` or closure policy.

Epic exit, **once 26.1 creates it**: `cargo test -p maos-journey-test --test journey_fleet`. Not a present target, a substitute for the local witness, or an E25 prerequisite for this story.

## Planted-Red Vectors And Pre-Push Handoff (2026-12-06)

Status unchanged: `in-review`. Hold 10 stays open. The delegation vectors have since passed locally; P1 and V1–V5 plants remain unrun. Expectations for those plants remain `[INFERENCE]`.

### Proof-contract constraints that shape the vectors

`docs/testing/proof-contract.md` (rule and "Plants (AC7)"): one planted-red run on one image per story; at most one plant per AC by default, more only where no test can otherwise falsify the AC, each named; plants are made in place in the real tree and restored with `git checkout -- <file>`, never in a copy, worktree or second target dir. AC1 is the only AC, so **P1 below is the one plant the contract asks for**. The in-process vectors are additional negative controls that exist without a plant run; each names the one-line mutation that turns it red, so a reviewer may re-plant any one of them on a disputed finding (the contract's review re-plant rule).

### Vectors

| Id | Mutation (in place, one line) | Witness that must go red | Substrate | State |
|---|---|---|---|---|
| **P1** (the AC1 plant) | `crates/maos-bin/src/delegation.rs` `reconcile_inbound_orphans`: return `Ok(OrphanReconcileReport::default())` as its first statement (reconciliation disabled; intake and everything else unchanged) | `two_host_delegation_2b::j1_committed_assignment_survives_receiver_kill_without_a_worker_launch` and `::j1_post_launch_t3_receiver_kill_before_verdict_is_orphaned_without_second_launch`: no `task.orphaned` receipt reaches the originator after B restarts, so each bounded origin-receipt wait fails | signed T3 (isolated guest or hosted) | **NOT RUN.** Safe: the mutation turns a recovery pass off, grants nothing and touches no host resource; the witnesses are the existing bounded ones. |
| V1 | `classify_inbound`: `return Ok(())` before the `journal_delegation_orphan_row` call | `delegation::tests::a_boot_after_acceptance_without_a_verdict_owes_one_orphan_to_the_origin_and_keeps_owing_it` (`newly_owed == 1`) | in-process | test passed; plant not run |
| V2 | `classify_inbound`: make the `RealOutcome::Real` arm fall through instead of `return` | `delegation::tests::a_real_non_success_verdict_is_left_alone_across_boots`; signed `j1_sealed_non_success_verdict_survives_receiver_restart_without_orphan_or_relaunch` | in-process + signed T3 | in-process test passed; plant not run |
| V3 | `reconcile_inbound_orphans`: delete `if row.boot_nonce == current_boot { continue; }` | `delegation::tests::an_assignment_accepted_by_the_current_boot_is_not_orphaned` (a live assignment must not be orphaned) | in-process | test passed; plant not run |
| V4 | `classify_inbound`: treat the settlement `Occupancy::Match` as `Free` (never recognise a settlement) | `delegation::tests::the_obligation_survives_a_failed_delivery_and_settles_once_after_a_verified_one` | in-process | test passed; plant not run |
| V5 | `classify_inbound`: `RealOutcome::Foreign => {}` (treat a squatted outcome id as absent) | `delegation::tests::a_foreign_row_on_the_outcome_id_is_unresolved_not_orphaned` | in-process | test passed; plant not run |

Matrix rows without a safe in-process mutation, stated so nobody counts them as covered by V1–V5:

- *at-most-once launch / no replay*: the reconciler has no spawn path to mutate; "no second launch" is witnessed only by the signed post-launch cut (durable `SandboxApplied` count and the exact container id). A plant would be a feature addition (a re-dispatch), not a mutation of existing code, and is not proposed.
- *settle only against the origin's durable receipt, not a transport ACK*: the receipt verification lives in `crates/maos-a2a-core/src/router.rs`; the in-process `FakeRouter` models only success or failure of a send. The negative authentication and settlement checks stay with the signed witnesses. `[INFERENCE]` whether they falsify a "settle on ACK" mutation: no such plant has been run.

Commands (the delegation library tests passed locally; P1 remains unrun):

```
cargo test --locked --offline -p maos-bin --lib delegation::tests::
# P1, only on a signed-T3 substrate, one plant, one image; restore with git checkout -- crates/maos-bin/src/delegation.rs:
cargo test --locked --offline -p maos-bin --test two_host_delegation_2b -- --test-threads=1
```

**Operator decision D-26.2-02 — RULED 2026-12-06:** run P1 in an isolated signed-T3 guest now and the hosted plant inside the already-approved landing dispatch. The guest is the evidence class used for the earlier positive run, not the hosted image named by the contract. No plant has run; the guest run is [blocked: needs substrate] on this host. Approval for the landing dispatch is not permission to dispatch now.

### Pre-push handoff (verbatim-runnable on a writable-delegation runner)

Failing list from the recorded `prepush` receipt (exit 1, 965 s, tree `04998a71`; archived `hosted-prepush-failures.tsv`, outside the repository). The only red leg is `scoped-nextest`.

| # | Test | Why it failed | Substrate it needs |
|---|---|---|---|
| 1 | `maos-bin` `spawned_scope_17_3c::admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode` | `MAOS_17_2_CGROUP_MODE` unset (`cgroup_test_mode()` panics, `crates/maos-bin/tests/spawned_scope_17_3c.rs:400-408`) | explicit cgroup mode; `delegated` for the delegated branch |
| 2 | `…::fast_t2_crash_then_restart_orders_one_downgrade_after_crash` | same | same |
| 3 | `…::memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal` | same | same |
| 4 | `…::resource_downgrade_append_panic_follows_live_child_observer_installation` | same | same |
| 5 | `…::resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart` | same | same |
| 6 | `…::resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row` | same | same |
| 7 | `…::resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row` | same | same |
| 8 | `maos-bin` `wasm_skill_authoring_20_8` `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper` | `cli bridge sandbox refused: … declared CPU or PID cap requires a writable delegated cgroup` | **writable delegated cgroup v2** with `cpu memory pids`; no undelegated branch exists |

Tests 1–7 need only a *declared* mode (the recorded undelegated run passed 7/7 on the agent container, which proves only the undelegated branches); test 8 needs real delegation. The receipt's ninth entry, the approval-log assertion, is repaired (below). So "eight cgroup-substrate failures" is seven declaration failures plus one delegation failure.

**Repaired approval-log assertion (reversed on 2026-12-06).** `crates/maos-iac/tests/support/transparency_log_unit.rs`, `approval_log_is_distinct_table`: the earlier `count == 2` existence check was withdrawn because it could not fail independently and removed the closed-schema tripwire. The closed list is restored with the eleventh name `transparency_log_delegation_recovery`, and the repaired assertion passed in the local verification run. The change is in the working tree, **not in `04998a71`**; commit it before the final-tree run.

**Runner prerequisites (all must hold; from `scripts/run_cgroup_ceiling_17_2.py` `_validate_unit` and `_enable_positive_domain`).**

1. systemd is PID 1 and the invoking user is non-root with `sudo` for `systemd-run` (the harness creates a transient unit with `Delegate=yes`, running as that non-root user).
2. cgroup v2 is mounted at `/sys/fs/cgroup` and the unit's cgroup is exactly `/system.slice/<unit>.service`, `cgroup.type` is `domain`, controllers include `cpu memory pids`.
3. The unit user can create the `daemon` leaf and write `+cpu +memory +pids` to `cgroup.subtree_control`.
4. The checkout is the final tree (repaired assertion committed), with the repository's pinned Rust toolchain, `cargo-nextest`, and whatever `prepush`'s triggered legs require (a missing required tool is red, never a skip).
5. The shell calls `env -u CI -u GITHUB_ACTIONS` (the agent tool shell exports `CI`; `prepush` also clears both, `xtask/src/prepush.rs`, `execute`).

Not satisfiable in the agent container: its cgroup mount is read-only, it has no systemd manager and no `XDG_RUNTIME_DIR`.

Commands, from the repository root (`[INFERENCE]`: composed from the harness's argument parser; not executed here):

```
# 1. Focused: the eight failing tests in delegated mode.
env -u CI -u GITHUB_ACTIONS python3 scripts/run_cgroup_ceiling_17_2.py run \
  --mode delegated --unit maos-17-2-e26-focused --timeout 3600 -- \
  cargo nextest run --locked -p maos-bin --test spawned_scope_17_3c \
  --test wasm_skill_authoring_20_8 --no-fail-fast

# 2. The gate: the full prepush under the same delegated envelope.
env -u CI -u GITHUB_ACTIONS python3 scripts/run_cgroup_ceiling_17_2.py run \
  --mode delegated --unit maos-17-2-e26-prepush --timeout 5400 -- \
  cargo run --locked -p xtask -- prepush
```

Accept only when the log shows a `CGROUP-17-2 delegated membership=… controllers=cpu,memory,pids` line, all eight names `ok` (no `SKIP`), and `prepush` exits 0. Record exit and wall-clock here (`proof-contract.md`, "Pre-push (20-16)"). A pass under `MAOS_17_2_CGROUP_MODE=undelegated` is not delegated proof and must not be recorded as such.

### Not closed by this pass

Hosted signed-T3 matrix on the final tree; P1 run and recorded under D-26.2-02; `prepush` exit 0; a committed final tree; independent review of the vectors above; Hold 10. The in-process vectors passed locally; their plants remain unrun.

### Review closure and plant status (2026-12-06, after the independent review)

- **State of the vectors.** The orchestrator reports 14 `--lib delegation` tests passing, including V1–V5; **no plant (P1 or V1–V5) has been observed red.** A named mutation that was never executed is not a proven-red record.
- **Non-vacuity gap (V3), open:** `an_assignment_accepted_by_the_current_boot_is_not_orphaned` passes vacuously if the ingress recovery row were never written; assert `ingress_route(&iac, id)` is `Some` first. V1's "re-journals" plant shows only if row uniqueness is also broken, because the journal is idempotent on the derived id.
- **Correction:** the table added by 26.2 is one (`transparency_log_delegation_recovery`), not several.
- **Handoff command 1 above is superseded** by the CI-shaped form in the next subsection; its "no `SKIP`" acceptance cannot be checked from nextest's default output (passing tests hide stderr).

### Handoff command 1, in the shape CI uses (supersedes the focused command above)

`.github/workflows/discipline.yml` runs this binary as `run_cgroup_ceiling_17_2.py run --mode delegated … -- bash -euo pipefail -c 'cargo-nextest … --no-capture --test-threads 1 -E "binary_id(maos-bin::spawned_scope_17_3c)" 2>&1 | tee <log>; test ${PIPESTATUS[0]} -eq 0'`, then `check-log --exit-code 0 --expected-count 24 --required-test <name>…` (the workflow's `EPIC17_SPAWNED_REQUIRED_TESTS`). Read to confirm: the binary has 24 `#[tokio::test]` cases, matching the count, and the failing names are in the required list. `check-log` refuses any explicit `SKIP` line and any suite whose run count differs from the expected count, which is what makes "no skipped witness" checkable. Same shape here, from the repository root (`[INFERENCE]`: not executed):

```
env -u CI -u GITHUB_ACTIONS python3 scripts/run_cgroup_ceiling_17_2.py run \
  --mode delegated --unit maos-17-2-e26-spawned --timeout 2400 -- \
  bash -euo pipefail -c 'cargo nextest run --locked -p maos-bin --test spawned_scope_17_3c --no-capture --test-threads 1 2>&1 | tee /tmp/e26-spawned-17-3c.log; test ${PIPESTATUS[0]} -eq 0'
python3 scripts/run_cgroup_ceiling_17_2.py check-log --exit-code 0 --expected-count 24 \
  --required-test admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode \
  --required-test fast_t2_crash_then_restart_orders_one_downgrade_after_crash \
  --required-test memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal \
  --required-test resource_downgrade_append_panic_follows_live_child_observer_installation \
  --required-test resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart \
  --required-test resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row \
  --required-test resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row \
  /tmp/e26-spawned-17-3c.log

# The eighth test, same shape as the CI leg for that binary (cargo test, --nocapture):
env -u CI -u GITHUB_ACTIONS python3 scripts/run_cgroup_ceiling_17_2.py run \
  --mode delegated --unit maos-17-2-e26-wasm --timeout 1500 -- \
  bash -euo pipefail -c 'cargo test --locked -p maos-bin --test wasm_skill_authoring_20_8 -- --nocapture 2>&1 | tee /tmp/e26-wasm-20-8.log; test ${PIPESTATUS[0]} -eq 0'
python3 scripts/run_cgroup_ceiling_17_2.py check-log --exit-code 0 --expected-count 2 \
  --required-test installed_signed_manifest_journals_verified_publisher_and_rejects_tamper \
  /tmp/e26-wasm-20-8.log
```

The `--expected-count 2` for the WASM binary is `[INFERENCE]` from two `#[test]` attributes (one in `wasm_skill_authoring_20_8.rs`, one in `wasm_skill_authoring_20_8/signed.rs`); confirm it against the first run's summary line. The full `prepush` command above is unchanged. The harness forwards an allow-list of environment variables only, so a new red under the delegated envelope may be an environment artifact (`[INFERENCE]`; no `prepush` run inside that envelope is recorded).
