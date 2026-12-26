---
title: "Epic 43 Durable tasks and checked ordering — technical design"
template: arch-epic
version: 0.4.0
status: proposed
created: "2026-12-24"
companions: [contract.yaml]
sources:
  - ../epic-43-durable-tasks-and-checked-ordering.md
  - ../../../initiative-proven-composable-host.md
  - ../../../prd-proven-composable-host/prd-proven-composable-host.md
  - ../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - ../../../solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
  - ../../epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - ../../epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
---

# Durable tasks and checked ordering: technical design

Winston's design for [the epic](../epic-43-durable-tasks-and-checked-ordering.md); [contract.yaml](contract.yaml) holds the shapes. The binding parents are spine AD-8, AD-9, AD-10 and AD-11 and E36's `maos.e36.seams` v1.4.2. Five operator decisions (OD-1 to OD-5 in the epic) were decided by the operator on 2026-12-24, each as recommended; everything else is decided here with its reason. E36 contract v1.4.2 is the current one. Nothing is built. Every line reference is to code opened on 2026-12-24; tool facts carry the date they were read.

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| Task id is the frame id | `pump` turns the task id into the 16 bytes passed to the runner (`directed_task.rs:1012-1098`); `run_turn` uses them as the `TaskAssign` `frame_id` and treats any successful `deliver_typed` as dispatched (`installed_spirits.rs:497-562`). The router delivers only when its row write returns `Written`; a repeated frame id returns `Duplicate` and delivers nothing (`maos-iac/src/adapter.rs:1209-1238`; duplicate check `transparency_log.rs:1797-1799`). | A retry that reuses the task id waits for a reply to work never sent. Each attempt needs its own id. |
| Task text in the log | `run_turn` puts the text in `TaskAssign.goal` (`installed_spirits.rs:539-547`); the router serialises the whole payload into the row (`adapter.rs:1018-1035`). The only filter is secret-pattern redaction (`transparency_log.rs:1779`; `redaction.rs:27-57`). `RELEASE-HOLDS.md` row B6 (line 148) already records that the `TaskAssign` row holds the text. | Redacting the accept row is not enough. Assignment and reply rows need metadata-only projections. |
| The answer in the log | Native Mira writes `{"TaskComplete":{"result":answer}}` to a `task.reply` row (`native_task.rs:262-282`); restart rebuilds a task's result from that row (`directed_task.rs:1364-1385`, `1506-1565`). | The answer must move to the sealed store and leave the row. |
| Two terminal paths | `finish` lets a kernel halt win even when the Spirit replied (`directed_task.rs:1139-1149`); a task that gave no answer writes a terminal row before `publish` makes it visible (`:1215-1232`); read-back prefers the terminal row, then the reply row, then the orphan row, else `interrupted` (`:1506-1565`). A completed task writes no terminal row. The halt registry is in memory (`maos-kernel-core/src/halt/mod.rs:101-110`). | A kill after the reply and the halt but before the terminal row restarts as `completed`; a kill after a terminal row can publish twice. |
| Success witness, not a `Result` | `write_row` binds the insert's `LogBeforeDeliver<()>` to `let _` (`directed_task.rs:1299-1310`); `write_key` binds it to `_witness` (`:1443`); `write_accepted` returns `Ok(())` (`:1620-1623`). The insert itself panics on a SQLite failure (`transparency_log.rs:1725-1761`), so a failure never reaches the `Ok`. A fallible core exists (`:1765`). | The panic path stays for every existing writer (I2). The new append-once API is a separate fallible method over the fallible core. |
| Replay checked too early | `admit` looks up a replay for `ask` after the decision row and before acceptance, passing principal, Spirit and key, not the candidate text (`operator_door.rs:3864-3876`); `replayed_ask` needs the first operation id and returns `ReceiptMissing` if its completion row never landed (`:3745-3795`). The key is an unsalted SHA-256 of actor, Spirit and key (`directed_task.rs:323-332`) written as the completion row's correlation (`operator_door.rs:4119-4160`). | A store-only fix would replay changed text or fail an identical retry for good. The store checks the fingerprint inside its transaction, keeps the original operation id, and no new row carries the key hash. |
| Peer message id | `accept_peer` deduplicates a `messageId` in memory only (`directed_task.rs:711-760`, called from `a2a_authority.rs:180`). | Becomes a store scope. |
| Recovery has no home | The registry is built only when a door exists and installed manifests are non-empty (`main.rs:5261-5278`), or lazily when the first native runner registers (`main.rs:7345-7372`). Neither runs when yesterday's target is gone. | The store opens and recovery runs once, unconditionally, before either site. |
| Rotation | `delete_sealed_prefix` removes the live prefix (`rotation.rs:837,938`); expiry deletes the segment's sealed-id rows (`rotation.rs:1110`), so a frame-id guard does not survive expiry. The rotation trigger counts used pages (`rotation.rs:660-671`); E36 subtracts a tracked byte counter (`E36 contract.yaml:192`). | Append-once needs its own permanent claim, modelled on `transparency_log_apply_completion` (`transparency_log.rs:776-795`), and its bytes must be in E36's counter. |
| Sealing | `seal_at_rest` is an envelope seal with a fixed associated-data constant (`maos-secrets/src/lib.rs:485-520,560`). `seal_at_rest_opt(None, …)` and `seal_row_at_rest` with the KMS off both return plaintext (`lib.rs:526-536`; `enterprise_identity.rs:462-466`). | Use `seal_at_rest` directly; add a variant that binds associated data; a default Host has no KMS, so a local master key is required. |
| Policy | `Cargo.lock:540-544` pins Cedar 4.11.2; SymCC 0.10.0 requires exactly 4.16.0 (its manifest, read 2026-12-24). Runtime evaluation passes `Entities::empty()` (`operator_policy.rs:142`). Boot reads the configured file (`operator_wiring.rs:165-181,284-312`); there is no stored approved snapshot. | One Cedar version for runtime and proof; symbolic environment constrained to what the runtime can build; an approved snapshot. |

## 2. Decisions made here

