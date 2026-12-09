---
title: 'Crash-safe delegation reconciliation'
type: feature
ticket: 2
created: '2026-12-10'
status: ready-for-dev
baseline_revision: '8233ef9d5647ccb2a9fb25ecbce6c74b166c1deb'
route: full
route_source: pinned
risk: medium
review: full
review_source: pinned
lenses_ran: []
review_loop_iteration: 0
context: []
---

# 26.2 — Crash-safe delegation reconciliation

[Story AC1](story-crash-safe-delegation-reconciliation.md#requirements) / [epic R2](../epic-26-worker-fleet-w11.md#requirements). The 2026-11-30 pull-forward permits work now, without waiting on Epic 25. This is the story-specific boot and replay preflight. Coordinate the two implementation lanes: 26.2 owns j1 intake/recovery, 26.1 owns creation of `journey_fleet`; integrate the 26.2 case there rather than create another exit or turn test integration into a build prerequisite.

## Measured at 8233ef9d56

- Live `RELEASE-HOLDS.md` row 10: **:84 → :88 → :90** (archived copy :91; archived epic §26-2 :47–52 and sprint tracker :477 retain the original :84). This is the `j1-crosshost-2c` delegation hold, not the separate purge row numbered 10. A `Written` frame can lack an execution record and every replay then returns `Duplicate`. The row forbids claiming delegation is crash-safe or that `Duplicate` proves execution; the digest-reply ordering was already fixed. No closure at planning time.
- `crates/maos-bin/src/delegation.rs:660–725,728–749` checks the addressed Spirit/host and reserved ID space, strips destination host and calls `deliver_typed`; `Duplicate` returns before dispatch. `:900–911,939–966` joins by inbound frame ID, launches `WorkerTask::Delegation`, then journals the real completion. `:768–805` checks the derived outcome write. **A missing outcome is not proof of no spawn.** `crates/maos-bin/src/main.rs:14307–14346` boots manifest admission, then starts the host-B drain; `delegation.rs:980–999` consumes live frames, not old assignments.
- **19-6 does not apply directly.** Old `orchestrator_root.rs:742–778,945–968` → current section re-dispatch recording `:784–796`, orphan/disposition `:989–1026,1029–1064`, live caller `main.rs:6536–6572` (both under `crates/maos-bin/src/`). It requires a Worker pid, process-crash completion and live Orchestrator emitter; none exists in the pre-spawn crash window. Reuse the typed result/correlation semantics, **not** that loop or its identity: `delegation.rs:1176–1215` constructs a local, kernel-authored, consent-exempt frame with no host address. A boot service cannot impersonate the kernel or route to a remote sender by Spirit name alone. The bit-62 helper assumes small local sequence numbers; do not assume it is collision-free for peer-supplied IDs.
- Durable identity: `crates/maos-a2a-core/src/router.rs:2488` rejects a sender host inconsistent with the TLS peer. `crates/maos-iac/src/adapter/transparency_log.rs:582–599` stores Spirit IDs, pid/boot nonce and redacted payload, not an authenticated return-host binding. Do not reconstruct the principal from pid 0, the current operator, an untrusted address, a new incarnation, or a default host. [24.5 residual](../../epic-24-multi-operator-control-plane-w9/tickets/story-per-spirit-pdp-subjects-plan.md#implementation-notes) at :117: spent request IDs are lost on receiver restart; an authenticated pinned sender may re-submit within the ≤60 s lifetime. This story reconciles an already admitted j1 frame. It does not restore spent IDs or fix that independent admission replay.

## Disposition decision

| Row | Options | Evidence and recommendation | Operator ruling |
|---|---|---|---|
| D-26-2-01 | A: deliver authenticated `task.orphaned` to the original sender. B: recover an authorized assignment and re-dispatch it. | **A**. Both meet the archived AC. B needs a replayable goal, valid authority and positive proof no Worker executed; the current outcome is written only after return. A does not risk a second Worker effect or require persisting secret task input. | **A, ruled 2026-12-10** under the standing “as recommended” instruction. No re-dispatch. |

## Landing tasks

1. At authenticated host-B acceptance, bind recovery to the original frame ID, verified peer/return host, originator Spirit and addressed Worker/host. Distinguish the recovery actor from those principals; journal its true identity and typed disposition. Persist sufficient metadata atomically with the `Written` assignment, not in a later best-effort write. No goal, credentials, token bytes or unredacted payload in recovery rows, replies or logs. Keep inbox duplicates and derived-ID collisions from redirecting or replacing another principal's record.
2. Distinguish accepted/pre-spawn, execution-started (or ambiguous), recorded completion, and pending/acknowledged orphan. Durably record the transition out of pre-spawn **before** the external spawn, and never infer successful completion from a claim. On boot scan durable pending work after admission but before serving competing j1 work. Serialize recovery with live intake; neither `RepairOnly` nor unavailable policy is authority for an effect. Never re-spawn on unknown state. For older unbound or inconsistent rows that cannot be securely correlated, surface a typed unresolved condition, no guessed destination, execution claim or silent success. Do not relabel a live/completed Worker as never started.
3. Send the orphan over an authenticated, authorized return path to the bound host **and** Spirit, correlated to the original assignment. Use a stable, collision-checked notification identity, durable pending delivery and recipient-side deduplication/receipt for this disposition. Lost receipt or unavailable route leaves a retryable pending disposition; transport ACK, local journal insert and general `Duplicate` are not proof of observation by the originator. Retrying after a second crash must not duplicate the originator-visible disposition or suppress an undelivered one. Keep the regular digest-reply and normal completion paths unchanged.
4. Exercise the actual receiver boot using durable stores, authenticated hermetic peers and a fixture Worker invocation counter. Synchronize on committed `Written` **before** spawn, kill the receiver process, reopen its store and boot without resending the assignment. Observe exactly the authenticated originator's typed orphan joined to the original frame, correct durable actors, and zero Worker executions. Repeat boot/replay; use a completed assignment as a control (one normal execution/outcome, no orphan). Demonstrate the old path fails this witness. No external service, sleep-based cut, new dependency, feature, WIT or xtask gate.

### Plant batch (4 total; cap 8)

| Plant | Fault inserted | Observation that must fail |
|---|---|---|
| AC1 | Bypass boot reconciliation after the synchronized kill. | Host A receives no orphan for the committed frame; a `Duplicate` or a local row cannot pass. |
| Attribution | Substitute a different authenticated host with the same Spirit name in the return binding. | No disposition may reach that host; claimant, target and actual recovery actor in durable rows must match the verified identities. |
| Replay/receipt loss | Mark delivered before originator receipt, then interrupt delivery and reboot. | Pending orphan must eventually reach A once. Also drop the ACK after A observes it and reboot B; no second visible orphan or Worker effect. |
| Execution ambiguity | Treat missing outcome alone as a pre-spawn assignment on a fixture with durable start evidence. | No second spawn, invented pre-spawn verdict or successful completion; retain typed evidence of the unresolved execution. |

Run the batch once, isolate faults, record red observations and restored green controls. Add the case to 26.1's sole exit, `cargo test -p maos-journey-test --test journey_fleet`. The target's absence is not a pass. Only after the witness passes update **live** RELEASE-HOLDS row 10 with the exact evidence and residuals; leave archived snapshots frozen. Do not replace the hold with an exactly-once or all-receiver-replay claim.

## Budget, review and handoff

- Prebuilt `check-kernel-baseline --json` passed: 29,326 physical lines. `kloc-check --json` passed: 22,919 kernel tokei, aggregate 269,314. **Kernel forecast +0** (22,919 → 22,919; 81 below 23,000 alarm, 24,000 ceiling). Method: read the receiver, boot loop, journal and existing orphan frame code above; all changes are in host composition, durable journal and external tests. Forecast, not a pin: +0.25–0.60 KLOC production outside kernel for journal/scan, dispatch/receipt and boot integration; test fixtures separate. Do not build a kernel prototype. At landing remeasure both gates; check `scripts/repin.py --check`; if a kernel pin actually changes below alarm, apply `scripts/repin.py`, record HISTORY and refresh the 25.1 I9 scan/manifest binding in the same commit. Do not refresh an unchanged pin or raise the alarm.
- **Full review**, one different-family reviewer, at most two correction rounds (decision 5). Block only unauthorized read/effect, wrong or missing actor in a durable row, secret in response/log/row, unknown-state fail-open, or duplicated/lost effect without typed evidence. Compare one full `cargo test -p maos-bin --no-fail-fast` run per story against `spawned_scope_17_3c` and `wasm_skill_authoring_20_8`; separately track the known `maos-a2a-core` `manifest_refusal_wire_23_7::denial_releases_the_shared_gate_before_the_slow_rejected_journal_append` red, not as a maos-bin failure. Record exact landing revision, observed results and remaining limits. Build stops at `built`; only a subsequent operator delegation may accept `done`.
