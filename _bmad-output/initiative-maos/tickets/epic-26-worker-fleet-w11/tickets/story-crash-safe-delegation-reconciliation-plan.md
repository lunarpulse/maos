---
title: Crash-safe delegation reconciliation
type: bugfix
ticket: '2'
created: '2026-11-30'
status: in-review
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

- Host B binds the original route to the accepted frame in one transaction. A restart reconciles by the original assignment ID, preserving real verdicts (including non-success) and reporting unbound legacy evidence without guessing or re-executing. The minimal routing and deduplication metadata survives audit payload retention.
- The origin's cohort daemon must reopen its original database. Its J1 originator sees `task.orphaned`, and `j1_orphan_inbox` on restart. Host B settles only after the specific, authenticated durable reply, never an intake queue ACK. Unavailable origins, incompatible peers, and ordinary policy or pin refusals leave the obligation pending. No broad permission was added.

## Plan Change Log

- 2026-11-30: operator approved local development. Proceed on the recommended D-26-2-01 A: durable `task.orphaned` delivery to the originator, with no automatic replay. Base `040b47ef5f84838d26462caa431e83a2d2f88835`; branch `e26-2-delegation-reconciliation-2026-11-30`.
- Blocked before source edits: the pinned BMad renderer's isolated dependency resolution could not obtain `jinja2>=3.1` under `UV_OFFLINE=1`. No trusted local wheel source is configured. Supply the renderer dependencies through an authorized source; the operator does not need to repeat approval.
- Static preflight: A2A `delivered: true` acknowledges intake, not a persisted origin receipt (`crates/maos-a2a-core/src/router.rs:1703–1722`). The initiating `maos run` does not wait for completions (`crates/maos-bin/src/main.rs:5873–5926`); the local orphan constructor has no recipient host (`crates/maos-bin/src/delegation.rs:1192–1215`). The implementation must bind any recovery exchange to the original assignment and authorized peers, keep pending obligations while A is unavailable, and obtain a durable origin receipt without adding a blanket grant. No runtime witness was run.
- Resumed on operator request after successful offline BMad render from the persistent local Jinja2/MarkupSafe wheelhouse. Implement D-26-2-01 A only; no automatic replay, new blanket permissions or kernel changes.

## Review Triage Log

- Two independent static passes found and corrected nonce/canonical-address validation, originator inbox visibility, continued processing after Worker-manifest removal, retry task custody, routing-state retention, exact duplicate detection and false outbound success. Genuine outcome and pending/settled checks remain distinct.
- Post-launch witness review: replaced stdout/label-based cleanup with B's exact process-owned CID receipts and a durable `SandboxApplied` launch count after both private B processes were stopped. Final signed-T3 suite ran with no skips.
- Independent BMad v7 re-review returned changes required: gate intake until reconciliation succeeds; verify the assignment-derived durable receipt instead of a generic ACK; persist ingress recovery claims only after complete local admission; separate loopback evidence from cross-host receipts; bind inbox replay to the local host as well as spirit.
- Replace the pre-launch witness's test-subprocess acceptance cut with real receiver intake, and measure zero launches in its lifecycle journal and private launch receipts. Add negative authentication and settlement checks. See the main workspace's persistent archive `e262/review-v7.json` for all lens findings; the previous passing local run remains historical evidence, not approval.

- Repair pass moved reconciliation before intake, made origin settlement depend on the exact durable receipt, and bound live intake, recovery and inbox handling to the daemon's configured host. Legacy canonical assignments get dedupe-only records while their audit evidence still exists; those records never authorize an orphan notice. Both crash witnesses now use the real receiver and count durable launch events, with private container custody restricted to the fixture daemon incarnation.
- Resume review at `84d65f00e624cf63f9272c9af85e4e6a7d4887b6`: the archived 6/7 failure used the early liveness assertion. The rebuilt witness waits for B's journaled start marker and durable `SandboxApplied`, then checks the same CID is live and no verdict exists. The rebuilt binary and signed 7/7 receipt were verified in the persistent `dev_ws/_bmad-output/archives/local-worktree-recovery/e26-combined/` archive. The original container state was not captured; no additional 26.2 source change or rerun. Hold 10 remains open.

## Verification

Local branch check: `cargo test --locked --offline -p maos-bin --test two_host_delegation_2b --test repin_hold_19_7 -- --nocapture` with CI flags unset. The two targets reported 5 and 9 passed; two of the five returned early because signed T3 was not provisioned. The new crash witness ran: B was killed after the fixture used the production acceptance API, recovered while A was offline, then settled after both audit segments expired and A returned. Assignment `0100000000000000ba02000000000000` → origin receipt `0100000000000010ba02000000000000`; zero confirmed Worker launches. The real receiver accepted a duplicate without creating a second receipt; A reopened the inbox with a different daemon control identity. The non-success control was journaled by the fixture.

Final isolated-runner check: build `cargo test --locked --offline -p maos-bin --test two_host_delegation_2b --no-run`; run that exact executable in the Debian 13 guest with the source-matched Worker fixture and the Ed25519-attested OCI pin. **6 passed, 0 skipped**, including both crash windows and the prior duplicate control. Post-launch: one confirmed Worker (`ca3a2c926c17cc5f0eab2cafeec4f8ff9117567ece36424d74c9284f19c0d103`), no Worker outcome, restart produced no second `SandboxApplied`, one durable origin receipt. Local evidence is not a landing CI result or release-hold closure.

## Auto Run Result

**Status:** In review. `two_host_delegation_2b` passed **7/7**, no skips, on signed T3. The live pre-launch cut had zero launches; the post-launch cut had one launch and no relaunch; each settled only after the origin had one durable receipt. A genuine `not_completed:process_crash` outcome survived restart with no orphan and no relaunch. Legacy rows without a provable outgoing route are reserved against duplicate launch, not replayed or delivered as orphans.

**Landing gate:** Hosted signed-T3 matrix and committed proven-red evidence under the release proof contract. Hold 10 remains open.

Related caller checks: F4 pairing **7/7**, cohort SIGTERM with and without a Worker **2/2**, re-pin retry **9/9**.

Combined with 26.4 on `e26-2-4-signed-integration`: real-intake T3 **7/7** with no skips, F4 **7/7**, affected shutdown **9/9**, re-pin **9/9**. Logs and recovery bundle: persistent `dev_ws/_bmad-output/archives/local-worktree-recovery/e26-combined/`.

Epic exit, **once 26.1 creates it**: `cargo test -p maos-journey-test --test journey_fleet`. Not a present target, a substitute for the local witness, or an E25 prerequisite for this story.