| Decision | Reason |
|---|---|
| **Store is the only writer of task, key and message-id records and the only terminal authority** (AD-9). Log rows are evidence and are written after the store commits. | Two authorities is the defect in section 1. |
| **Task id and attempt id are different identities.** The attempt id is the assignment `frame_id`, the reply correlation and the `turn:` ledger key; it is committed before dispatch and never reused. `terminalize` names the current attempt. | The router's own duplicate rule makes a reused id undeliverable; the mailbox already refuses another attempt's reply (`mailbox.rs:283-300`), and the store must refuse another attempt's proposal. |
| **Dispatch possibility is a store marker committed before delivery.** Recovery reads the store, never the log. | Expiry deletes the log evidence (`rotation.rs:1090-1113`) and a restored log can lose it; the store is the authority on whether delivery may have happened. |
| **Recovery never produces `completed` or `halted`.** It re-runs a task or fails it. | The answer and the halt exist durably only through the terminal commit. |
| **The only re-runnable class is work that provably cannot call inference.** `native.mira.peer_signal` is a peer text that parses as an `AnomalySignal` before inference is considered (`spirits/mira/src/task.rs:343-346`); a re-run is given no inference port. Free text reaches `port.complete` (`task.rs:347-371`) and can bill a provider call, so it is `unknown`. | The earlier "peer turn has no side effect" ignored inference spend and a second provider call (`native_task.rs:253-263` passes the port). |
| **Replay safety needs two keys.** A runner declares what its class does for this input; the operator lists the class ids it permits. No installed Spirit has a field to receive an effect key, so none can be effect-keyed. | The code knows effects; the operator owns authority. |
| **`requires_assertion` is persisted; recovery never changes the acting principal.** A task accepted with an assertion fails `assertion_not_replayable` before any recovered dispatch, the first included. A task accepted without one ran under the environment identity (`assertion_supply.rs:3-8,62-75`) the first time too, so recovery does not change who acts. | Assertions are never stored, and a restart must not quietly substitute the environment's identity for the operator's. |
| **The caller-facing result is the redacted text and is separate from the audit row.** The stored result is the answer passed through the same redaction policy the log used; an A2A peer never receives the raw answer (`directed_task.rs:1147-1161`). | Sealing the raw answer and copying it into the peer artifact (`a2a_view.rs:80-89`) would widen what peers see. |
| **A live task's key mapping never expires; the replay window (7 days, `[host.tasks].replay_window_days`) starts at the terminal commit.** It is published in the door answer and GET, in the A2A task view metadata and in the claim rows; a key retried after it is a new request, as published. Result retention is 30 days and the Host refuses a window longer than retention. | No client epoch exists to tell a stale retry from new intent, so expiring a running task's key would change the claim. |
| **No client epoch.** Neither client carries one and E39 is not built. Legacy keys still in the live log are imported with an unchecked fingerprint; keys rotated away are lost and disclosed. | An epoch nobody can speak is not a control. |
| **One claim-retirement rule with a byte budget** (section 6). | Permanent claims grow forever, and deleting them naively breaks restore detection. |
| **Downgrade is unsupported and not prevented**; detection is limited to surviving log evidence and disclosed. | No mechanism makes an old executable open the new store (E36 says the same of its guard), and a row that rotated away is never seen. |
| **Cedar moves to the version SymCC requires; symcc and cvc5 run in an out-of-process tool.** Decided: OD-5 A (operator, 2026-12-24). | One semantics; no solver in the Host's closure. |
| **The first policy baseline is provisioned by a local offline command, `maos policy approve`,** not a door verb: it needs no door policy, so it cannot circularly depend on one, and it enables no ordinary command. | On an unprovisioned Host every door command is refused (`operator_wiring.rs:172-183`), so a door verb cannot bootstrap itself, and a supplied file is activated before analysis. |
| **The report is a release subject under the release key**, not an evidence-key signature. | E36 v1.4.2's evidence key signs only checkpoints, receipts and bundle indexes and refuses cross-use; its release verifier checks classified subjects and signed sums. |
| **Policy cases are not in the frozen crash fixture.** | The policy gate is not a graded key result. |


## 3. Identities and the measurement

A task has a stable `task_id`. Each dispatch has an `attempt_id`. Acceptance records the `operation_id` of the door call, a keyed `scoped_key_digest` and a keyed `request_fingerprint` (HMAC with a key derived from the store's master key; the fingerprint covers origin, actor, Spirit and text, not the assertion). Shapes are in `contract.yaml` `identities`.

**OKR-7 denominator.** It is the set of committed task ids, read from the store ledger by the evaluator, whatever any caller saw. A commit whose acknowledgement was lost, with or without a retry, is in it. Acknowledged ids are reported beside it, never instead of it. The evaluator also holds each case's declared set of committed logical tasks and requires the two sets equal; it then requires the committed set to equal the set of ids with exactly one permitted terminal outcome. A committed id with no outcome, two outcomes, or an acknowledged id missing from the ledger fails the run. An empty set fails. Counts are never compared in place of sets.

## 4. Seam C1: the store, sealing and acceptance

`maos-task-store` is a new crate outside the kernel. Its opener is the AD-8 helper: WAL, `synchronous=FULL` verified, mode 0600, one writer, and a durable fence that makes the next open refuse after a failed commit, fsync, directory sync or `synchronous` check. The Host holds a lifetime flock on the store file; that flock is ownership, not a task or audit lock. The helper exposes crash points only under the cargo feature `crash-points`; a release check fails if the shipped binary contains any.

Tables (`contract.yaml` `store.tables`): `meta`, `task` (with `requires_assertion`, `class_id`, `current_attempt`, `replay_until_ns` and the claim-retirement markers), `idem`, `attempt`, `ledger`, `task_key`, `tombstone`. The store refuses acceptance at `max_store_bytes` (default 1 GiB); ledger rows are pruned with the task row at result retention after folding into a count-and-digest summary. Stored task states are `accepted`, `running`, `completed`, `failed`, `halted`, `orphaned`. `interrupted` is a recovery observation held in memory and in an attempt's end code; it is never stored and never shown. Callers still see `queued` for `accepted`.

The accept transaction is `BEGIN IMMEDIATE` and writes the task row, its per-task wrapped data key, the scoped key mapping, the request fingerprint, the operation id and the ledger entry together, after checking the scoped key (the new digest and, for imported rows, the legacy digest), the fingerprint and the quotas, which are counted from non-terminal rows inside the same transaction so they cannot drift from the store. Commit and verified durability precede any acknowledgement. Concurrent identical requests serialise on the write lock: the second sees the first's committed row and gets the original task. A different request under the same scoped key is a typed conflict. An unreadable store, a failed seal or an exhausted store refuses; absence is never inferred. No key means a fresh task; a client that retries after a lost acknowledgement then creates another, and the design says so.

**Sealing.** Request text and results are sealed with `seal_at_rest`, one data key per task, wrapped by the enterprise KMS when configured and healthy and otherwise by `LocalMasterKeyKms` over a 32-byte master key created at first open and held in the Host secret store. The sealing call is `seal_at_rest` itself, never the optional variants that pass plaintext through. 43.2 adds a variant that binds the task id, kind and schema version as associated data (today's constant lets a ciphertext move between rows), and selects where the master key lives from the stores at `lib.rs:61-430`; that selection and its availability on every supported install are not verified. No key port, an unhealthy port or an unreadable key refuses acceptance. Request text is nulled in the terminal transaction. Assertions and bearer credentials are never stored.

**Lock rule.** The lifetime flock is held throughout and is exempt. The task transaction and any short-lived task mutex are never held while taking the E36 rotation gate, erasure holds, adapter mutex or log write transaction, and no flock is awaited while holding any of them. The store's erasure and E36's erasure flock are separate locks; E36's order (`writer_interlock.lock_order`, `E36 contract.yaml:774-781`) is untouched.

## 5. Seam C2: intake and migration

There is one accept path. `DirectedTasks::accept_as` calls `TaskStore::accept`; the in-memory key map, the per-task live record, the finished queue and the "accepted" flag are removed. Queues hold ids only.

**Door.** `admit` writes its decision row and no longer looks up a replay for `ask` (`operator_door.rs:3864-3876`). The ask handler calls `accept_admitted` with the operation id (`:3495-3510`). A replay returns the original task and the original operation id. `replayed_ask` reconciles the receipt by that id, by the exact intent `operator.ask.<id>:completed`. If the original operation is still appending its row, the answer is the existing retryable `ask_receipt_pending`. If it is not pending and never wrote its row (the daemon died), the retry's own completion row is written, names the original operation and satisfies the rule that a client which saw an answer can find a row; the retry succeeds. `ReceiptMissing` stays only for the retry's own failed row write. New completion rows carry no replay-key correlation, so the unsalted key hash stops appearing in new rows.

**A2A.** `accept_peer` uses the `(a2a, peer, spirit, messageId)` scope with the same fingerprint rule. Consent, quotas and the rule that a peer task carries no assertion are unchanged. A changed body under a known message id is a typed conflict in the error class `a2a_authority.rs` already uses for a rejected send.

**Opening once.** The Host opens the store, runs reconciliation (section 8) and builds the registry at one point in boot, before the conditional at `main.rs:5261-5278`, whether or not a door, installed manifests or a native runner exist. Both existing sites then only call `register`. Intake opens after pass 1 of recovery.

**Migration.** On first start the store is created, `store_id` is written to the sidecar marker (and, once 43.4 lands, to the log as the `store_opened` claim), and the live log is scanned once for `task.<id>:accepted` rows. Each becomes a task row: terminal state by the old rule (terminal row, else reply row, else orphan row), else failed `legacy_interrupted`; retained results are copied into `sealed_result`; retained door key rows become `idem` rows with the legacy digest and no fingerprint. The log keeps its historic rows unchanged (C10). The scan position is stored; every later start scans forward from it, so a task an old binary accepted after cutover is imported as failed `legacy_interrupted` and reported as `legacy_writer_detected`. A kill mid-import repeats safely (rows insert by task id). A marker that says a store existed while none is present fences; it never creates an empty one.

## 6. Seam C3: the log

**Append-once.** A new fallible adapter method, over the fallible core at `transparency_log.rs:1765`, takes the rotation gate and one `IMMEDIATE` transaction and inserts the frame row and a claim in `transparency_log_task_events (task_id, event_kind, frame_id, committed_ns)`. The claim table is modelled on `transparency_log_apply_completion` (immutable by trigger, independent of row retention), not on the sealed-id table, whose rows go when a segment expires. The frame id is a deterministic function of `(task_id, event_kind)`. Event kinds: `accepted`, `terminal`, `store_opened`, `halt_resolved`. The method returns `Written` or `AlreadyExists(original frame id)` and never panics; the existing panicking writers are unchanged. It uses `open_log_connection` with `maos_tlog_writer()`, no `INSERT OR REPLACE`, no direct segment write. Its `BEFORE DELETE` trigger aborts unless the writer function is registered, so only the retirement path deletes.

**Dispatch evidence is in the store, not the log.** `attempt.dispatch_possible` is set by `mark_dispatching`, its own store transaction committed and synced before the router or `handle_task` is called. Recovery reads only the store, so segment expiry cannot make a dispatched attempt look never sent (`rotation.rs:1090-1113`) and a log restored alone to before the assignment row cannot authorise a second delivery (K37). No dispatch row or claim exists in the log; the assignment row is evidence only.

**After expiry.** A row sealed and then expired is gone from the live log. The claim and E36's expiry receipt remain. The tests assert one insert before rotation, then no new insert, a claim naming the original frame id and the expiry evidence; they never assert the expired row is readable. An unsafe installed task dispatched before its segment expired restarts to a failure, not a retry (K33).

**Claim retirement.** One rule covers every claim kind. When a task is terminal, `terminal_logged` is 1 and `replay_until_ns` has passed: (1) a store transaction sets `claims_retiring`; (2) one log transaction deletes the task's claims, decrements `tlog_state.store_bytes` by their bytes plus 48 per row and writes a `task.<id>:claims_retired` metadata row; (3) a store transaction sets `claims_retired`. Each step is idempotent and recovery repeats whichever is pending (K36). The restore fence condition is `acceptance_logged = 1`, not retired, not retiring and no claim, so a healthy day-eight reboot never fences. Claims count in `store_bytes` from insert (`E36 contract.yaml:192`), so the page-count trigger at `rotation.rs:660-671` never reads them as live data, and they leave it on deletion. Budget: claims exist only for non-terminal tasks and tasks inside terminal plus window, at most four per task at about 100 bytes; `max_store_bytes` and retention bound the task count. 43.4 therefore follows E36's 36.2A and 36.2D.

**Content.** Rows carry task id, Spirit id, origin, actor (erasure-sensitive, in E36's salted body), state, reason code and halt id. No text, result or assertion.

**Projection of assignment and reply rows.** For a directed-task assignment and its reply the router writes a metadata projection (attempt id, kind, byte length, scope count) instead of the serialised payload; the delivered frame is unchanged. The projection is selected by a trusted argument, not by content: `deliver_typed(frame, pid, token)` carries no task label or attempt today (`adapter.rs:743-755`; `installed_spirits.rs:556-563`), so 43.7 adds a `DirectedTaskDelivery {task_id, attempt_id}` parameter to `deliver_typed_inner` and to the scheduled write path (`drr_scheduler.submit_correlated` into `insert_routed_frame_correlated`, `adapter.rs:1180-1200`). The router checks that the frame id equals the attempt id, the kind is `TaskAssign` and the sender is the shell pseudo-address, else refuses. Only `run_turn` with `ReplyLabel::Task` builds it; every other caller passes none. `ReplyLabel::Shell` goes through the same pseudo-address and the same `run_turn` (`installed_spirits.rs:349-355,497-525,587-599`; `mailbox.rs:360-378`) and is not changed (a test covers the direct and the scheduled path). A payload the projection cannot describe refuses the write, so nothing is delivered. Native Mira writes `{len}`. Delegation and Spirit-to-Spirit frames are not changed. The projection is separate from the caller-facing result: peers still receive exactly the redacted text they get today. 43.7 lists every reader of the old row shapes (the FR4 classifier `maos-audit/src/fr4_classifier.rs:718`, `maos-bin/tests/a2a_listener_23_5.rs`, the other `TaskHost` implementers) and migrates them in the same story; that list is not yet verified.

**Order.** Store commit, then acceptance row, then marker, then queue; attempt commit, then the store marker, then the assignment row, then delivery.

## 7. Seam C4: attempts, delivery and the terminal commit

`begin_attempt` commits attempt `n+1` with a fresh id, sets `current_attempt` and `running`; then `mark_dispatching` commits and syncs `dispatch_possible` (section 6); only then does delivery begin. `TaskRunner::run` receives the attempt context (task id, attempt id, effect key, class); `TaskRunner::class_for(input)` declares the class for this input. The reply route and `turn:` ledger entry are keyed by the attempt id, so `orphan_row` looks for the attempt.

There are two conditional updates and no other route to a terminal state. `fail_unstarted(task_id, reason)` is `WHERE state = accepted`; because `running` holds exactly while an attempt is active, `accepted` means no active attempt. It ends a task that never started (`spirit_unloaded`, `spirit_quarantined`, `assertion_not_replayable`, `accept_audit_unavailable`) without inventing an attempt. `terminalize(task_id, attempt_id, proposal)` is `WHERE state = running AND current_attempt = :attempt_id AND erasing = 0`. It returns `Won`, `AlreadyTerminal(existing)` or `StaleAttempt`. A delayed proposal from attempt 1 cannot finish a task whose attempt 2 is running; both a late wire reply (refused by the mailbox) and a stale store proposal (refused here) are injected (K34). The pure precedence function gives: a halt recorded on the target since the attempt began; else the answer the runner returned in this process; else the orphan row for the attempt; else the runner's typed failure. It runs once, on the evidence in memory at commit time. The same transaction writes state, reason, halt, the sealed result (the answer passed through the log's redaction policy, never the raw answer), the attempt end, `terminal_logged = 0`, `replay_until_ns` and the ledger code. `publish` reads the committed row, refreshes caches and wakes waiters; calling it twice does nothing more. The terminal audit row is written afterwards by append-once and then `terminal_logged = 1`. A stop during shutdown leaves the task `running`; recovery classifies it.

GET, A2A `tasks/get`, `list_for_peer`, `replay_of` and the pump all call `TaskStore::view`. The `TaskHost` read-back methods are removed, and `TaskState::Interrupted` with its arms in `a2a_view.rs:62-75` goes with them, so a peer is never told a recovering task failed; the peer artifact receives only the stored redacted text.

**What a caller sees.** No path gives a directed-task client an answer before terminal publication: `run_turn` returns to the pump, and a blocking A2A send reads the sent task, waits and reads again (`installed_spirits.rs:552-563`; `a2a_listener.rs:796-836`). A reply delivered to the pump is not an answer delivered to the client. The suite asserts from outside the process, in K12, K15 and K17, that no caller sees a terminal answer before the commit and that an answer already seen survives the restart unchanged. Recovery never synthesizes `completed` or `halted`.

## 8. Seam C5: recovery

Recovery is two passes, once per boot, independent of what runners exist.

**Pass 1** runs after the store opens, with no runner registered and before any intake. (a) For each task with `acceptance_logged = 0`: append-once the acceptance row, then set the marker. (b) For each terminal task with `terminal_logged = 0`: the same for the terminal row. (c) Resume any pending claim retirement. (d) For each non-terminal task whose `requires_assertion` is set: fail it `assertion_not_replayable` (`fail_unstarted` if no attempt is active, else `terminalize`) before any dispatch, the first included, because no assertion is stored. (e) For each `running` task: read the latest attempt's `dispatch_possible`. Zero: mark the attempt abandoned and leave the task `accepted`; a new attempt will begin, whatever the class (K08, K32). One: mark the attempt interrupted; if the task's persisted class is declared safe for this input and listed by the operator, claimed dispatches are below `max_dispatches` and the retry rechecks pass, return the task to `accepted` and re-run it with no inference port; otherwise fail it `interrupted_effect_unknown` (the limit reached: `retry_exhausted`). Recovery reads the store only: whether a reply row existed is not consulted, so a task killed after its reply was journaled and before its terminal commit fails `interrupted_effect_unknown` like any other possibly dispatched unsafe task. (f) Scan the live log for tasks an old binary accepted, importing each with its surviving legacy outcome.

**Pass 2** (`boot_complete`) is called once at the end of boot composition, after the last `register`, whether zero, one or many runners were configured. It fails every still-`accepted` task whose Spirit has no runner as `spirit_unloaded`, through `fail_unstarted`.

A retry re-checks authorisation, quarantine, budget, approvals and halt state through the normal paths and never reuses a stored assertion. Tasks are handled in acceptance order within the existing quotas. Re-running recovery is a no-op.

## 9. Crash matrix

One row per crash point. "On disk" is the durable state at the kill. "Caller" is what the caller sees. The mandatory cases follow the OD-1 B and OD-2 B rulings (operator, 2026-12-24) and are selected before the freeze. Case ids `Knn` are in the frozen fixture and `contract.yaml` `crash_points`; each test name is `task_crash::<name>` in `crates/maos-eval/tests/task_crash.rs` (planned). "Safe" means a class the runner declares and the operator lists; "unsafe" means any other.

| Id | Kill point | On disk | Restart does | Caller sees | Test |
|---|---|---|---|---|---|
| K01 | Before store commit | decision row only; no task | nothing | no acknowledgement; a retry is a first request | `k01_kill_before_store_commit` |
| K02 | Uncertain commit or fsync (fault) | unknown; fence written | refuses to open until an operator clears the fence, then reads what committed | typed `task_store_fenced`; nothing runs | `k02_ambiguous_accept_commit_fences` |
| K03 | After commit, before acceptance row | task `accepted`, marker 0; no row, no claim | pass 1 appends the row, sets the marker, queues | none; a keyed retry gets the original; an unkeyed retry makes a second task (counted, disclosed) | `k03_kill_after_store_commit_before_acceptance_row` |
| K04 | Inside the log append transaction | as K03; no partial claim | as K03 | as K03 | `k04_kill_inside_acceptance_append` |
| K05 | After row commit, before marker | marker 0; row and claim exist | append-once returns `AlreadyExists`; sets marker; one row | as K03 | `k05_kill_after_acceptance_row_before_marker` |
| K06 | After marker, before queue or answer | marker 1; no attempt | queues the task | as K03 | `k06_kill_after_marker_before_enqueue` |
| K07 | After the acknowledgement is written, before the enqueue wakes the pump (the hook stops the process there, so no attempt can have started) | marker 1; no attempt (queue was memory) | queues the task | ack, then a terminal state on GET | `k07_kill_after_acknowledgement` |
| K08 | After attempt row, before the dispatch marker | attempt prepared; `dispatch_possible` 0 | abandon, begin a new attempt, any class | ack, then the normal outcome | `k08_kill_after_attempt_row_before_dispatch_marker` |
| K09 | After the dispatch marker, before start; native signal task (`native.mira.peer_signal`, class listed) | attempt 1 marked; nothing ran | marker set: re-run; attempt 2 has a new id and no inference port | ack, then `completed`; the inference port was never called; one run | `k09_native_signal_task_killed_after_claim_is_rerun_once_without_inference` |
| K10 | After the dispatch marker, before delivery; installed Spirit (class `unknown`) | attempt 1 marked, assignment row maybe | marker set, class unknown: fail `interrupted_effect_unknown` | ack, then `failed`; no delivery | `k10_installed_task_killed_after_claim_fails` |
| K11 | Mid turn | attempt marked; Spirit running | by class as K09 and K10; no effect receiver applies (an installed Spirit has no effect-key field and a peer signal task has no effect), so deliveries are counted at the runner | as K09 or K10 | `k11_kill_mid_turn_by_class` |
| K12 | After reply row, before terminal commit (two variants) | claimed; reply row holds length only; answer lost | signal variant: re-run once; unsafe variant: fail `interrupted_effect_unknown` | `completed` after re-run, or `failed`; no caller saw an answer before the commit | `k12_kill_after_reply_row_before_terminal` |
| K13 | Reply and halt in memory, before terminal commit; operator turn (unsafe class) | as K12; halt only in the memory registry | fail `interrupted_effect_unknown`; never `completed`; the lost halt is a stated limit | `failed`, never `completed` | `k13_unsafe_turn_halt_and_reply_then_kill_never_completed` |
| K14 | Uncertain terminal commit (fault) | unknown; fence | as K02 | typed fence | `k14_ambiguous_terminal_commit_fences` |
| K15 | After terminal commit, before terminal row (three variants: the committed outcome is `completed`, `halted` or `failed`) | terminal; `terminal_logged` 0 | pass 1 appends the terminal row; no execution | same outcome as before the kill | `k15_kill_after_terminal_commit_before_terminal_row` |
| K16 | After terminal row, before marker | terminal; row and claim exist | `AlreadyExists`; sets marker | same outcome | `k16_kill_after_terminal_row_before_marker` |
| K17 | After marker, before publication | fully committed | reads the store; publishes once | same outcome, peers see one terminal | `k17_kill_after_terminal_before_publication` |
| K18 | Inside recovery | mix of the above | a second pass finishes; a third changes nothing | each task one outcome | `k18_kill_inside_recovery_then_recover_twice` |
| K19 | Rotation and segment expiry between kill and restart | acceptance row sealed then expired; claim remains | `AlreadyExists`; no second row | as K03 | `k19_rotation_and_expiry_between_kill_and_restart` |
| K20 | Two identical keyed requests across a K03 kill | one committed task | one task | both callers get the same id | `k20_concurrent_identical_requests_across_a_kill` |
| K21 | After the second dispatch marker commits | attempts 1 and 2 both marked | `dispatches >= max_dispatches`: fail `retry_exhausted` | `failed` `retry_exhausted` | `k21_second_marked_dispatch_exhausts_retries` |
| K22 | Restart with no runner for the target (installed-only, native-only, none configured); setup: killed at `accept.after_marker`, so the task has no attempt | task `accepted` for a Spirit not registered | pass 1 as above; pass 2 fails the rest `spirit_unloaded` | `failed`, never left queued | `k22_restart_with_no_remaining_target` |
| K23 | Mid legacy import | some legacy rows imported | repeats; idempotent by task id | legacy tasks `failed` `legacy_interrupted` or their old terminal | `k23_kill_during_legacy_import` |
| K24 | Erase: after intent | intent committed | resumes; completes erasure before intake opens | no delivery or admission for the identity | `k24_erase_kill_after_intent` |
| K25 | Erase: after content delete | ciphertext and wrapped key gone | resumes | as K24 | `k25_erase_kill_after_content_delete` |
| K26 | Erase: after the transaction that deletes the mapping and inserts its tombstone | idem rows gone and tombstones present, together | resumes; truncates WAL | as K24 | `k26_erase_kill_after_mapping_delete_and_tombstone_commit` |
| K27 | Erase: before WAL truncate | tombstone written; WAL has remnants | truncates; verifies; reports complete only then | a retry does not create a task | `k27_erase_kill_before_wal_truncate` |
| K28 | Erase: after completion | complete | nothing | as K27 | `k28_erase_kill_after_completion` |
| K29 | Restore: task store older than the log | log claims name tasks missing from, or behind, the store | fence; operator repair | typed fence | `k29_task_store_older_than_log_fences` |
| K30 | Restore: log older than the store | task has marker 1, no claim | fence | typed fence | `k30_log_older_than_store_marker_fences` |
| K31 | Store missing while the marker exists | marker and `store_opened` claim, no store | fence; never create an empty store | typed fence | `k31_missing_store_with_marker_fences` |
| K32 | Second attempt begun, never marked | attempt 2 prepared, marker 0; dispatches 1 | abandon attempt 2, begin attempt 3 | ack, then the normal outcome | `k32_second_attempt_never_marked_is_abandoned_and_a_third_runs` |
| K33 | Segment expiry after an installed dispatch | marker set in the store; frame row and frame-id index gone | marker set, class unknown: fail; never retried | `failed` `interrupted_effect_unknown` | `k33_dispatched_unsafe_task_across_segment_expiry_fails` |
| K34 | Stale attempt: a late wire reply and a stale store proposal from attempt 1 while attempt 2 runs | attempt 2 current | both refused; only attempt 2 can finish | one terminal outcome, from attempt 2 | `k34_stale_attempt_cannot_finish_the_task` |
| K35 | Restart with a task that needed an assertion; setup: killed at `accept.after_marker`, so the task was never dispatched | `requires_assertion` set, never dispatched | fail before any dispatch | `failed` `assertion_not_replayable` | `k35_recovered_task_needing_an_assertion_fails_before_any_dispatch` |
| K36 | Kill after each claim-retirement step | markers at step 1, 2 or 3 | repeats the pending step; counter decremented once | retired task reads normally; healthy day-eight reboot | `k36_claim_retirement_is_crash_safe_and_day_eight_reboot_is_healthy` |
| K37 | Log restored alone to after acceptance and before dispatch | store attempt marked; log has the acceptance claim but no assignment row | recovery reads the store: unsafe class fails, nothing redelivered | `failed` `interrupted_effect_unknown`; zero deliveries | `k37_log_restored_alone_to_before_dispatch_causes_zero_redeliveries` |
| K38 | Erase a live task (late runner result; identical retry during the window) | `erasing` set and task `failed` `erased` with its deadline, committed first | late result refused; mapping replaced by a tombstone with that deadline | retry returns no new task until the deadline | `k38_erasing_a_live_task_fences_terminalizes_and_tombstones_with_its_deadline` |
| K39 | Reboot after task and ledger pruning with the audit rows still present | task and ledger rows pruned; claims already retired | no fence: only claims are compared | normal start | `k39_reboot_after_task_pruning_with_audit_rows_present_is_healthy` |
| K40 | Log append fails (fault) at the acceptance row | task `accepted`, marker 0; no row, no claim | the live append failure ends the task `failed` `accept_audit_unavailable` through `fail_unstarted`; nothing is delivered; pass 1 never re-delivers it | `failed` `accept_audit_unavailable` (or the typed failure at acceptance); zero deliveries | `k40_acceptance_append_fault_fails_the_task_and_delivers_nothing` |
| K41 | Log append fails (fault) at the assignment row of a dispatch | attempt marked `dispatch_possible` 1; no assignment row | the router delivers only when its row write returns `Written`, so nothing is delivered and the attempt ends `failed` `dispatch_refused`; an unsafe class is never retried | `failed` `dispatch_refused`; zero deliveries | `k41_assignment_row_fault_refuses_the_dispatch_and_delivers_nothing` |

### 9a. Expected outcomes and deliveries

The frozen fixture holds exactly these sets. An entry is `Kxx`, `Kxx/variant`, or either with `@label` for a case that commits several tasks. Outcomes are `completed`, `halted`, `orphaned` or `failed:<reason>`; a list is the permitted set; `(optional)` marks a task whose commit is uncertain. Deliveries are counted at the receiving runner over all attempts, never from log rows (a row can be missing exactly where it matters: a faulted append, an expired segment, a restored log); each attempt is delivered at most once, so the count is also the number of attempts delivered. `none` is a case that commits no task and is graded on observations only. A `fault` point is never killed: the outcome is read live and again after one clean restart.

| Entry | Outcomes | Deliveries |
|---|---|---|
| K01 | completed | 1 |
| K02 | completed (optional) | 1 |
| K03 | completed | 1 |
| K04 | completed | 1 |
| K05 | completed | 1 |
| K06 | completed | 1 |
| K07 | completed | 1 |
| K08 | completed | 1 |
| K09 | completed | 1 |
| K10 | failed:interrupted_effect_unknown | 0 |
| K11/installed_unknown | failed:interrupted_effect_unknown | 1 |
| K11/native_peer_signal | completed | 2 |
| K12/peer_signal_safe | completed | 2 |
| K12/unsafe_class | failed:interrupted_effect_unknown | 1 |
| K13 | failed:interrupted_effect_unknown | 1 |
| K14 | completed, failed:interrupted_effect_unknown | 1 |
| K15/completed | completed | 1 |
| K15/halted | halted | 1 |
| K15/failed | failed:dispatch_refused | 0 |
| K16 | completed | 1 |
| K17 | completed | 1 |
| K18@t1 | completed | 1 |
| K18@t2 | completed | 1 |
| K18@t3 | failed:interrupted_effect_unknown | 1 |
| K19 | completed | 1 |
| K20 | completed | 1 |
| K21 | failed:retry_exhausted | 1 |
| K22/installed_only | failed:spirit_unloaded | 0 |
| K22/native_only | failed:spirit_unloaded | 0 |
| K22/no_target | failed:spirit_unloaded | 0 |
| K23@l1 | completed | 1 |
| K23@l2 | failed:legacy_interrupted | 0 |
| K24 | completed | 1 |
| K25 | completed | 1 |
| K26 | completed | 1 |
| K27 | completed | 1 |
| K28 | completed | 1 |
| K29 | none | none |
| K30 | none | none |
| K31 | none | none |
| K32 | completed | 2 |
| K33 | failed:interrupted_effect_unknown | 1 |
| K34/late_wire_reply | completed | 2 |
| K34/stale_store_proposal | completed | 2 |
| K35 | failed:assertion_not_replayable | 0 |
| K36/after_step_1 | completed | 1 |
| K36/after_step_2 | completed | 1 |
| K36/after_step_3 | completed | 1 |
| K37 | failed:interrupted_effect_unknown | 1 |
| K38/late_runner_result | failed:erased | 1 |
| K38/retry_during_window | failed:erased | 1 |
| K39 | none | none |
| K40 | failed:accept_audit_unavailable | 0 |
| K41 | failed:dispatch_refused | 0 |

Where the matrix above names a code, it must be in this table's set for the case, and a matrix row that says `never completed` must not have `completed` there; `second_reader.py` in the fixture's `tests/` checks both without reading `generate.py`.

Two restore cases cannot be detected and are listed in section 11, not tested as passing.

## 10. Seam C6: erasure and purge

`maos purge` and the forget flow include the store and its key material. Transaction 1 is the intent: it sets `erasing`, and if the task is not terminal it ends any active attempt and moves the task to `failed` reason `erased` with `replay_until_ns = now + replay window`. From then `terminalize` is refused for it, so a late runner's result is never stored, and no delivery or admission for the identity happens. The runner's in-flight turn cannot be recalled by E43 (stop is E42's) and its effects are not undone; that is disclosed. Then the sealed content and wrapped key are deleted with secure delete. Transaction 2 deletes the idem rows and inserts their tombstones (digest and expiry = the task's `replay_until_ns`) together; the digest is read from the idem row inside it, because the task row holds a fingerprint, not the client-key digest. Then the WAL is truncated and completion is reported only after verifying all of it. Every tombstone therefore has a deadline, and no running task is ever left with a mapping and no deadline (K38). Recovery finishes an intent at boot before intake opens. The test decrypts the sentinel before erasure with the key present (a sentinel in a sealed task is absent from plaintext before erasure, so absence alone proves nothing), then finds no ciphertext, wrapped key, index row or sentinel byte in the database, WAL or a byte scan, on both sides of the replay-window expiry; a retry under the tombstone creates no task, and after the window it is a new task, as published. Not erased: filesystem snapshots, backups, exported bundles, SSD wear levelling, external systems, raw media and effects already in flight. The log's actor field is E36's forget flow.

## 11. Seam C7: backup, restore and downgrade

The store joins the existing backup path (`maos-cli/src/backup.rs:62,118`, `subcommands.rs:988`). A quiesced backup writes one generation manifest: store id, commit sequence and ledger digest, log row count and head, signer-state digest, segment-registry digest and the sealing key id. The restore command checks the manifest and the live state before the Host starts, and the Host re-checks at boot.

Detected and fenced: a task store older than the log, judged from claims only (never from plain log rows): claims retire before a ledger row is pruned and result retention is at least the replay window, so a healthy store always holds the ledger row of any surviving claim and a normal reboot after pruning, with audit rows still present, never fences (K39); a log older than a store task with `acceptance_logged = 1` that is neither retired nor retiring and has no claim (a retired task is healthy); a missing or replaced store when the marker or the `store_opened` claim names another; a missing sealing key.

**Not detected.** (1) The task store, the log, the signer state and the sidecar marker all restored to one earlier consistent point. Tasks accepted since vanish from both; a keyed retry creates a new task and may repeat an effect; the log forks under the same origin. This is E36's own `paired_restore_of_database_and_signer_state` limit; only a later head held outside the Host reveals it. The operator keeps the manifest and a later head off-host; E43 holds no such head and claims none. (2) The log restored to just before an acceptance append while the store is just before its marker: that is the ordinary K03 crash locally, recovery appends one acceptance row to the restored log, and nothing was delivered because delivery follows the marker.

**Log restored alone.** A log restored to after acceptance and before dispatch leaves the store attempt with `dispatch_possible = 1`; recovery reads the store, so an unsafe class fails and nothing is delivered a second time (K37).

**Downgrade.** Unsupported and not prevented. The previous binary's registry constructors do not open the store, and E36's writer guard is a guard, not a barrier. The next new start scans the live log from the stored position and imports what it finds with legacy outcome precedence (a completed reply stays completed in the record, not failed), reporting `legacy_writer_detected`. It sees only surviving evidence: a task an older binary accepted that rotated away or expired before the upgrade is never seen, and the claim row says so (`rotation.rs:837,938`; `RELEASE-HOLDS.md` row B7 wording on rotated rows).

## 12. Seam C8: ordering models

TLC v1.7.4 (`tla2tools.jar`, SHA-256 `936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88`, digest of the downloaded file; v1.8.0 is not used because its assets were replaced on 2026-12-24) is the candidate model checker, subject to OD-4. 43.1 must obtain the jar, record its digest, license and a compatible JRE, and run offline; none of that is verified here and no run has happened on this machine. The model keeps these actions separate: client request, store commit, acceptance append, marker, enqueue, begin attempt, dispatch marker, assignment row, mailbox delivery, reply produced, terminalize, terminal append, crash, recover, rotate-and-expire, and an independent checkpoint. Bounds: two callers, two keys, two tasks, two attempts, two crashes, one rotation. Invariants and thirteen planted mutants are in `contract.yaml` `model`; the mutants include each reversed edge (assignment before acceptance row, acceptance row before store commit, delivery before assignment row), the retry that reuses the task id as the frame id, two terminal writers, recovery that completes from a reply row, a claim deleted at expiry, a checkpoint over an uncommitted row, recovery skipped when no runner exists, a stale attempt that terminalizes, dispatch evidence read from the frame-id index, and a recovered dispatch without the assertion check. A reachability run shows delivery proceeding while the checkpoint lags (AD-10).

What it proves: safety in the modelled finite space under atomic durable commits and a single store writer. What `xtask check-trace` adds: the event order of the real runs the suite executes obeys the same precedence table. What neither proves: refinement of the Rust, hardware durability, liveness, external exactly-once, paired restore. 43.1 writes an ADR that says so, and each later story that adds a write also adds its event emitter and its row in the transition-to-code map.

## 13. Seam C9: the policy gate

The candidate is `cedar-policy-symcc` 0.10.0, which depends on `cedar-policy` and `cedar-policy-core` exactly `=4.16.0` (manifest read 2026-12-24) and needs a local cvc5 (1.3.1 per the tagged README). The workspace pins 4.11.2, so 43.12's first act is the workspace move to 4.16.0, proven by replaying the operator-policy corpus for identical decisions; if that fails the story is blocked, not softened. SymCC and cvc5 live only in an out-of-process `policy-check` tool the Host spawns; the Host links neither. 43.12 pins the artifacts and digests, proves the closure and an offline run, and records licenses. All of that is unverified today and subject to OD-5.

The symbolic environment is the one the runtime can build: the empty entity store and the request shape of `operator_policy.rs:146-189`. A counterexample is replayed through the real evaluator before it is reported, without secrets. Checks: no evaluation errors, the matrix's forbidden authorizations, and no widening relative to the matrix. Refused: invalid schema, unsupported construct, counterexample, timeout, solver unknown, solver unavailable, schema mismatch, missing matrix. 43.13 stores the approved snapshot (text, digest, matrix digest, analyser version) and boots from it; a configured file that differs is a candidate, analysed at boot, and on refusal the snapshot stays active with a typed warning; a rejected replacement therefore survives a restart. The first baseline is provisioned by a local offline command, `maos policy approve`, run by the Host's OS user over owner-only policy and matrix files. It is not a door verb, needs no Cedar action and starts nothing, so it can enable no ordinary command before approval. A Host with no policy file and no snapshot stays unprovisioned and refuses every command as today (`operator_wiring.rs:172-183`). A Host upgraded with a configured file keeps booting from it, because the operator already enabled it, and reports `policy_unapproved` until the command runs. Later changes use the same command: edit the file, approve, restart; there is no live reload. The gate proves only the encoded schema and properties, not authentication, entity completeness, policy intent or the Rust mapping.

## 14. Release journey and report (43.14, 43.15)

**Policy tool packaging (43.14).** `maos policy approve` runs the out-of-process `maos-policy-check` and a pinned cvc5 beside it, so both must be packaged or the control cannot run on an operator's machine. It is owned by 43.14 and not by a story of its own because the operator ruled sixteen stories (OD-3 A) and the work shares 43.14's files: `packaging/release-subjects.json`, `release-evidence.py`, the recipes and the dry run. It is not 43.15, which only verifies. `maos-policy-check` becomes a sixth entry in `xtask` `ARTIFACTS` and three binary subjects with SBOM and provenance (E36 counts 5 programs and 15 binaries, now 6 and 18). cvc5 1.3.1 is not built: the three non-GPL static assets are pinned by upstream digest (`contract.yaml` `release.policy_tool_packaging`: 42.1, 40.8 and 35.0 MB zips for linux-amd64, linux-arm64 and darwin-arm64), re-published as signed subjects through a `vendored` inventory field, and installed under `libexec/maos/cvc5`. Its licence is the modified BSD licence of the default build; the `-gpl` assets link CLN or GLPK and are excluded. The digest is pinned three ways: upstream digest at fetch, signed subject digest, and the digest compiled into `maos-policy-check`. Deb, rpm, AUR and Homebrew recipes install both; an Intel Mac has no asset, so Homebrew installs neither there. No current release target lacks a cvc5 binary, and a target added without a pin fails the dry run. `maos preflight` (and `--upgrade`) reports `policy_check_unavailable` as a warning when either file is absent (with the paths and the fix), `policy_check_digest_mismatch` as a failure when a file is not the pinned one, and `policy_check_platform_unsupported` where no pinned solver exists.

**Report (43.14).** The report is a release subject the current offline verifier accepts: `maos-okr-report.json` is added to the committed subject inventory under E36's existing recipe class (provenance, no SBOM) unless 36.7's owner adds a report class, listed in `SHA256SUMS-packages` and signed by the release key. `packaging/verify-release.py` checks the sums signature, the subject digest, the companion and the statement digests offline (E36 contract v1.4.2, `release_evidence`). The algorithm is the release key's (Ed25519 in `verify-release.py`) and the report names it. The E36 evidence key is not used: it signs only checkpoint notes, receipts and bundle indexes and refuses cross-use. An unclassified subject fails the dry run, so the story adds the inventory entry and tests a one-byte tamper. It depends on E36 v1.4.2 and story 36.7.

**Journey (43.15).** Verification only. It runs the frozen crash suite on the release tree at every declared point, the trace check, the model and its mutants, the erasure and restore cases and the policy cases, and records the kernel ledger. It re-runs all seven OKR-1 legs (`claim.hole1` to `claim.hole7`) and fails on a missing or failed leg; hole 3 keeps its qualifier (E35's exit note in `RELEASE-HOLDS.md`: closed with `budget_refusal = refuse` witnessed, the v1.2.0 default warn recorded as a boundary). It checks that the 43.14 report verifies. It says E43 closed its two holes and states separately what the initiative's OKR-1 band reads. The suite binary carries the `crash-points` feature and the shipped binary does not; the report says so.

**Answers to Epic 39's ask (`contract.yaml` `e39_asks`).** (1) Durable halt resolution: taken differently, as a `task_halt_resolution` table per task rather than columns on `task`, built in 43.6, logged with a `halt_resolved` row and repaired at boot from the `halt.resolve` decision row in 43.8, deleted with the task in 43.10, fenced like acceptance in 43.11. (2) The settled outside word: taken as `task_outside_word` with `settle_outside_word`, built in 43.6; it has no log copy, so a store restored to before a served word can serve another, disclosed in 43.11. (3) `attempts_started`: taken in 43.6, with `dispatches_possible` beside it because an attempt abandoned before its marker is begun but caused no effect. (4) One reason list of 22: the 21 in `FAILURE_REASONS` plus `interrupted_after_reply`, added to the code in 43.8 with a contract-to-code parity test. (5) `Scope::Mcp`: taken, landed by E39 in 39.5 under review of 43.3's owner; no E43 case changes. (6) Recovery readable: taken in 43.8 as a returned `RecoveryReport` and `recovery_state()`. (7) `terminal_logged`: confirmed for every terminal path, with a retry on the idle tick in 43.6. The annotations sit outside the terminal rule: the six states, the precedence function and the ledger code never read them, and `halted` stays terminal.

## 15. Failure-mode rows

Each control adds its row to `docs/controls/failure-modes.toml` in its own story with a named fault test (`contract.yaml` `controls`): `task_store_write`, `task_seal`, `task_idempotency`, `task_acceptance_log`, `task_claim_retirement`, `task_terminal`, `task_audit_projection`, `task_attempt`, `task_recovery`, `task_assertion_gate`, `task_erasure`, `task_restore_check`, `operator_policy_analysis`. All are `closed`. Holes 6 and 7 close only in 43.9 with their offline legs (`claim.hole6.door_idempotency`, `claim.hole7.a2a_message_id`) and edit their `RELEASE-HOLDS.md` rows, with rows B5 and B6 and the hole rows rewritten in the stories that change them.

## 16. Kernel, lanes and what is not verified

Forecast 0 tokei for every story, epic net 0; this is a forecast. New store, tool and composition work is outside `maos-kernel-core`. The log adapter lives in `maos-iac`; if a change reaches `maos-kernel-core` it offsets itself in the same story after the ADR-069 ruling, with re-pin and I9 review. Stories that edit `directed_task.rs`, `main.rs` or `operator_door.rs` are serialised (43.3, 43.5, 43.6, 43.7, 43.8, 43.9); 43.12 and 43.13 touch other files and may run beside them.

Not verified: the JRE, TLC's license and an offline TLC run; SymCC, cvc5, their licenses and the 4.16.0 move; where the master key lives on every install; whether the log can be scanned by intent prefix or insertion position cheaply for import; the full list of readers of the old assignment and reply row shapes; that `A2aError::InvalidParams` is the right public mapping for a message-id conflict (chosen in 43.3, not tested yet); that the `native.mira.peer_signal` path in `handle_task` does nothing beyond parsing and `check_signal` (read only to `task.rs:371`); the E36 release-subject class for the report (36.7's owner may add one); how the Host secret store is reached from the task-store opener; whether E36's `store_bytes` counter exists in the shape its contract states. No build, test, model or crash run was made for this design.
