---
title: 'Butler MCP execution redesign and production AC6g proof'
type: feature
ticket: 9
created: '2026-12-06'
status: done
baseline_revision: '83cc5122355fe13e5ab96654fb59e64bd75e1b9d'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# Butler MCP execution redesign and production AC6g proof

Status `ready-for-dev` (revision 7, 2026-12-06): this is the approved plan for implementation; nothing here is built or
run. Non-Claude design reviews of revisions 2, 3 and 4 returned APPROVE WITH CHANGES, of revisions 5 and 6 REJECT, and of revision 7
APPROVE WITH CHANGES with no HIGH finding (its five text-only edits are applied); the operator ruled D-23-9-40 A and D-23-9-46 A.
Every code claim carries the `file:line` read at the baseline revision plus the 23.1 candidate; anything not read is labelled
`[INFERENCE]`. Line numbers are those trees' and will drift once 23.1 lands further changes.

## Rulings (2026-12-06)

The operator **RULED 2026-12-06**:

- D-23-9-22 — **A**: strict policy plus the existing loopback and `allow_private` allowances for static servers' resource POST. The breaking default-deny change is accepted; `MAOS_MCP_<S>_ALLOW_PRIVATE` is new, and non-loopback plain `http` and link-local/reserved ranges are permanently refused.
- D-23-9-24 and D-23-9-28 — **confirmed as recommended**: a 401 or generic 4xx after a SENT write is `RemoteOutcomeUnknown`, never resent and never a definitive refusal.
- D-23-9-27 — **A**: gate-only publication plus the activation epoch; the stated weaker guarantee is accepted.
- D-23-9-35 — **A**: one bounded token acquisition; fail closed on a known-short lifetime and accept an absent lifetime.
- D-23-9-36 — **A**: audit-append failure fails closed and quarantines the `linear` lane until restart.
- D-23-9-37 — **A**: one `call_write` finalization point in the adapter.
- D-23-9-38 — **A**: intent row first, with a stderr line and quarantine as the fallback; the narrow O5 departure of a closing `#not_dispatched` row is accepted.
- D-23-9-39 — **A**: activation epoch.

- D-23-9-40 — **A**: additive fallible `try_append_mcp_write_row` with no `kind` parameter and the shared `deny_distillate` guard; the narrowly scoped caller observes a write failure instead of a panic (RULED 2026-12-06).
- D-23-9-46 — **A**: an intent row without a closing row reads as unknown; a `NotDispatched` reply after a committed intent may reconcile as unknown if its closing row is lost; a pending intent append is never answered `NotDispatched` (RULED 2026-12-06).
- D-23-9-41 to D-23-9-45 — **confirmed A** (prepare/send split with permit binding, claimed-transition epoch, canonical `call_id`, inspect/commit/finish pick, runtime-owned handle) (RULED 2026-12-06).

To confirm (technical, recommended): D-23-9-21, 23, 25, 26, 29, 30, 31, 32, 33 and 34.

**Revision 7 note.** These rulings are unchanged. Revisions 6 and 7 refine only their implementation (the claimed-transition epoch
under D-23-9-39, a fallible audit append and the `Settling` lane state under D-23-9-36 and D-23-9-38, the `call_id` correlation under
D-23-9-38). D-23-9-40 (the I2 policy for a fallible audit append, sharing the existing I11 Distillate guard) and D-23-9-46 (the
honest closing-row rule) were **ruled A on 2026-12-06**; no operator decision remains open before `S1`.

## Questions for the operator

operator says so at the checkpoint. Full options, consequences and evidence are in the D-row named in brackets. Q1-Q9 and the
D-rows were approved on 2026-12-06 (rulings below). Still open for the operator: **D-23-9-40** (the I2 policy for a fallible audit
append, sharing the I11 guard) and **D-23-9-46** (the honest closing-row rule); D-23-9-21, 23, 25, 26, 29 to 34 and 41 to 45 are
technical rows with a recommendation to confirm. Rows not listed here (D-23-9-02/03/04/05/06/09 sub-choices, 11, 13, 14, 18, 19, 20)
are technical sub-decisions the plan recommends and the operator may overrule.

| # | Ruling | Answer form | Recommendation |
|---|---|---|---|
| Q1 | [D-23-9-01] Who owns the firing scope (admitted PID, runtime generation, absolute wall, cancel flag)? | `kernel` or `bin` | `kernel`: only the dispatcher sees the generation before queueing; a bin-only scope cannot meet P1-1 |
| Q2 | [D-23-9-07] When is a lane's execution lease released? | `ack` or `waiter` | `ack`: release only when the worker acknowledges cancellation or unwinds (the design's own rule) |
| Q3 | [D-23-9-08] How is publication serialized? | `gate` or `check` | `gate`: one publication gate that tests the scope under the lock; per-effect checks alone race |
| Q4 | [D-23-9-09] Once publication has begun and the wall passes, does it finish? | `finish` or `abort` | `finish`: a halt/scalar write is not interrupted half-way; local-only, bounded work |
| Q5 | [D-23-9-10] Is topology `--once` admission part of the AC6g claim? | `out` or `in` | `out`: AC6g is a single-Butler production daemon; topology is a separate, conditional AC |
| Q6 | [D-23-9-12] Where does the typed Director terminal result live? | `domain` or `butler` | `domain`: the phase ("bytes may have left") is known only at the transport and the kernel adapter flattens errors today |
| Q7 | [D-23-9-15] After `MayHaveSent` without a definitive answer, is the consumed pending notification restored? | `consume` or `restore` | `consume`: no restore, no automatic retry (as the design states); restoring invites a duplicate remote write |
| Q8 | [D-23-9-16] May `maos-domain` grow by the named scope/terminal-result types (your standing rule says it must not unless ruled)? | `allow` or `forbid` | `allow`, bounded to the files listed in D-23-9-16; `forbid` forces the `bin` options of D-01/D-12, which fail P1-1/P1-5 |
| Q9 | [D-23-9-17] Kernel size: land inside the current 24,000 envelope with a measured delta, or raise it? | `hold` or `raise` | `hold`: forecast is +226 to +427 lines `[INFERENCE]` against 1,788 of headroom; stop and re-rule only if the measurement crosses the 23,000 alarm |

## Operator rulings of 2026-12-06 (binding)

Q1-Q9 and D-23-9-01..20 are approved as recommended, and:

| # | Ruling | Where applied |
|---|---|---|
| O1 = S | Butler's resource POST goes through the scoped timed HTTP in `maos-secrets`; no kernel growth; the `network` profile gets the timed HTTP through a Cargo feature-graph change whose consequences are named | D-23-9-18, D-23-9-21, S2a, S3 |
| O2 = a | A non-mutating probe precedes the write whenever era or token is unknown; a mutating write is never resent | D-23-9-13, S2b |
| O3 | The Director write's wall is the existing firing ceiling `min(cap, 30 s)`; one public kernel entry for a non-hook scope is approved | S1, S3 |
| O4 | The shared MCP port is wired into every Butler builder (replaced and door-loaded Butlers are live) | S3 |
| O5 | `NotDispatched` consumes the option (today's behaviour); `RemoteOutcomeUnknown` writes an args-only audit row | S1, S2c |
| O6 | A non-Claude design review is required before implementation | D-23-9-19, `T1`, Review gate |

## Intent (proposed; human-owned once approved)

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

**Problem:** Butler runs Calendar then Slack as two serial reads inside one native hook that nothing can cancel, and
the original 23.1 AC6g (a Butler call cannot stall the runtime or an unrelated Spirit) was never proven in a production
daemon. The proposed design was reviewed and found fix-first, with five P1s.

**Approach:** Resolve the five P1s by operator ruling, then implement a runtime-bound, cancellable firing contract: one
admitted scope, a bounded worker lane per MCP server, serialized publication, and a typed terminal result for the
mutating Director write; prove it with a production-daemon AC6g witness with proven-red plants.

## Boundaries & Constraints

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Always:** Preserve 23.1's landed OAuth and transport behavior and its original AC1–AC9 except as 23.9 amends AC6g.
Independent design review (a model family other than the author's) is required before any code, and again on the final
revision; the operator may waive per `docs/testing/proof-contract.md`. Measure the kernel delta under ADR-069; the old
zero-kernel forecast is void. Tests are deterministic, bound every wait and never assert elapsed time; one negative plant
time, restored before the next. The candidate stays local; merge, tag and release are separate operator approvals (2026-12-06 ruling).

**Never:** Change the Spirit `Ctx`, guest vtable or WIT; claim ordinary application inference or other native hooks became
preemptible; hold a scheduler, notification, authority or audit lock over a network operation; replay a mutating call on any
path (ruling O2: a write is never resent); reuse a recomputed timeout at a protocol retry; route static auth through OAuth; add
dependencies, workspace members or CI/CD files; add or change Cargo features other than the one ruled feature-graph change
(D-23-9-21, O1); edit frozen v6 evidence; mark this story `done`.

## I/O & Edge-Case Matrix

| Scenario | State | Expected behavior | Failure |
|---|---|---|---|
| Paired read | Calendar token reply held, Slack healthy | Slack completes its governed invocation while Calendar is held; the pass then uses both sources | Serial or shared-lane execution fails the Slack assertion |
| Wall expiry | Firing admitted, wall reached in any phase | One absolute wall; no token mint, no new request, no publication admitted after expiry; outcome `BudgetExceeded` | Reset wall, late token, next request or a publication admitted after expiry |
| Stale generation | Runtime replaced between admission and execution | Refuse before mint or I/O; newer generation succeeds with no stale state | Old scope drives the new object |
| Lane busy | Same server still owned by a cancelled firing | Typed refusal, not queueing behind a detached worker | Unbounded queue or double slot |
| Publication race | Cancelled firing and a newer firing both reach publication | At most the admitted, current firing publishes | A stale firing overwrites a newer outcome |
| Mutating write | Cancel before any byte | `not_dispatched`, zero issue requests | Partial send reported as not sent |
| Mutating write | Cancel or failure after exact request receipt, no definitive answer | One ledger decision, one write, `remote_outcome_unknown` with `MayHaveSent`, notification consumed, no replay | Second request or "written" claim |

</frozen-after-approval>

## Decisions

Each P1 below restates the hazard with code evidence, then D-rows. The operator rules on each row; no row is decided by
this draft.

### P1-1 Bind cancellation to the exact runtime before queueing (under the SCB gate)

**Hazard (read).**

- The dispatcher captures the wall before queueing: `cap`, `async_deadline` and `real_deadline` at
  `crates/maos-kernel-core/src/scheduler/hook_dispatch.rs:696-706`, and `scb.runtime_cell()` at `:708`. But the object
  that runs is resolved **inside** the blocking closure, after queueing: `runtime.read().spirit_obj.clone()` at `:726`.
  `runtime_cell`'s own doc says it exists so a dispatch "resolve[s] the active object at execution time"
  (`crates/maos-kernel-core/src/scheduler/control_block.rs:520-524`). The publication generation exists
  (`control_block.rs:515-518`, `:532-541`, `:549-566`) and is used by `fire_on_swap_out_exact`
  (`hook_dispatch.rs:402-414`), but the idle/schedule firing never reads it.
- A timed-out native call is "detached, not preempted" (`hook_dispatch.rs:661-664`); the dispatcher wraps
  `spawn_blocking` in `timeout_at(async_deadline, ...)` (`:713-729`) and I found no call that cancels the hook's `Ctx`
  anywhere in `:665-837`.
- Butler checks cancellation once, at entry: `spirits/butler/src/lib.rs:1023-1026`. Butler does not implement
  `on_idle_until`; the default ignores the deadline (`control_block.rs:128-130`), and a `VtableSpiritObj` without
  `FiringHooks` falls to `on_idle` (`:250-255`). Both Butler builders build the object with plain `make_spirit_obj`
  (`crates/maos-bin/src/main.rs:1085` upgrade successor, `:7160` boot arm); the only `FiringHooks` user is the worker
  spirit (`crates/maos-bin/src/supervision.rs:1835`).
- The PID used to mint the capability is a mutable global, not the admitted one: `LiveButlerMcpPort.spirit_pid` is an
  `AtomicU32` (`main.rs:1148`), loaded at mint (`:1255`), and re-pointed by a post-load fixup (`:7146-7152`); the upgrade
  successor resolves by name instead (`main.rs:1057-1059`), and `resolve_pid` returns the first SCB whose `spirit_id`
  matches (`crates/maos-kernel-core/src/scheduler/scheduler_loop.rs:187-195`).
- The cooperative return is not classified: `over_wall` only reclassifies `Ok(Err(_))` (`hook_dispatch.rs:780-781`); a
  hook that returns `Ok(())` after the wall reports `Fired`.
- The existing governed path mints and checks capability but takes no scope: `McpClientPort::call(token, server, tool,
  args)` (`crates/maos-domain/src/ports/mcp.rs:24-30`), `McpClientAdapter::call` (`crates/maos-kernel-core/src/mcp/mod.rs:89-135`),
  `McpClient::call(server, tool, args)` (`crates/maos-mcp/src/client.rs:81-86`). Transport timeouts "belong to the injected
  port" (`crates/maos-mcp/src/oauth/mod.rs:25`).

**D-23-9-01 — Scope owner and shape**

| Option | Consequence |
|---|---|
| **A. Kernel `FiringScope`** created in `fire_payload_hook_guarded` before `spawn_blocking`: admitted PID, publication generation read with the runtime (`runtime_snapshot_with_generation`, `control_block.rs:515`), the `real_deadline`, a cancel flag; handed to the object through the existing host-callback seam (`on_idle_until`/`FiringHooks`, `control_block.rs:128-130`, `:304-316`) | Meets "before queueing"; reuses the 21-9 deadline plumbing; no `Ctx`/vtable/WIT change; kernel grows (see forecast); Butler must be built with `make_spirit_obj_with_host_hooks` in both builders |
| B. Bin-only scope: the Butler wraps its own deadline and reads `pid_of()` | No kernel growth, but cannot know the runtime generation or bind before queueing; keeps the global-PID hazard; fails P1-1 |
| C. Thread-local/ambient scope | Rejected: `control_block.rs:303` states "No TLS, no ABI change"; ambient scope is exactly the global-current-PID hazard |

Recommendation: **A** (Q1 `kernel`).

**D-23-9-02 — Outcome when the runtime changed between admission and execution**

| Option | Consequence |
|---|---|
| **A. Refuse before the hook body**: the blocking closure compares the live generation with the scope's; mismatch returns a new `HookOutcome` variant (e.g. `SkippedStale`) | Zero mint and I/O for a stale object; one new enum variant (every `match` on `HookOutcome` migrates; callers found by `lsp references`); `last_idle_fire_ns` is not stamped for it (`idle_watchdog.rs:157-164` stamps on non-skipped outcomes, so the variant must be added to the skipped set) |
| B. Refuse mapped onto an existing outcome (`SkippedQuarantined`) | No enum change, but mislabels the cause and mis-feeds quarantine telemetry |
| C. Run the new object under the old scope | Current behavior at `hook_dispatch.rs:726`; fails P1-1 |

Recommendation: **A**.

**D-23-9-03 — Where the mint PID comes from**

| Option | Consequence |
|---|---|
| **A. The scope carries the PID**; `call_mcp` (`main.rs:1244-1267`) mints at the scope's PID and the `AtomicU32` fixup (`main.rs:1148`, `:7146-7152`) is removed for the MCP port | Clean cutover; the MCP port can no longer act for a replaced SCB. The scalar port's `ButlerPidSource` (`main.rs:511-620`, `:697-719`) is a separate seam and is out of scope unless the operator widens it |
| B. Keep the atomic and assert it equals the scope's PID | Smaller diff; two sources of truth that can disagree |

Recommendation: **A**.

**D-23-9-04 — A cooperative return at or after the wall**

| Option | Consequence |
|---|---|
| **A. A scoped firing whose scope shows expiry/cancel at return reports `BudgetExceeded`** (not `Fired`) | Matches design item 1; only scoped firings change; other hooks keep today's semantics; small `hook_dispatch.rs` change near `:780-836` |
| B. Leave as is | A firing that blew its wall but returned reports clean; defeats the "single real wall" proof |

Recommendation: **A**.

### P1-2 Release workers; one slot per lane; execution lease

**Hazard (read).**

- The `on_idle` hook thread is held for the whole call: Butler calls `block_on_sync(mcp.calendar_events())` then
  `block_on_sync(mcp.comms_messages())` (`lib.rs:1073-1074`); `block_on_sync` polls once with a no-op waker and panics on
  `Pending` (`lib.rs:2049-2063`), so the call cannot yield. `LiveButlerMcpPort::call_mcp` calls the synchronous client
  inline (`main.rs:1268-1272`, comment `:1268-1269` still records "stays inline"). Slack cannot start until Calendar
  returns or fails.
- The slot is the PID and is released only when the native call returns: `FiringReservation` is a `HashSet<u32>` key
  (`crates/maos-kernel-core/src/scheduler/mod.rs:37-61`), reserved at `idle_watchdog.rs:129-133`, `MAX_IN_FLIGHT_FIRINGS`
  is 256 (`:24`), and one handle moves into the native closure so it "drops only when `on_idle` actually returns"
  (`idle_watchdog.rs:142-146`, `hook_dispatch.rs:716-717`). A detached, uncancellable call therefore holds both a
  blocking-pool thread and the Spirit's slot past the wall. There is no per-server lane.
- The Calendar-then-Slack tail also feeds the wall: the partial-data rule treats one failed fetch as empty
  (`lib.rs:2038-2043`, `:1081-1093`), so a lane refusal can reuse it.

**D-23-9-05 — Worker substrate for per-server lanes**

| Option | Consequence |
|---|---|
| **A. A dedicated, bounded `std::thread` worker per MCP server lane in `maos-bin`** (calendar, slack, linear), fed by a bounded channel; not the hook blocking pool | Meets "independently bounded per-server worker queues, not the saturated hook blocking pool"; no new dependency; no kernel growth; bin owns the thread lifetime and must join it at shutdown |
| B. `tokio::task::spawn_blocking` plus a per-lane `tokio::sync::Semaphore` | Smaller code, but the work still lands on the shared blocking pool the design says is saturated |
| C. One scoped thread per firing (`std::thread::scope`) | No cap across firings; a detached call leaks a thread per timeout |

Recommendation: **A**.

**D-23-9-06 — Lane capacity and overload**

| Option | Consequence |
|---|---|
| **A. One running slot, zero queued, per lane; overload is a typed refusal** | Simplest, one slot per lane exactly as the design says; an overloaded lane yields the existing "fetch failed → empty" Butler rule |
| B. One running plus N queued | Smoothing, but a queue behind a stuck worker reintroduces the stall P1-2 removes |

Recommendation: **A**.

**D-23-9-07 — Execution-lease release point**

| Option | Consequence |
|---|---|
| **A. `ack`: the lease (lane slot) is released only when the worker acknowledges cancellation or its work actually unwinds**; a later firing on that lane is refused typed until then | "Releasing a waiter is not reap evidence" (design item 3); a stuck worker keeps its lane unavailable until the scoped socket close, bounded by the per-phase caps; needs an acknowledgement signal |
| B. `waiter`: release when the firing's wait returns, as `FiringReservation` does today (`idle_watchdog.rs:165`) | Cheaper; recreates the detached-worker-with-free-slot hazard; a new generation can race the old worker's socket |

Recommendation: **A** (Q2 `ack`). The PID-keyed `FiringReservation` stays as is; the lane lease is a bin-side type.

### P1-3 Serialize actual publication

**Hazard (read).** Publication is not one step. After the fetch the pass writes, with no scope check between them:
`last_notification` (`lib.rs:1148-1150`), the output channel (`:1154-1160`), the scalar port write and `last_halt_receipt`
(`:1165-1182`), `last_assessment` (`:1184-1185`), and then the post-pass hook (`:1028-1030`). Each uses its own lock;
none tests a firing generation. The only cancellation test is at entry (`:1024`). A detached firing (see P1-1) therefore
can publish after the wall, concurrently with a newer firing's publication. The `--once` root even documents that a
dropped `fire_on_idle` future leaves the hook running (`main.rs:7541-7543`).

**D-23-9-08 — Publication gate shape**

| Option | Consequence |
|---|---|
| **A. One publication gate** (a `Mutex` over the publication set) entered only if the scope is still current; the check and the writes occur under the same lock | Closes check-then-act; a newer firing waits at most local-effect time; requires the effects to be local-only (no network under the gate) |
| B. A scope check before each effect | Smaller diff; leaves a race between the check and the write, and between two firings |
| C. Hand the effects to the dispatcher outcome and commit in the kernel | Strongest, but grows the kernel and changes the Spirit/hook contract |

Recommendation: **A** (Q3 `gate`).

**D-23-9-09 — Behavior when the wall passes mid-publication**

| Option | Consequence |
|---|---|
| **A. `finish`: once admitted to the gate, the whole publication completes** (including the scalar/halt write), then the firing reports `BudgetExceeded` if the wall had passed | A halt write is never half-applied; time added is bounded local work; the late publication is still the *current* firing's |
| B. `abort`: stop at the next effect when cancelled | Can leave a notification published and the scalar not (or the reverse), and a halt unwritten |

Recommendation: **A** (Q4 `finish`). The scalar write is a local journal write via the epistemic port, not network I/O
`[INFERENCE: the port's implementation was not read in full]`.

### P1-4 Keep topology out of AC6g

**Hazard (read).** The design couples two claims: item 5 would also change `--once` topology admission for independent
PIDs, while AC6g's row cites an "independent topology proof if that dispatcher changes". The daemon entry for a topology
manifest is a different path from the single-Butler `--once` pass: topology entries are consumed at
`main.rs:5391-5410`, whereas the single pass fires `scheduler.dispatcher_arc().fire_on_idle(&scb)` at `main.rs:7625` (the
compressed scene fires per day at `:7588`). The existing daemon witness runs the single-Butler manifest
(`crates/maos-journey-test/tests/mcp_oauth_23_1.rs:1139-1141`). Tying AC6g to topology would make the production proof
depend on a dispatcher change whose independence predicate the design itself says must be validated first. I read only
the topology entry point; the predicate is not in the code I read `[INFERENCE]`.

**D-23-9-10 — What AC6g claims**

| Option | Consequence |
|---|---|
| **A. `out`: AC6g is a single-Butler production daemon witness** (Calendar held, Slack and the pass complete); "another eligible Spirit completes" is proven separately at the real dispatcher (kernel integration, `idle_watchdog_fires_due_spirits_side_by_side` pattern, `crates/maos-kernel-core/tests/on_idle_substrate.rs:287`) | AC6g does not depend on topology; the cross-Spirit leg is a kernel-level, not daemon-level, observation |
| B. `in`: AC6g runs on a topology daemon with a second Spirit | Closest to the original wording; couples AC6g to the topology admission change and its predicate |

Recommendation: **A** (Q5 `out`).

**D-23-9-11 — Does 23.9 implement independent-topology admission at all?**

| Option | Consequence |
|---|---|
| **A. No**: record it as a conditional, separately gated task `T-topo` that starts only after a reviewed independence predicate and a separate AC; absent that, 23.9 closes without it and says so | Keeps 23.9's size and risk down; leaves topology `--once` serial as today |
| B. Yes, as part of 23.9 | Larger blast radius; needs its own plants and review |

Recommendation: **A**. (Nothing in 23.9's `Verify` line requires topology.)

### P1-5 Typed Director terminal result with `MayHaveSent`; no replay

**Hazard (read).**

- The mutating Linear write is `LinearNote` in `Butler::handle_option_pick`: the decision is recorded and attested
  (`lib.rs:1588-1596`), the pending notification is taken (`:1597-1600`, lock dropped), then
  `block_on_sync(port.write_linear_note(..))?` (`:1616`). Any error returns the generic `ButlerMcpError`
  (`lib.rs:62-92`); there is no `not_dispatched` / `remote_outcome_unknown` distinction, no `MayHaveSent`, and
  `linear_note_written` stays `false` only because `?` returns early. The story's "Director" is the door that calls this
  path; no Rust symbol named Director owns the write `[INFERENCE]` (a `maos-director-surface` crate is named at
  `crates/maos-acp/src/notification_channel.rs:6`, not read).
- The phase is lost on the way up: the kernel adapter preserves only `InsufficientScope` and `CredentialReflected` and
  flattens everything else to `McpError::Transport(string)` (`crates/maos-kernel-core/src/mcp/mod.rs:89-135`).
- The write goes through `LiveButlerMcpPort::call_mcp` (`main.rs:1244-1303`) with the same inline synchronous call as
  reads; the capability recheck and audit are in the adapter after the call returns (`mcp/mod.rs:89-135`).
- Transport replay (corrected by the independent reviews; the earlier citations of `streamable_http.rs:696`, `:717`, `:749`
  were the JSON reflection scanner's loops, not retry code). The real resend sites of one `tools/call` body are listed as
  R1-R6 in slice S2b: three negotiation resends in `invoke`/`legacy_call` (`streamable_http.rs:379-388`, `:397-404`,
  `:406-412`) that resend on a generic 400, a modern rejection or a 404 session, the single 401 retry in `post_oauth`
  (`:278-291`; the first send carries no token when none is cached), `McpClientImpl::call`'s fallback re-invoke
  (`client.rs:114-139`), and ureq's recycled-connection prelude retry. A 403 `insufficient_scope` returns without retry
  (`:292-295`). Butler never reads `linear`, so its era cache and token are always cold at the first Director write; against a
  legacy OAuth server the body would be sent three times. Ruling O2 = a answers it: a non-mutating probe first, and a write is
  never resent, **including after a 401** (revision 2's 401 retry contradicted O2 and was removed).

**D-23-9-12 — Where the typed terminal result lives**

| Option | Consequence |
|---|---|
| **A. New typed `McpError` variants in `maos-domain`** (`NotDispatched`, `RemoteOutcomeUnknown { may_have_sent: .. }`), passed through the kernel adapter like `InsufficientScope` (`mcp/mod.rs`), mapped to Butler's `ButlerMcpError` and to an `OptionPickOutcome` effect string | The phase is carried end to end; precedent exists for preserving typed variants; grows `maos-domain` and the kernel adapter (see D-16, D-17) |
| B. Butler-only enum mapped in `bin` from today's flattened strings | No domain growth, but the transport's "request bytes left" knowledge is already lost at `mcp/mod.rs`; the mapping would be a guess and violates "never decide by text" |
| C. A boolean on `CallFailed` | Smallest, but not a *terminal-result type*; callers can ignore it |

Recommendation: **A** (Q6 `domain`).

**D-23-9-13 — Replay rule for a mutating call (final, per O2 and the second review)**

| Option | Consequence |
|---|---|
| **A. A mutating write is never resent on any path: not on 401, 400, 404, modern rejection, disconnect, timeout, a fallback transport or a recycled connection. Era and a token valid for the whole wall are established beforehand by a non-mutating probe (O2 = a). A 401 on a sent write is `RemoteOutcomeUnknown` (D-23-9-28)** | Matches O2 literally; a cold era or token costs one read-only probe; a token that expires or is revoked between probe and write fails once, visibly |
| B. Keep the single 401 retry for writes (revision 2) | Contradicts O2 ("a mutating write is never resent"): **rejected** |

Recommendation: **A**, implemented in S2b (R1–R6 table).

**D-23-9-14 — How the transport knows a call is mutating**

| Option | Consequence |
|---|---|
| **A. The caller declares it** (an explicit marker carried with the scope for `create_issue`) | Explicit; no hidden table; adds one field to the scoped-call type |
| B. A tool-name table in `maos-mcp::drivers::butler` | No new field; a renamed tool silently becomes "read" and replayable |

Recommendation: **A**.

**D-23-9-15 — Pending notification after an unknown outcome**

| Option | Consequence |
|---|---|
| **A. `consume`**: the decision stays recorded, the notification stays consumed, no automatic retry, the outcome says "decision recorded; remote outcome unknown" | As in the design; at most one remote write per decision; the operator reconciles manually |
| B. `restore` the notification so the user can pick again | Invites a duplicate Linear issue on a write that may have succeeded |

Recommendation: **A** (Q7 `consume`).

### Cross-cutting decisions

**D-23-9-16 — `maos-domain` growth.** Approved (Q8 `allow`), bounded to `ports/mcp.rs` (the two error variants and
`CallScope`/`SocketCloser`, D-23-9-23). `ports/io_subsystem.rs` is **not** touched (O1 = S; the phase crosses
`IoSubsystemPort` through `CallScope`, not through `IoError`). Raw Code for `crates/maos-domain/src` is 11,422 today; the
revised forecast is +100 to +190 `[INFERENCE]`.

**D-23-9-17 — Kernel envelope.** Approved (Q9 `hold`). ADR-069 fixes the ceiling in `xtask/kloc.toml` at 24,000, alarm 23,000;
recorded 22,212 (`[UNVERIFIED]` at this tree). Forecast +226 to +427 `[INFERENCE]` (see the forecast section; earlier figures were
not upper bounds); no kernel growth for the socket. Stop and re-rule at the 23,000 alarm.

**D-23-9-18 — How the scope reaches the socket. Resolved by O1 = S.** A per-call scoped client view (the D-23-9-18 B shape)
whose resource POST goes through the scoped timed HTTP in `maos-secrets` (`TimedHttp::scoped`, bound via `PolicedIo`), not
through the kernel `IoSubsystemAdapter` (a bare `ureq::Agent` with no timeout or socket handle, `io/mod.rs:74-90`,
`:197-244`). The existing `McpClientPort::call` / `McpClient::call` signatures stay. The kernel route K is rejected (new direct
TLS dependencies, +120 to +250 kernel lines `[INFERENCE]`).

**D-23-9-19 — Independent design review. Resolved by O6.** A non-Claude-family review of this revision is **required**
before any implementation; a code and evidence review follows at the end. A Claude-family review does not discharge it.

**D-23-9-20 — Hosted and landing. Resolved by the 2026-12-06 ruling.** The candidate stays local. Merge, tag and release
remain three separate operator approvals; the epic records that the ruling places merge at the operator-chosen landing.
Hosted Linux and macOS legs run only when the operator dispatches them; a macOS exception needs a named operator decision.
The in-tree release-size ceiling in force is 48,836,277 B (`tests/integration/release-size-limit`, superseding 41,943,040 B
for that gate), and the integrated binary is re-measured at landing.

### New decisions (not covered by the operator's rulings; each has a recommendation, the operator may overrule)

**D-23-9-21 — Cargo feature graph for the `network` profile (O1 = S, i).** `TimedHttp` is compiled only with `http-kms`,
enabled only by `online-adapters` (`maos-secrets/Cargo.toml:33`, `maos-bin/Cargo.toml:35`), but the bounded-execution claim
must hold for `network` without `online-adapters`.

| Option | Consequence |
|---|---|
| A. `network` enables `maos-secrets/http-kms` directly | One line, but `network` then also compiles the KMS adapter, `serde_json` and `base64` edges in `maos-secrets`, and `online-adapters` no longer marks the dial-out set (23-8's rule: KMS is an online adapter) |
| **B. Split: new `maos-secrets` feature `timed-http`** (`ureq`, `rustls`, `webpki-roots`, `zeroize`); `http-kms = ["timed-http", ...]`; `network` enables only `maos-secrets/timed-http`; `TimedHttp` moves to `timed_http.rs` and is re-exported from `http_kms` | `network` compiles only the timed transport; the KMS adapter stays behind `online-adapters`; one new feature name and a file move in S2a; consequences listed in S3 |

Recommendation: **B**. The plan's earlier "Never add Cargo features" is amended by this ruling (the one change).

**D-23-9-22 — Outbound policy for static servers' resource POST (amended by the second review).** Static servers have none today
(the kernel adapter resolves any host); `TimedHttp`'s literal route takes only literal addresses, so host names need `bind` from
`PolicedIo`. The only existing private-address setting, `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE`, is an OAuth variable and any OAuth
variable means OAuth intent, so it cannot be the static source; and `OutboundPolicy::allow_private` still refuses non-loopback plain
`http` and link-local or reserved ranges that the old static transport accepted.

| Option | Consequence |
|---|---|
| **A. Default-deny `OutboundPolicy::strict()` for static servers with a new static-specific setting `MAOS_MCP_<S>_ALLOW_PRIVATE` (not an OAuth intent signal), loopback `http` literals as in 23.1, a typed boot refusal naming the setting, and a release-noted breaking change; irrecoverable refusals: non-loopback plain `http`, link-local, reserved ranges** | Static endpoints become vetted like OAuth ones; some configurations that work today stop working and cannot be restored |
| B. Preserve today's reach with a permissive constructor in `maos-domain` `outbound.rs` | No behaviour change; outside Q8's file bound, needs its own ruling; static servers stay unvetted |

Recommendation: **A**, and **the operator must rule on D-22** (breaking change) before `S3`.

**D-23-9-23 — Home of the shared `CallScope`.** S2a (`maos-secrets`) and S2b (`maos-mcp`) must share one type, and neither
crate depends on the other.

| Option | Consequence |
|---|---|
| **A. `maos-domain` `ports/mcp.rs`** (std only) | One type both crates and the kernel already depend on; with the two variants, `SocketReg` and the terminal cell the domain grows about +70 to +140 `[INFERENCE]`, inside the file bound of Q8 |
| B. A new leaf crate | Forbidden (no new workspace member) |
| C. `maos-mcp` depends on `maos-secrets` | A new dependency edge; couples the MCP protocol to the secrets crate |

Recommendation: **A**.

**D-23-9-24 — Classification of a generic 4xx on a mutating write (revised by the second review).**

| Option | Consequence |
|---|---|
| A. Definitive refusal for 400/403/404/409/422 | Rejected by the review: a server or intermediary can execute and then answer 4xx; "not plausible" is not a protocol guarantee |
| **B. Default-unknown: after `may_have_sent()`, every response without a protocol-proven definitive outcome (generic 4xx, 401, typed 403, 1xx, 3xx, 5xx, envelope errors) is `RemoteOutcomeUnknown`; the only definitive post-send outcome is a well-formed matching JSON-RPC answer** | Conservative; an operator may later rule a narrower contract but owns the false-definitive risk |

Recommendation: **B**. The closed table is in S2b.

**D-23-9-25 — How the scope reads the runtime generation.**

| Option | Consequence |
|---|---|
| **A. `fire_on_idle` (scoped path) takes `&Arc<SpiritControlBlock>`; the scope holds the Arc and reads `runtime_generation()` and the lifecycle state** | Precedent `fire_on_swap_out_exact`; no new shared field; the 16 call sites checked by `lsp references` |
| B. A shared generation handle (`Arc<AtomicU64>` plus a state handle) | No signature migration; changes a plain `AtomicU64` field (`control_block.rs:416`) and the state read |

Recommendation: **A**; fall back to B only if the call-site check shows many `&SpiritControlBlock`-only callers.

**D-23-9-26 — Placement of the post-pass hook and the gate's owner (as amended by the second review).**

| Option | Consequence |
|---|---|
| **A. Gate registry in `ButlerSeam`, keyed by the exact Spirit id (`attach(spirit_id, ..)`), shared by every Butler object of that id; the liveness check and the effects run inside the gate (lock order in the contract section); the post-pass digest hook runs outside the gate with the admitted PID, after the firing's publication committed** | Serializes generations; closes the check/effect race without a kernel lock (D-23-9-27); a late post-pass is a local render attributed to the admitted identity |
| B. Per-object mutex, hook under the lock | Does not serialize a successor (a new object, `main.rs:1073-1085`); the render's bound is unread |

Recommendation: **A**.

**D-23-9-27 — Linearizing publication against replacement, pause, unload and cancel (an explicit operator ruling; three options).**
Revision 4 treated gate-only publication as accepted; it weakens guarantees the frozen design asked for ("close the correct
generation") and D-09 only resolves a wall passing *during* an admitted publication. It is therefore a ruling.

| Option | Consequence |
|---|---|
| **A. Gate-only plus the activation epoch (D-23-9-39): `is_live()` reads atomics, the check runs inside the Butler gate, an admitted publication finishes (D-09); cancel is a non-blocking atomic; the lock invariants R1 to R4 hold** | No new kernel lock, smallest kernel change, no swap or pause ever waits on Butler work; weaker guarantee, stated: a publication admitted just before a replacement, pause or cancel completes after it, before any later publication, and pause or cancel after admission does not retract it; no *new* publication is admitted after the transition |
| B. A lifecycle fence with a **deadlock-free total order `fence → scheduler map → SCB runtime cell`** (swap commit, revert, pause, unload take the fence write side **before** the map write lock; a publication takes the fence read side, then the gate, then reaches the map read lock for the PID); cancel never takes the fence | Check and effect are one critical section against every transition; a transition waits for an in-flight publication, so a slow audit or scalar write can delay a swap (no time bound is claimed); `coordinator.rs` commit and revert and `control_block.rs` change (about +15 to +35 lines `[INFERENCE]`); every path that takes the map write lock must be audited to take the fence first |
| C. Serialize publication on the scheduler's existing per-Spirit firing lane so transitions that already drain it order against publication | No new lock if replacement and pause really wait for in-flight firings `[INFERENCE: S1 must verify]`; the door thread's pick consume is not on that lane and would need routing; unproven, larger Butler change |

Recommendation: **A**, and the operator must rule before `S1`. Residuals under A are proposed, not accepted.

**D-23-9-28 — A 401 on a write that was sent (new, from the review).**

| Option | Consequence |
|---|---|
| **A. `RemoteOutcomeUnknown`, no resend; the probe acquires the token once and fails closed on a known-short lifetime (D-23-9-35)** | Honest (no protocol proof that a 401 precedes tool execution on every server or intermediary); an operator reconciles manually |
| B. A definitive auth refusal | Better message; claims a proof the plan cannot give |
| C. Resend once after refreshing the token | Violates O2; **rejected** unless the operator rules otherwise |

Recommendation: **A**.

**D-23-9-29 — Narrowing AC-N2 (new, from the review).** The hook thread still waits on the blocking pool for at most the wall, so
lanes do not release the pool thread and a single-worker-pool test cannot be made red by the lane design.

| Option | Consequence |
|---|---|
| **A. Narrow N2 to the scheduler's existing independence (a regression control) and add N2b: the gated call runs on the lane worker thread and Calendar and Slack run concurrently, with a single-site inline plant** | Honest claim; evidence exercises the new architecture where it actually applies |
| B. Make the hook non-waiting (asynchronous completion) | Not possible with the synchronous `on_idle` contract without a larger kernel change |

Recommendation: **A**.

**D-23-9-30 — Terminal and audit ownership for a write (revised: staged intent, knowledge table, takeover, truthful reporting).**

| Option | Consequence |
|---|---|
| **A. The intent append is staged (`NotStarted → Pending → Committed/Failed`) and owned by the worker; the exclusive claim is staged (`Held` then `Appending`); the worker claims only after recheck and extraction; the waiter's conclusion follows the knowledge table (a `Pending` intent is never answered `NotDispatched`, it is `pick_outcome_finalizing` with the lane `Settling`); the waiter takes over a `Held` claim after `FINALIZE_GRACE`; an `Appending` claim is never revoked; the lane guard finalizes state-only and quarantines; the waiter reports `IntentOnly` until its helper's append result is known and holds the lane `Settling` before reporting** | Exactly one resolver in every order; no duplicate append; no success reported before persistence; no claim beyond what is durably known; a hang inside `Appending` leaves `pick_outcome_finalizing` and the intent row, a stated residual |
| B. Worker-only row writer with a residual (revisions 3 and 4) | **Rejected**: a claimed result could stay unresolved and a stalled worker left no row |

Recommendation: **A**.

**D-23-9-31 — How the adapter learns a call is mutating (amended).**

| Option | Consequence |
|---|---|
| **A. `McpClientAdapter::with_class(.., OperationClass)` at construction; a `Write` adapter adds `call_write` and `record_unknown`; `new` and `McpClientPort::call` stay reads, so a read adapter cannot be used for the write path** | No signature change to `McpClientPort::call`; explicit, no ambient state |
| B. A parameter on `McpClientPort::call` | Migrates every caller; larger domain footprint |

Recommendation: **A**.

**D-23-9-32 — Type erasure of the scoped transport (new, from the review).**

| Option | Consequence |
|---|---|
| **A. A default `McpTransport::scoped(&self, &ScopedIo) -> Option<Arc<dyn McpTransport>>` with shared `Arc` state in the HTTP transport** | Works through the trait-object map; non-HTTP transports refuse a scoped call as `NotDispatched` |
| B. `Any` downcast in the client | Hidden coupling to the concrete type |
| C. The bin retains concrete transport handles | Bypasses the client's registry and fallback logic |

Recommendation: **A**.

**D-23-9-33 — Door scope binding and order (amended: runtime-owned handle).**

| Option | Consequence |
|---|---|
| **A. The scoped-idle object exposes a runtime-owned handle; the door reads `live_scoped_identity(&scb)` (handle, generation, stable epoch) from one runtime snapshot and admits with `admit_operation_scope(&scb, &live)`; fixed order: handle, existing checks, `inspect_pick`, scope, call id and lane (only for `LinearNote`), `commit_pick`, dispatch** | No registration, no callback, no seam clones, no stale-callback race; commit, revert, failed and overlapping stages answer from the cell; a predecessor cannot pair with a successor scope; busy, settling, quarantine and scope refusals consume nothing; post-decision not-dispatched consumes (O5) |
| B. The seam registers the Butler after commit (revision 4) | **Rejected**: `SwapCommitted` carries pid and boot nonce, not the generation (`control_block.rs:70-84`), and the auto-revert republish (`coordinator.rs:964-968`) would leave the registration stale |
| C. Admit by PID only | The race the second review found |

Recommendation: **A**.

**D-23-9-34 — How the dispatcher enters the scoped path (amended).**

| Option | Consequence |
|---|---|
| **A. Additive `fire_on_idle_scoped(&Arc<SCB>)`, used by the idle watchdog and the `--once` root; `fire_on_idle(&SCB)` is kept, and a Butler with a live port refuses live I/O on that unscoped path; opt-in is a pre-dispatch `scoped_idle` capability; S1 enumerates every caller** | No migration of the 16 call sites; existing tests unchanged; no unscoped network path to the live Butler |
| B. Change `fire_on_idle` to take `&Arc<SCB>` | Migrates every caller; a larger compile surface for `S1` |

Recommendation: **A**. This refines D-23-9-25 (A: the scope holds the `Arc`), which stays.

**D-23-9-35 — Token lifetime for a write (new, from the third review).** The client cannot request a lifetime
(`oauth/mod.rs:555-565`); a grant may omit `expires_in` (`:217-225`) or be short.

| Option | Consequence |
|---|---|
| **A. One bounded acquisition per call, no loop; a known lifetime shorter than the remaining wall plus a margin fails closed as `NotDispatched`; an absent lifetime is accepted with no guarantee** | Never double-mints; the 401-on-write case is reduced to an absent-lifetime or revocation race, reported as unknown |
| B. Accept any token without checking | No guarantee at all; a write may fail unknown more often |
| C. Re-acquire until long enough | Double-mint risk and an unbounded loop; rejected |

Recommendation: **A**.

**D-23-9-36 — Outcome-row failure for a write (RULED A; implemented through D-23-9-40 and the `Settling` state).**

| Option | Consequence |
|---|---|
| **A. Fail closed: the intent row stands, report `IntentOnly`, never deliver success, emit the payload-free stderr line `write-outcome-unrecorded`, and quarantine the `linear` lane until restart (`pick_lane_quarantined`); until the append result is known the lane is `Settling` and admits nothing** | A second write cannot compound a missing outcome; the operator reconciles from the intent row by `call_id`; a rare, loud state |
| B. Report unknown and continue | Rejected |

Recommendation: **A** (ruled).

**D-23-9-37 — Where a write is finalized (new, from the third review).**

| Option | Consequence |
|---|---|
| **A. One adapter call `call_write` does the recheck, the caller's content extraction, the terminal claim and the row, so there is exactly one finalization point and no success is logged before it** | Closes the extraction-after-success gap; S1 owns the row logic and S3 passes the extractor |
| B. Keep extraction in the bin after the adapter returns | The adapter has already logged and claimed a success when extraction fails; a duplicate or contradictory row |

Recommendation: **A**.

**D-23-9-38 — Write audit: intent row first, and the fallback when the audit store is down (RULED A; honest closing-row rule in revision 7).** The
binding ruling O5 says `RemoteOutcomeUnknown` writes an args-only row. An *unconditional outcome row* cannot be guaranteed: if the
store dies after the send, or the process crashes, no outcome row can be written. Revision 4's "always a row" claim was therefore
withdrawn.

| Option | Consequence |
|---|---|
| **A. An args-only intent row (carrying the `call_id`) is appended before the write permit is armed; no send happens unless it exists (`NotDispatched(AuditUnavailable)` otherwise); outcome rows (`success`, `#server_error`, `#unknown`, `#not_dispatched`) follow; an intent row without an outcome row reads as unknown; if an outcome row cannot be appended the intent row stands, a payload-free stderr line (`write-outcome-unrecorded`, `write-closing-unrecorded`, `write-intent-unresolved`) is the documented fallback, and the lane is quarantined (D-23-9-36)** | Every possibly sent write has a durable row before the first byte, so unknown is never reported without one and a crash is covered; costs one extra row per write; **a `NotDispatched` after a committed intent tries to write a closing `#not_dispatched` row, a narrow departure from O5's "NotDispatched writes no row", and if that row is lost the log reads unknown (D-23-9-46)** |
| B. Outcome-only rows (revision 4) with an explicit operator-ruled exception for audit-down and crash | Simpler; a possibly executed write can have no record at all |
| C. A local durable sidecar marker when the store is down | A new persistence surface and recovery logic; rejected |

Recommendation: **A**. The honest statement for the operator: an unconditional *outcome* row is impossible; an unconditional
*record of the possible write* is achievable and is what A provides.

**D-23-9-39 — Activation epoch for pause and resume (RULED A; implementation refined in revisions 6 and 7).**

| Option | Consequence |
|---|---|
| **A. A monotonic `activation_epoch` on the SCB; scopes capture and compare it; lock-free for readers** | Ruled. The implementation is the claimed transition of D-23-9-42 |
| B. Poll the state only | A pause and resume between polls revives the scope: rejected |
| C. Bump the runtime generation on pause | Changes publication-generation semantics that replacement and revert rely on; rejected |

**D-23-9-40 — A fallible audit append, the I2 policy, and the I11 guard (new, NEEDS AN OPERATOR RULING).** Verified: every public
`TransparencyLogAdapter::insert_frame_event*` panics on a SQLite write failure (`transparency_log.rs:1481-1513`, `:1611-1621`: "every
non-duplicate write error halts everywhere"), the core writer is private, and the process has no `panic = "abort"` and no panic hook,
so a panic only unwinds the calling thread. The Distillate guard (I11, Story 8.10 AC2) lives in each **public** writer
(`:1189-1196`, `:1290-1301`, `:1395-1399`), not in the core, so a new public entry that called the core directly would bypass it.
D-23-9-36 and D-23-9-38, as ruled, need an append that **returns** its failure.

| Option | Consequence |
|---|---|
| **A. Add an additive `try_append_mcp_write_row` with no `kind` parameter (fixed `McpInvocation`), calling the same extracted `deny_distillate` helper the existing writers call; the existing wrappers keep their panic and their duplicate, sealed-id, routed and consent behaviour through the same core; `LogBeforeDeliver` only on `Ok`; the caller fails closed (no send, or quarantine)** | Makes D-36 and D-38 implementable and testable with the real failure path without opening I11; a bounded change in `maos-iac` (+30 to +60 lines, ungated); the operator accepts that one narrowly scoped caller observes a write failure instead of a panic |
| B. Keep the panicking API and contain the panic at the thread boundary (lane guard and a helper `join`) | No `maos-iac` change, but it makes an I2 panic an expected, recovered path and leaves the process running after the log write failed; the unwinding thread may hold other locks; **rejected** |
| C. Treat any audit failure as fatal (the process must abort) | The strongest fail-closed, but requires a new abort policy for the Host that does not exist today; larger than this story |

Recommendation: **A**.

**D-23-9-41 — The prepare/send split through the erased client, and permit binding (new).**

| Option | Consequence |
|---|---|
| **A. `McpClient::prepare_write` (default `NotDispatched(NoScopedTransport)`) returns a `PreparedWrite` whose `send(permit)` is the only sender and validates that the permit belongs to its scope before any I/O; S1 declares both traits, S2b implements them, the adapter owns the order P1..P9 and the bin owns P0** | Ordering is enforced by types; a request cannot be sent without a permit, nor with another operation's permit; additive, existing implementers compile |
| B. Keep one `call` and a flag in the scope | The phases cannot be separated through the erased trait |

Recommendation: **A**.

**D-23-9-42 — The claimed-transition epoch (the implementation of D-23-9-39 A; revised in revision 7).**

| Option | Consequence |
|---|---|
| **A. `activation_epoch: AtomicU64`; a leaving writer CAS-claims it odd, performs the state CAS, and an RAII guard releases it even (`e+2`, or `e` when nothing changed) on every exit including a panic; a competing leaving writer yields until release; readers require an even, stable epoch and `Running`; `try_transition_observed` exposes `Spinning`, `AfterClaim`, `AfterCas`** | At most one leaving writer in flight, so two writers cannot both make the epoch even during a transition; readers and `cancel()` stay lock-free; the public `state: AtomicU8` field is unchanged; about +15 to +35 kernel lines; a competing writer may briefly yield |
| B. Revision 6's bare double bump | **Rejected**: with two overlapping writers the epoch becomes even again before either finishes, reviving a scope |
| C. A packed state-and-epoch word | Rejected: it retypes the public `state` field, which at least 25 test sites store to directly (for example `tests/hot_swap_saga_compensation.rs:28`, `tests/unit/control_block_state.rs:17`, `tests/on_idle_substrate.rs:59`, `maos-bin/src/main.rs:15584`) |
| D. A mutex around every transition | A lock on the lifecycle path and a possible wait for readers' neighbours; contradicts D-27 A's lock-free reads |

Recommendation: **A**.

**D-23-9-43 — Correlation of intent and outcome rows (revised).**

| Option | Consequence |
|---|---|
| **A. A `call_id` in the existing `correlation_id` column of every row of one write; one canonical text encoding (26-character Crockford base32 ULID) allocated once before the intent, validated by `CallId::parse`; reconciliation groups by it and reads two intents under one id as unknown; no uniqueness proof is claimed** | Restart-safe pairing even for identical args; no schema change |
| B. Pair by suffix, pid, server, tool and args | Ambiguous across operations and restarts; rejected |

Recommendation: **A**.

**D-23-9-44 — Inspect, commit, finish the pick (revised).**

| Option | Consequence |
|---|---|
| **A. `inspect_pick` under the pending lock without consuming; the Linear lane only for `LinearNote`; `commit_pick` consumes the exact inspected notification by `seq`, sends nothing and returns owned arguments; the bin's worker body does P0 and `call_write`; `finish_pick` maps the typed result** | Reminder and Snooze are never blocked by a busy or quarantined Linear lane; a replaced notification consumes nothing; one call chain with no hidden send |
| B. Always take the Linear lane | A quarantined Linear lane would reject unrelated picks: rejected |

Recommendation: **A**.

**D-23-9-45 — Butler identity ownership (revised in revision 7).**

| Option | Consequence |
|---|---|
| **A. A runtime-owned handle: the scoped-idle capability exposes `handle: fn(&T) -> Arc<dyn Any + Send + Sync>`, and `live_scoped_identity` returns it with the generation and epoch from the same snapshot; the seam keeps no Butler clones and no identity map** | The current and revert objects are the runtime cell's and `PendingRevert`'s by construction, so failed, overlapping and reverted stages cannot evict them; no registration race; an in-flight door operation briefly holds a clone (stated) |
| B. The seam keeps the newest two attached clones (revision 6) | **Rejected**: attachment order is not publication order; two failed stages evict the live object |
| C. `Weak<Butler>` | A `Weak` of a temporary is dead; rejected |

Recommendation: **A**.

**D-23-9-46 — The honest closing-row rule (new, NEEDS AN OPERATOR RULING; refines D-23-9-38).** An unconditional closing row after a
committed intent is impossible when the closing append fails or the process dies.

| Option | Consequence |
|---|---|
| **A. The log promises only that an intent row without a closing row reads as unknown; a reply of `NotDispatched` after a committed intent is truthful about sending but may reconcile as unknown if its closing row is lost (the lane is quarantined and a payload-free stderr line `write-closing-unrecorded` is emitted); a *pending* intent append is never answered `NotDispatched`, it is `pick_outcome_finalizing` with the lane `Settling`** | Truthful replies, conservative log, no false "not sent" record; one conservative asymmetry the operator accepts |
| B. Never reply `NotDispatched` after a committed intent until the closing row is durable (reply `pick_outcome_finalizing` meanwhile, and after a failed or lost closing row too) | The log and the reply always agree, but a caller learns "not sent" less often and a quarantined lane leaves the reply at `finalizing` |
| C. Drop the closing row and let every committed-intent-without-outcome read as unknown | Simplest; reverses the ruled D-23-9-38 departure |

Recommendation: **A**.

## Re-measured kernel-delta forecast

The old zero-kernel forecast is void (the design's own scope correction). **With O1 = S the socket work is out of the
kernel**: the resource POST rides `maos-secrets`' `TimedHttp`, so `io/mod.rs` does not change and `maos-kernel-core` takes no
new direct dependency. The kernel route (a custom `ureq::TlsConnector` in `maos-kernel-core`, direct `rustls` and
`webpki-roots`, about +120 to +250 lines `[INFERENCE]`, worst case about 22,800) was **rejected** because it breaks the "no
new dependency" rule and leaves under 200 lines to the alarm.

**How the kernel is measured.** ADR-069 gates one row, `maos-kernel-core` in `xtask/kloc.toml`, as production Rust code
lines by `tokei` (`kloc.toml:1-6`; `docs/testing/proof-contract.md` "Retrospective size trend table"): `xtask kloc-check
--json` (`per_crate."maos-kernel-core"`) and the exact pin by `xtask check-kernel-baseline --json`. Every landing re-pins the
exact pin only (`xtask bless` or `scripts/repin.py --apply`). Inline `#[cfg(test)]` code counts toward the raw tokei number
(most of `mcp/mod.rs`'s 403 lines are its test module), so every new kernel test lives in `tests/`, not `src/`.

**Baseline.** Raw tokei Code for `crates/maos-kernel-core/src`: 88 files, 22,290 (includes inline tests; not the gated
number). Recorded gated value 22,212 / 24,000 after the 23.1 repairs (`[UNVERIFIED]` at this tree: `xtask` not run);
headroom 1,788, alarm headroom 788. Raw per file: `hook_dispatch.rs` 711, `control_block.rs` 516, `scheduler_loop.rs` 584,
`idle_watchdog.rs` 132, `scheduler/mod.rs` 41, `mcp/mod.rs` 403, `io/mod.rs` 168, `hot_swap/coordinator.rs` 870.
`maos-domain/src`: 70 files, 11,422; `ports/mcp.rs` 163.

**Forecast (all `[INFERENCE]`, not measured).**

| File | Why | Added lines |
|---|---|---|
| `scheduler/hook_dispatch.rs` | scope before `spawn_blocking` from one snapshot plus the stable-epoch read, stale check, cancel on timeout and drop, `BudgetExceeded` for opted-in firings, `admit_operation_scope`, `live_scoped_identity` (with the handle), `fire_on_idle_scoped` | +90 to +165 |
| `scheduler/control_block.rs` | `scoped_idle` capability and hooks with `handle`, finalizer-free constructor, the claimed-transition `activation_epoch`, `LeaveGuard`, `try_transition_observed` | +60 to +120 |
| `scheduler/idle_watchdog.rs` | `SkippedStale` in the not-stamped set; use the scoped entry | +2 to +6 |
| `scheduler/scheduler_loop.rs` | exhaustive `HookOutcome` match (`:622-628`) | +1 |
| `hot_swap/coordinator.rs` | two exhaustive matches | +2 |
| `mcp/mod.rs` | typed `McpError` arms, `OperationClass`, `WriteContext`, `call_write` with the P0..P9 sequence and the branch table, `record_outcome`, the fallible append calls | +70 to +130 |
| `api.rs` | re-exports | +1 to +3 |
| `io/mod.rs` | none under O1 = S | 0 |

Total **+226 to +427**, below the alarm: 22,212 + 427 = 22,639 against 23,000 (revision 6 omitted the claim loop, the release guard, the
observer phases and the runtime-owned handle). Outside the gated row: `maos-iac` (the fallible append, the shared guard and the core
split): **+30 to +60**; `maos-mcp/src/lib.rs` (the two trait declarations): +10; `maos-domain` (`ports/mcp.rs` only): the typed
results, `CallScope` with `Channel`, `WritePermit`, `SocketReg`, `IntentState`, the staged claim, the acquisition budget and
`CallId`: **+120 to +220**, ungated by `kloc.toml` but governed by the standing rule, reported at S1. **Stop and re-rule** if the
running gated kernel total crosses the 23,000 alarm after any kernel-touching slice (D-17).


**Measurement commands (at the landing of each kernel-touching slice):**

```
git rev-parse --short=8 HEAD
tokei crates/maos-kernel-core/src/scheduler crates/maos-kernel-core/src/mcp crates/maos-kernel-core/src/io   # per-slice raw Code, before and after
tokei crates/maos-domain/src/ports                                                                           # domain delta
xtask kloc-check --json                      # gated per_crate."maos-kernel-core" against 24,000 / alarm 23,000
xtask check-kernel-baseline --json           # exact pin; re-pin with xtask bless at landing
cargo nextest run -p xtask --locked --test recovery_lane_ceiling_rule
```

Run `xtask` from the prebuilt binary with `--locked --offline` in a scratch target dir. Record before and after per slice so
a regression is attributable.

## Evidence read (baseline)

- Proposed design (frozen): `_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md`.
- Original D-23-1-08 and AC6(g) (frozen): `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md`
  (operator clarification `:17`, D-23-1-08 `:117`, AC6(g) `:170`: "Butler's call runs on the blocking pool ... proven by a
  test that holds the token gate and asserts the runtime still completes another task").
- Landed 23.1 seams and open items: `story-mcp-oauth-client-plan.md` (in-review; its remaining hosted/macOS legs and the
  explicit "No AC6g or production scheduling claim (23.9)" in that plan's Implementation Notes).
- Existing AC6g-adjacent witnesses (all single-server, none proves scheduling):
  `crates/maos-journey-test/tests/mcp_oauth_23_1.rs` — `run_daemon` runs `maos run spirits/butler/manifest.toml --live
  --once` with **only Calendar** configured and a 45 s bound (`:1561-1600`); keyed invocation row (`:1226`); typed
  insufficient-scope (`:1243`); stderr/persisted surfaces (`:1007`); a token-endpoint hold already exists
  (`hold_token_endpoint`, `crates/maos-journey-test/src/lib.rs:1208`, used `mcp_oauth_23_1.rs:1614`, `:1670`). The gate is
  not used against the daemon's Butler. Also `crates/maos-bin/tests/butler_8_14b.rs:85`
  (`maos_run_butler_live_once_wires_mcp_port`) and `journey_butler.rs:56` (JB-2 mock MCP). The dispatcher-level side-by-side
  test is `crates/maos-kernel-core/tests/on_idle_substrate.rs:287`; wall tests are
  `crates/maos-kernel-core/tests/hook_dispatch_budget_envelope.rs` `[INFERENCE: names only; contents not read]`.

## Shared contract (fixed by S1 for kernel, domain, `maos-iac` and the `maos-mcp` trait declarations; S2c for Butler)

S1 delivers the kernel, domain, `maos-iac` and trait-declaration views and **freezes every cross-slice signature at the S1 join**
(the S2 owners code against what S1 landed, not against proposals). Names and shapes below are proposals the owner may adjust, but
the *listed behaviours* are binding, and each owner pastes the final public signatures into the Implementation Notes.

| View | Crate (owner slice) | Type | Binding behaviour |
|---|---|---|---|
| Kernel scope | `maos-kernel-core` (S1) | `pub struct FiringScope` re-exported from `api.rs`: `pid()`, `generation()`, `epoch()`, `deadline() -> Instant` (real-time wall), `is_live()`, `cancel()`, `is_cancelled()`; `pub struct LiveScoped { handle: Arc<dyn Any + Send + Sync>, generation: u64, epoch: u64 }` | Created from **one** `runtime_snapshot_with_generation()` read plus a stable-epoch read (below), so object, generation and epoch are bound at admission; the closure runs the **bound** object, never re-reads the cell. `is_live()` = not cancelled ∧ `runtime_generation()` equals the captured generation ∧ **`activation_epoch` equals the captured even epoch** ∧ state `Running` ∧ wall not passed, **atomics only (no lock)**. **Coherent read, the same as admission's:** `is_live()` reads the epoch (`SeqCst`), then the generation and the state, then the epoch again, and is true only if both epoch reads equal the captured even value; a call overlapping a transition therefore cannot combine a pre-transition epoch with a post-resume `Running` (witness T6). `cancel()` is an atomic store that never blocks and never takes a lock |
| Activation epoch (D-23-9-39 A, D-23-9-42) | `maos-kernel-core` (S1) | SCB field `activation_epoch: AtomicU64`; `try_transition_observed(expected, next, observe: &dyn Fn(Phase))` with `Phase::{Spinning, AfterClaim, AfterCas}`; the existing `try_transition` calls it with a no-op; a `LeaveGuard` (RAII) | **A claimed transition, not a bare counter.** For `expected == Running` (a *leave*): (1) loop: read the epoch `e`; if the state is not `Running` return `RaceLost` with **no bump**; if `e` is odd (another leaving writer is in flight) `yield_now` (observer `Spinning`) and retry; else CAS `e → e+1` (this **claims** the transition: at most one leaving writer holds it); (2) for target `Unloaded`, take `runtime.write()` now, under the claim, as today; (3) CAS the state `Running → next`; (4) the `LeaveGuard` releases: success stores `e+2`, a lost state CAS stores `e` (nothing changed), and a drop without an outcome (a panic in the observer) stores `e+2`. All epoch operations and the leave CAS are `SeqCst`. Entering `Running` (resume, first start) and every transition from a non-`Running` state never touch the epoch. **Readers** (`live_scoped_identity`, `admit_operation_scope`, the dispatcher's scope creation) read epoch `e1`, require it **even**, require state `Running`, re-read the epoch and require it equal to `e1`; `is_live()` compares the captured even value. Readers and `cancel()` never wait; only a *competing leaving writer* may briefly `yield_now` (the holder's work is one CAS and, for unload, the runtime write lock it already took today). **Proof sketch.** (I1) the epoch is odd exactly while a leaving writer holds the claim, and only the holder writes it between claim and release; (I2) it never decreases except a failed leave restoring the pre-claim value, which changed nothing; (I3) a successful leave leaves it at `e+2` with `e` at least the value of any earlier capture. A scope captured at an even `c` with state `Running` at both reads and equal epochs: a leave that starts later claims at `e ≥ c`, so the epoch is `> c` from the claim on and never returns to `c`; a leave that started earlier either is still holding the claim (the epoch is odd, so the capture was refused) or has released (`≥ c`'s successor), and a reader that sees the post-leave state (or a later resume) sees the claim through the acquire/release chain claim → leave CAS → resume CAS → state load → second epoch read, so its second read cannot equal its first. Two overlapping writers cannot both reach an even epoch during a transition because the second cannot claim until the first releases. **Unmediated writes** to the public `state: AtomicU8` field are forbidden in production: the only production site is `control_block.rs:590`; at least 25 test sites store it directly to set up fixtures before any scope exists (listed by the S1 scan) and are labelled fixtures; a structural source scan in S1 fails if non-test source outside `control_block.rs` names `state.store` or `state.compare_exchange`. S1 records by `lsp references` that no caller of `try_transition` or `transition` holds the SCB runtime lock or a Butler gate (a claim waiter must not wait on a lock its holder needs) |
| Butler firing handle | `spirits/butler` (S2c) | `pub trait FiringHandle: Send + Sync { fn pid(&self) -> u32; fn deadline(&self) -> Instant; fn is_current(&self) -> bool; }` | Butler never names a kernel type; S3 implements it over `FiringScope::is_live()` |
| Transport call scope | `maos-domain` `ports/mcp.rs` (S1) | `#[derive(Clone)] pub struct CallScope` (std only): `new(deadline, mutating, call_id: CallId)` (`CallId` wraps the canonical 26-character ULID text, `CallId::parse` validates it), `id() -> u64` (process-unique), `call_id()`, `deadline()`, `mutating()`, `cancel()`, `is_cancelled()`, `check_write(Channel) -> Result<(), Cancelled>`, `register_socket(Box<dyn SocketCloser>) -> Result<SocketReg, Cancelled>`, `begin_intent() -> Result<(), Cancelled>`, `intent_committed()`, `intent_failed()`, `intent_state()`, `arm_write() -> Result<WritePermit, ArmRefused>`, `WritePermit::scope_id()`, `begin_write(Channel) -> Result<(), Cancelled>`, `may_have_sent() -> bool`, `try_charge_acquisition() -> Result<(), Exhausted>`, `claim(TerminalKind) -> Result<ClaimToken, Lost>`, `begin_append(&ClaimToken) -> Result<(), Revoked>`, `take_over() -> Result<ClaimToken, NotRevocable>`, `finalize(&ClaimToken, Outcome)`, `terminal()`; `enum Channel { Resource, Auth }`; `enum IntentState { NotStarted, Pending, Committed, Failed }`; `pub trait SocketCloser: Send { fn close(&mut self); }` | **One mutex** (a leaf lock) guards `cancelled`, the socket slot, the permit and sent flags, the intent state, the acquisition count and the claim state. **`arm_write()` fails unless `intent_state() == Committed`, and after cancel or once a terminal is claimed**, so `may_have_sent()` implies a committed intent. A `WritePermit` carries its scope's `id()`; the sender validates it (`PreparedWrite::send`). `check_write(channel)` runs before every write **and every flush** attempt on every channel and returns `Err(Cancelled)` after cancel or the deadline; `begin_write(Channel::Resource)` is `check_write` plus a mark-before-attempt, conservative *may-send* marker that counts only while a `WritePermit` is held (an empty write or a flush that could emit buffered request bytes counts); `Channel::Auth` and an unarmed resource stream check but never mark. `try_charge_acquisition` allows exactly one per scope. Once set, `may_have_sent` never resets. A cancel that wins the lock first makes `begin_write` return `Err(Cancelled)` and the state stays `false` forever. Home chosen by D-23-9-23 |
| Typed results | `maos-domain` `ports/mcp.rs` (S1) | `McpError::NotDispatched(NotDispatchedReason)`, `McpError::RemoteOutcomeUnknown(UnknownDetail)`; `enum NotDispatchedReason { Cancelled, WallPassed, ProbeFailed, ProbeUnsupported, TokenRejected, TokenLifetimeInsufficient, TokenBudget, NoScopedTransport, AuditUnavailable, CapabilityUnavailable, PermitMismatch, LaneRefused, ScopeRefused }`; `struct UnknownDetail { audit: AuditState }`; `enum AuditState { Recorded, IntentOnly }` | Both pass through `McpClientAdapter` unflattened and reach the door as types, never as text; `IntentOnly` exists only after a committed intent. The door-level `pick_outcome_finalizing` is a bin reply type, not an `McpError` |
| Prepare/send split (D-23-9-41) | `maos-mcp` `src/lib.rs` (**declared by S1**, implemented by S2b) | `McpClient` gains `fn prepare_write(&self, server: &str, tool: &str, args: serde_json::Value) -> Result<Box<dyn PreparedWrite>, McpError>` with a default returning `NotDispatched(NoScopedTransport)`; `pub trait PreparedWrite: Send { fn send(self: Box<Self>, permit: WritePermit) -> Result<McpCallResponse, McpError>; }` | `prepare_write` does everything before the intent (negotiation, the probe, token acquisition) and sends **no mutating byte**; `send` takes the permit by value, **validates `permit.scope_id()` against the scope it was prepared with before any I/O** (`NotDispatched(PermitMismatch)`), and is the **only** method that sends the request; a `PreparedWrite` carries the exact lease and era it will use, so `send` never calls `current()` or mints. Existing implementers compile unchanged (default method) |
| Fallible audit append (D-23-9-40) | `maos-iac` `adapter/transparency_log.rs` (**S1**) | `TransparencyLogAdapter::try_append_mcp_write_row(&self, spirit_pid, capability_token, call_id: &CallId, intent: &str, payload: &[u8], origin) -> Result<LogBeforeDeliver<()>, AuditAppendError>` and `enum AuditAppendError { WriteFailed, Duplicate }`; **no caller-supplied `FrameKind`** | The kind is fixed to `McpInvocation`. A private helper `deny_distillate(kind)` is **extracted from the existing inline guards** and called by every existing public writer and by the new method (one guard path, not a copy). The private row writer is split into `try_insert_frame_row_with_correlation(..) -> Result<FrameRowWrite, rusqlite::Error>`; the existing `insert_frame_row_with_correlation` keeps its **sealed-id branch and its `Duplicate` return exactly as today** and becomes that call plus the **same** `panic!` on `Err`; routed side-row transactions, `insert_consent_rupture` and `halt_on_duplicate` are untouched. The new method returns `Err` instead of panicking; `LogBeforeDeliver` is constructed **only** on `Ok`, so the I2 typestate still gates delivery. The error carries no SQL text or payload |

### One authoritative write sequence (owners in brackets)

```
door thread [S3]                       lane worker job body [S3 for P0; S1 call_write for P1..P9; S2b prepare/send]      waiter [S3]
 D1 live_scoped_identity → LiveScoped
 D2 authz checks
 D2b inspect_pick → PickPlan
 D3 admit_operation_scope(scb,&live)
 D4 call_id (canonical ULID text), lane lease/state
 D5 commit_pick(plan) → args  (records, consumes, sends nothing)
 D6 submit job ─────────────────▶       P0  liveness check, mint capability, build WriteContext  ── fail:
                                              NotDispatched(CapabilityUnavailable), no rows
                                         P1  prepared = client.prepare_write()  ── probe, ≤1 acquisition, 0 mutating bytes, 0 rows
                                         P2  scope.begin_intent()  NotStarted→Pending (refused after cancel/claim)
                                         P3  try_append_mcp_write_row(intent, call_id)  ── fail: intent_failed(),
                                               NotDispatched(AuditUnavailable), nothing sent
                                         P4  scope.intent_committed()  Pending→Committed
                                         P5  permit = scope.arm_write()  (refused unless Committed and not cancelled/claimed)
                                         P6  prepared.send(permit)  ← the ONE send; validates the permit's scope id first
                                         P7  classify (branch table)
                                         P8  claim → begin_append → outcome row (same call_id) → finalize        wall: cancel, wait
                                         P9  ack                                                                  WRITE_ACK_GRACE, then
                                                                                                                  the knowledge table
```

S2b does **not** arm and does not know the intent; S1 does not probe; P0 is not inside the adapter. Anything that sends a mutating
byte holds the permit only P5 can produce, and `may_have_sent()` implies the intent is `Committed` (enforced by `arm_write`).

### Audit rows and correlation (D-23-9-38, D-23-9-43, D-23-9-46)

Every row of one write carries the same `call_id` in the `correlation_id` column. **Canonical encoding:** the 26-character Crockford
base32 ULID text, allocated once at D4 and used verbatim by both appends and by reconciliation; a validated `CallId::parse` rejects
anything else. Rows: the intent row (`mcp:<server>/<tool>#intent`) and at most one outcome row: success or tool error
(`mcp:<server>/<tool>`, as today), a JSON-RPC error answer (`#server_error`), `#unknown` or `#not_dispatched`. **Reconciliation
algorithm** (a reference function in S1's tests, `reconcile_write_rows`): group rows by `call_id`; exactly one intent with one
outcome is read by the outcome; exactly one intent with no outcome **reads as unknown**; more than one intent under one id reads as
unknown for all. ULID uniqueness is probabilistic (48-bit time plus 80 random bits) and no mathematical guarantee is claimed.
Reads and the read class are unchanged.

**What is durable and what is only a reply (honest rule).** A reply can be more informative than the log. The log promises only
this: *an intent row without a closing row reads as unknown.* A reply of `NotDispatched` after a committed intent is truthful about
sending, but if its closing `#not_dispatched` row cannot be written (append failure, worker death, crash) the log still reads it as
unknown; that conservative asymmetry is stated, tested, and put to the operator as D-23-9-46.

### Terminal protocol (staged intent and staged claim)

`WriteContext { token, server, tool, args, call_id }` is **built by P0 in the bin's job body and passed in**; `McpClientAdapter::
{with_class, call_write, record_outcome}` are S1's; `call_write<T>(&self, scope: &CallScope, ctx: WriteContext, extract: &dyn
Fn(&McpCallResponse) -> Result<T, ExtractError>) -> Result<T, McpError>` calls `extract` **only** for an answered response. The
worker owns the intent append (P2 to P4); no network lock is ever held across audit I/O (R3). `RemoteOutcomeUnknown` and
`AuditState::IntentOnly` are produced **only** when `may_have_sent()` holds, which implies a committed intent.

Claim stages: `Open → Claimed{kind, owner, Held} → Claimed{.., Appending} → Final`. `take_over()` succeeds only on `Held`.

**What the waiter may conclude at the wall** (cancel has been issued, so `arm_write()` can no longer succeed):

| Scope state | Known | Waiter action | Reply |
|---|---|---|---|
| intent `NotStarted` or `Failed` | no intent row exists | claim `NotDispatched`, no row | `NotDispatched(reason)` |
| intent `Pending` after `INTENT_GRACE` | **unknown whether the intent row committed** | **no claim**; lane `Settling` | `pick_outcome_finalizing` (never `NotDispatched`); nothing was sent |
| intent `Committed`, `may_have_sent()` false | row exists, nothing sent | claim `NotDispatched`; helper appends `#not_dispatched` | `NotDispatched(Cancelled)`; a failed closing append sets `Quarantined` (stderr `write-closing-unrecorded`) and the log reads unknown |
| intent `Committed`, `may_have_sent()` true | possibly sent | claim `Unknown`; helper appends `#unknown` | `RemoteOutcomeUnknown`, `IntentOnly` until the append result is known |

When a worker resumes with a `Pending` intent (the append finished late) it records `Committed`, then, because the scope is
cancelled, claims `NotDispatched` and appends the closing row, and the lane returns to `Open` only after that append succeeds and
the lease acks; if it never resumes, the lane stays `Settling` until restart.

| Branch (worker end state) | Claimant and row | Typed return | Waiter at the wall | Late worker |
|---|---|---|---|---|
| P0 capability or mint error | none; no row | `NotDispatched(CapabilityUnavailable)` | intent `NotStarted`: may claim `NotDispatched`, no row | loses the claim, returns quietly |
| P1 prepare failure (probe, token, no scoped transport) | none; no row | `NotDispatched(reason)` | as above | as above |
| P3 intent append fails | none; no row; state `Failed` | `NotDispatched(AuditUnavailable)` | `Failed`: may claim `NotDispatched`, no row | — |
| P5 permit refused (cancelled or claimed) | worker claims `NotDispatched`; `#not_dispatched` row; a failed append sets `Quarantined` | `NotDispatched(Cancelled)` | whoever claims first; the loser discards | — |
| P6 `send` fails before the marker (incl. `PermitMismatch`) | worker claims `NotDispatched`; `#not_dispatched`; a failed append sets `Quarantined` | `NotDispatched(reason)` | as above | — |
| `send` returns an answer (incl. MCP `isError`) and recheck and `extract` succeed | worker claims `Returned`; success row | `Ok(T)` | reads `Final` after the ack | — |
| answer, but recheck or `extract` fails | worker claims `Unknown`; `#unknown` | `RemoteOutcomeUnknown` | reads `Final` | — |
| `send` returns a matching JSON-RPC error | worker claims `Returned`; `#server_error` | `ServerError` | reads `Final` | — |
| `send` returns `RemoteOutcomeUnknown` (any post-marker end state) | worker claims `Unknown`; `#unknown` | `RemoteOutcomeUnknown` | reads `Final` | — |
| Worker claimed `Held`, hangs past `FINALIZE_GRACE` | the waiter by `take_over()`; its helper appends | per the table above | takes over | `begin_append` fails; discards all |
| Worker `Appending` and slow past `FINALIZE_GRACE` | nobody (never revoked) | `pick_outcome_finalizing` | stops waiting | finalizes later; a hang is a residual |
| Worker panics holding a claim | the lane guard's `Drop` finalizes state-only (`Unknown(IntentOnly)` if `may_have_sent()`, else `NotDispatched`); no I/O in `Drop`; lane `Quarantined` | per the claim | reads `Final` | — |
| Worker panics with a `Pending` intent | no claim; lane `Quarantined`; stderr `write-intent-unresolved` | `pick_outcome_finalizing` | as the table above | — |
| Cancel races `begin_write` | the scope mutex orders them | as above | | |

**Reporting (D-23-9-30).** The waiter spawns **one** helper thread to append the outcome or closing row and sets the lane `Settling`
atomically **before** it reports (a spawn failure sets `Quarantined`). It waits up to `APPEND_REPORT_BOUND`: success reports
`AuditState::Recorded` for an unknown outcome; failure reports `IntentOnly` (unknown outcome) or `NotDispatched` (closing row) and sets
`Quarantined`, with the payload-free stderr line **selected by row kind**: `write-outcome-unrecorded` when the failed row is a
sent/unknown outcome, `write-closing-unrecorded` when it is a `#not_dispatched` closing row, and `write-intent-unresolved` for an
unresolved pending intent; no diagnostic contains a payload. No answer within the bound reports `IntentOnly` (unknown outcome) and
the lane **stays `Settling`**, so no new write is
admitted until the append and the lease ack resolve it (`Settling → Open` on success plus ack; `Quarantined` on failure; a hung
helper keeps `Settling` until restart). A later append result never rewrites a report already returned.

### Scoped transport graph (M1, D-23-9-32)

`McpClientImpl` holds `Arc<dyn McpTransport>` keyed by transport id, so a per-call view cannot name a concrete transport. Design (S2b):

- `McpTransport` gains a default method `fn scoped(&self, view: &ScopedIo) -> Option<Arc<dyn McpTransport>> { None }`, where
  `ScopedIo { scope: CallScope, resource: Arc<dyn IoSubsystemPort>, oauth: Option<Arc<dyn IoSubsystemPort>> }`. Non-HTTP transports
  keep the default; a scoped call on a transport that returns `None` is refused as `NotDispatched(NoScopedTransport)`.
- `StreamableHttpTransport` moves its era cache and its OAuth client into one `Arc<Shared>`; `scoped` returns a new transport over
  the **same** `Arc<Shared>` with the scoped `resource` I/O. The era becomes `enum Era { Unknown, Modern, Legacy(LegacySession) }`
  (today `legacy: None` means "modern or never probed", `streamable_http.rs:55-64`, `:393-415`).
- `OAuthClient` (non-`Clone`) splits into `OAuthClient { shared: Arc<OAuthShared>, io }`; `OAuthShared` holds config, discovery
  cache, token cell and the flight (**no per-call state**); `OAuthClient::with_io(&self, io) -> OAuthClient` clones the `Arc`.
  The acquisition budget is **not** in shared state: `OAuthClient::acquire_scoped(&self, scope: &CallScope)` charges
  `scope.try_charge_acquisition()` **only when this call starts leading a fresh acquisition**; a joiner of an in-flight flight is not
  charged; a cancelled leader resolves the flight with failure and publishes no token, and a waiter may then lead **one**
  acquisition charged to its own scope. No entry outlives its scope (finding 14).
- `McpClientImpl::scoped(&self, io: ScopedIo) -> ScopedMcpClient` maps every transport through `scoped`; `ScopedMcpClient`
  implements `McpClient` including `prepare_write`; it assumes one client per server (`main.rs:1343-1368`), confirmed by S2b first.

### Who cancels (H4)

| Source | Mechanism | Owner |
|---|---|---|
| Dispatcher timeout branch (`hook_dispatch.rs:713-729`) | `FiringScope::cancel()` (atomic store) before returning `BudgetExceeded`; the dispatcher never waits on the Butler gate or any Butler lock | S1 |
| Dispatch future dropped (`--once` root drop, `main.rs:7541-7543`) | a drop guard calls `cancel()` (atomic store) | S1 |
| Replacement | `is_live()` reads the generation atomic | S1 (read), S3 (observes) |
| Pause, unload, shutdown | `is_live()` reads the **claimed-transition epoch** and the state; a resume cannot revive the scope | S1 (read), S3 (observes) |
| The wall | the bin waiter `recv_timeout(min(poll, remaining))` against `FiringScope::deadline()`; it cancels the `CallScope` at the first wake at or after the wall; every I/O deadline is itself the absolute wall and `check_write` refuses after it | S3 |
| Socket close | the bin waiter, on the first poll that sees `!is_live()`, calls `CallScope::cancel()` | S3 |
| DNS | the concrete `ScopedResolver` checks `scope.is_cancelled()` before and after resolution and clamps its deadline; a late answer is refused before bind and dial | S3 |

**Cancel versus publication admission.** `cancel()` never waits. The publication check is made inside the Butler gate and reads the
cancel flag: cancel before the check refuses the publication; cancel after it lets the admitted publication finish (D-09, and the
weaker guarantee ruled in D-23-9-27 A). The dispatcher returns at its Tokio wall regardless of any gate holder; the plan does not
claim the gate holder's local work is time-bounded.

### Scoped OAuth and DNS (H2)

Per call, S3 builds **two** scoped I/O views, both through `PolicedIo` with a per-call resolver view:

- resource view: `TimedHttp::for_oauth(..)`-routed inner (a literal address is sent directly by `PolicedIo::through`, not via `bind`,
  `outbound.rs:378-398`) with `.scoped(scope, 10 MiB, Channel::Resource)`;
- OAuth view for discovery, metadata and token: the same with `.scoped(scope, 64 KiB, Channel::Auth)` and the existing per-server
  OAuth policy; handed to `OAuthClient::with_io`.

The resolver view is the **concrete** `ScopedResolver { inner: BoundedResolver, scope: CallScope }` implementing `ResolveHost`
(S3, `butler_lanes.rs`): it resolves with `min(RESOLVE_DEADLINE, scope remaining)` using `BoundedResolver::with_deadline`
(`bounded_resolver.rs:134-140`) and re-checks the scope after the answer.

### Lock order and publication linearization (H1, H4; D-23-9-27 A, ruled)

There is **no lifecycle fence**: the fence of revision 3 deadlocks against the swap commit, which holds the scheduler map's write
lock while calling `publish_runtime_if_current` (`hot_swap/coordinator.rs:497-510`, `:525-530`, `:964-968`), while a gate holder's
scalar write resolves its PID by name under `Scheduler::resolve_pid`'s map read lock (`main.rs:482-491`, `:520-549`,
`scheduler_loop.rs:187-194`). The table states **invariants S1 must verify against the real code**, not a proof; the commit also
takes runtime publication locks, journals and registers a monitor under the map write lock (`coordinator.rs:508-581`), and a gate
holder reaches capability, halt, transparency-log, journal and ledger locks, so S1 records the real nested graph before code.

| Layer | Lock | Rule |
|---|---|---|
| Kernel | `Scheduler.spirits` map `RwLock` → SCB runtime-cell `RwLock` | the existing order of swap commit and revert; **R1: never held while taking any Butler lock, the seam lock, the gate or the scope mutex** |
| Kernel atomics | `runtime_generation`, `activation_epoch`, state CAS, `FiringScope.cancelled` | lock-free; the only liveness inputs |
| Butler | `PublicationGate` → Butler state mutexes → scalar port locks → capability, halt, TL, journal, ledger locks the port reaches → **scheduler map read lock** via `resolve_pid` | **R2: nothing under the gate takes a kernel write lock or waits for a kernel transition**; the gate also wraps the pick's ledger and attestation path (`lib.rs:1568-1600`) |
| Adapter | capability registry and transparency-log locks used by `call_write`, `record_outcome` and the audit appends | **R3: taken on the worker or waiter thread only, never under the gate, the scope mutex or any network lock** |
| Leaf | `CallScope` mutex | **R4: never held while taking any other lock**; `close()` under it is a socket shutdown only |

**Linearization (ruled, D-23-9-27 A).** The liveness check inside the gate is the admission point. An admitted publication finishes
(D-09) even if a replacement, pause or cancel follows; the gate serializes publications and every one re-checks inside it, so a
stale publication never lands after a newer generation's publication, but it **can land after the transition instant and before the
successor's first publication**. This weaker guarantee is the operator's accepted ruling and is not strengthened here.

### Live identity of the current Butler (H3, D-23-9-33, D-23-9-45)

The runtime cell and `PendingRevert` already own the published and the revert objects; the plan **adds no second owner**. The
scoped-idle capability exposes a function-pointer `handle: fn(&T) -> Arc<dyn Any + Send + Sync>` (no TLS, matching `FiringHooks<T>`),
and `HookDispatcher::live_scoped_identity(&scb)` returns `LiveScoped { handle, generation, epoch }` computed from the one
`runtime_snapshot_with_generation()` read plus the stable-epoch rule. The door downcasts the handle to the Butler; a staged object
that failed to commit is not in the cell and so is never returned, and after a revert the cell holds the predecessor, so its
handle is returned. No seam map, no recency rule, no registration, no callback. An in-flight door operation keeps its handle clone
until its own bounded return, then drops it; any other owned clone, worker or append work, and the audit drain, obey their separately
stated shutdown and `Settling` behaviour, and **no hard drain-time bound is claimed** (stated residual).

### Scoped-opt-in rule (M1, M7; D-23-9-34)

The stale refusal (`SkippedStale`, never stamped), the pre-body check and the `BudgetExceeded` reclassification apply only to objects
that declare scoped-idle hooks **and only** for `on_idle`. Detection is a **pre-dispatch capability method** on `AnySpiritObj`,
`fn scoped_idle(&self) -> Option<ScopedIdleRef<'_>>` (default `None`), read from the bound object at admission before queueing;
`make_spirit_obj_with_scoped_idle(spirit, hooks)` installs it (finalizer-free; `control_block.rs:304-316`). The idle watchdog and the
`--once` root call `fire_on_idle_scoped(&Arc<SCB>)`. The existing `fire_on_idle(&SCB)` is kept for callers that hold no `Arc`; it fires an
opted-in object through its unscoped `on_idle`, and **a Butler with a live port makes no network call on that path** (S2c). S1
enumerates every `fire_on_idle` caller. `on_schedule`, frames and swap hooks keep resolving the active object at execution time
(`control_block.rs:520-524`; `schedule_watchdog.rs:408-413`); the worker spirit (`supervision.rs:1832-1840`) and WASM objects are
unchanged. The dispatcher's wall stays Tokio's (paused-clock tests unchanged); sockets and the waiter use the real `Instant`.

## Implementation order (slices) and compilation checkpoints

`S0` rulings (recorded in "Rulings (2026-12-06)") → `T1` non-Claude re-review of revision 7 and the rulings on D-23-9-40 and 46 → `S1`
(one owner, sequential) → `S2a ∥ S2b ∥ S2c` (three crates, disjoint files) → `S3` bin wiring (the only slice that edits `main.rs`) →
`S4` witnesses → `S5` gates and evidence → independent code and evidence review (`T9`). The old `T6` is dissolved into `S2b`. 23.1's
transport code must be final before `S2b` starts. No slice runs a full build or suite mid-flight; the integrator runs the checkpoints
below once at each join.

**Compilation checkpoints.**

1. After `S1`: the **whole workspace compiles**. `S1` owns every exhaustive-match arm and call site its additive changes break
   workspace-wide (including inside the `S2` crates, mechanical arms only), declares the `maos-mcp` trait changes (`prepare_write`,
   `PreparedWrite`) as additive default methods, and records the caller lists and the frozen signatures in the Implementation Notes.
2. **While `S2a`, `S2b` and `S2c` run concurrently**, only **package-scoped** checks are valid: `-p maos-secrets` (features
   `timed-http` and `http-kms`), `-p maos-mcp --features oauth`, `-p butler`; `S2c`'s `ButlerMcpPort` and `ButlerSeam::attach` cutover
   leaves `maos-bin` and every other implementer or caller non-compiling until `S3`.
3. After `S3`: the whole workspace compiles and the bin tests run. Both scoped call sites are proven: the idle watchdog in `S1`'s kernel
   test, the `--once` root in `S3`'s bin test.

### S0 — rulings and review

The operator's rulings of 2026-12-06 are recorded in "Rulings (2026-12-06)" and are kept unchanged. Reviews of revisions 5 and 6
returned REJECT on design defects; revision 7 applies the second. The scoped re-review of revision 7 reported no HIGH finding
(APPROVE WITH CHANGES, text-only edits applied) and the operator ruled D-23-9-40 A and D-23-9-46 A, so the gate for `S1` is met and the
plan status is `ready-for-dev`.

### S1 — kernel, domain, audit and trait declarations (one owner, sequential)

**Files owned.** `crates/maos-kernel-core/src/scheduler/{hook_dispatch,control_block,idle_watchdog,scheduler_loop}.rs`,
`crates/maos-kernel-core/src/hot_swap/coordinator.rs` (`:325-331`, `:470-476`), `crates/maos-kernel-core/src/mcp/mod.rs`,
`crates/maos-kernel-core/src/api.rs`, new test `crates/maos-kernel-core/tests/firing_scope_23_9.rs` (kernel tests stay out of `src/`);
`crates/maos-domain/src/ports/mcp.rs`; **`crates/maos-iac/src/adapter/transparency_log.rs`** and new test
`crates/maos-iac/tests/fallible_append_23_9.rs`; **`crates/maos-mcp/src/lib.rs`** (the `prepare_write` and `PreparedWrite` declarations
only); compile-only migrations in `crates/maos-bin/src/supervision.rs` (`:1832-1840`) and `crates/maos-bin/src/hook_pump.rs`
(`:505-554`); **mechanical exhaustive-match arms in every other crate including `maos-mcp`, `maos-secrets`, `spirits/butler`**. S1
**records in the Implementation Notes** (by `lsp references`): every caller of `fire_on_idle`, every `ButlerSeam::attach` caller, every
`ButlerMcpPort` implementer (each with its migrating slice), and the **real nested lock graph** reachable from a gate holder
(`main.rs:520-563`, `capability/working_memory/orchestrator.rs:53-94`, `halt/mod.rs:526-592`, `spirits/butler/src/lib.rs:1302-1342`,
`:1568-1600`) against R1 to R4.

**Consumes.** Nothing new.

**Delivers.** `FiringScope` and the claimed-transition `activation_epoch` with `try_transition_observed`; `HookDispatcher::
live_scoped_identity` (returns `LiveScoped { handle, generation, epoch }`) and `admit_operation_scope`; `HookOutcome::SkippedStale`;
the pre-dispatch `scoped_idle` capability with `ScopedIdleHooks<T> { idle, handle }`, `make_spirit_obj_with_scoped_idle` and
`fire_on_idle_scoped`; the idle watchdog calling the scoped entry; `CallScope`, `WritePermit` (with its scope id) and every type in
the contract table; `OperationClass`, `WriteContext`, `McpClientAdapter::{with_class, call_write, record_outcome}` (`call_write`
receives an already built `WriteContext`; P0 belongs to the bin); the `maos-iac` fallible append with the shared I11 guard; the
`maos-mcp` trait declarations. **No lifecycle fence.**

**Public kernel entry for a non-hook scope (O3).** `HookDispatcher::admit_operation_scope(&self, scb: &Arc<SpiritControlBlock>,
live: &LiveScoped) -> Result<Arc<FiringScope>, ScopeRefusal>`. The wall is the existing firing ceiling, `hook_cap_seconds(scb,
"on_idle")` = `min(effective cap, firing_ceiling_seconds, 30 s)` (`hook_dispatch.rs:449-461`). It refuses a non-running SCB, an odd
or unstable epoch, and a generation or epoch different from `live`; it creates no blocking task, timer or lease. **A scope is an
execution bound, never an authorization.**

**Acceptance.** `firing_scope_23_9`: AC-N1 in full (T1 to T6 and the lock control, see the witness table). Adapter tests with a fake
`McpClient` implementing `prepare_write`: `Read` and `Write` recheck paths, `call_write` finalization, every row of the branch
table and the race table (the terminal cell as a **control**; the real lane-guard panic test is S3's), the intent-first order, the
honest closing-row cases, the outcome-row failure path using the **real** `maos-iac` failure, `arm_write` refused before
`Committed`. `maos-iac` `fallible_append_23_9`: (1) `try_append_mcp_write_row` returns `Err(WriteFailed)` on a real SQLite failure
(a second connection drops the table of a file-backed log) and the row carries the `correlation_id`; (2) **I11 negative**: the new
API has no `kind` parameter and an integration test shows the shared `deny_distillate` helper is the one every existing public
writer and the new method call (the existing Distillate-forgery panics still fire for the generic and routed writers); a positive
correlated `McpInvocation` write; (3) **existing callers unchanged**, each with its current behaviour: the panicking wrappers
panic on the same failure, `insert_frame_event_with_id` returns `Duplicate` for a duplicate key and for a sealed id,
`insert_routed_frame` rolls back side rows on failure, `insert_consent_rupture` keeps its atomic pair, and `halt_on_duplicate`
still halts on a kernel-minted id collision. A kernel watchdog test shows the scoped entry is used; existing kernel and `maos-iac`
tests unchanged; the workspace compiles (checkpoint 1). Kernel and `maos-iac` deltas measured; the nested-lock record present; S1
records by `lsp references` that no caller of `try_transition` or `transition` holds the SCB runtime lock or a Butler gate.

**Plants.** AC-N1's single sites 1 to 5, 6a and 6b; drop the drop-guard `cancel()`; remove the intent append from `call_write`; remove the
`begin_append` revocation; make `arm_write()` ignore the intent state (the ordering case reddens). **I11 (revision 7 review):** the new
method has no `kind` parameter and supplies `McpInvocation` unconditionally, so removing its guard call cannot make a Distillate row
writable and is **not** counted as a proven-red plant; its fixed kind and no-kind public signature are a **structural control** (a
compile-time signature assertion and a source scan for a `FrameKind` parameter). The proven-red plants are one site each in the
**existing** generic entries: remove the `deny_distillate` call from `insert_frame_event_with_correlation`, from
`insert_frame_event_with_id`, and from `insert_routed_frame_correlated`, one at a time, and require the corresponding existing
Distillate-forgery witness to redden.

### S2a — `maos-secrets` socket (parallel after S1)

**Files owned.** `crates/maos-secrets/src/http_kms.rs`, new `crates/maos-secrets/src/timed_http.rs`, `crates/maos-secrets/src/lib.rs`,
`crates/maos-secrets/Cargo.toml`, `crates/maos-secrets/tests/` (new `scoped_socket_23_9.rs`). **Not** `crates/maos-bin/Cargo.toml` (S3).

**Consumes (from S1, exact).** `maos_domain::ports::mcp::{CallScope, Channel, SocketCloser, SocketReg, Cancelled}`. Nothing from `maos-mcp`.

**Delivers (exact).**

- `TimedHttp::scoped(&self, scope: CallScope, max_response: usize, channel: Channel) -> TimedHttp`: absolute deadline
  `min(scope.deadline(), now + existing caps)`; `connect` clamped to the remaining wall (`http_kms.rs:294-298`); a test seam
  `effective_connect_timeout()`.
- `bind` propagates the scope, the cap and the channel (`:497-509`). The literal route (`for_oauth`) also accepts `.scoped`, because
  `PolicedIo` sends literal IPs directly to the inner port.
- The registry: `DeadlineTls::connect` (`:171-192`) takes the socket and calls `scope.register_socket(..)` before any write;
  `Err(Cancelled)` ends the exchange as `IoError::Timeout` before TLS or request bytes; the `SocketReg` is dropped at the exchange end.
- The write checks and the marker sit **above** TLS: the connector wraps the stream it returns (rustls stream, or the plain
  `DeadlineSocket` for `http`) in a writer that, before **every `write` and every `flush`** on **every** channel, calls
  `scope.check_write(channel)` and refuses with `IoError::Timeout` after cancel or the deadline (`flush` can drive buffered TLS
  output, `http_kms.rs:220-232`); only on a `Channel::Resource` view **while a `WritePermit` is held** does the same call also set the
  sticky may-send flag (an empty `write` or a `flush` counts: conservative, a false positive only inside the armed exchange). `Auth`
  and an unarmed resource stream check but never mark. The check is not atomic with the syscall: a cancel between them is handled
  by the socket shutdown. `max_idle_connections(0)` stays on the scoped agent (R6).
- Response cap passed in (`max_response`); `new` and `for_oauth` keep 64 KiB. The scoped `read_capped` collects into `Zeroizing`
  chunks, then one final `Zeroizing` buffer; the 64 KiB paths keep the single fixed allocation. `PolicedIo` refuses a 3xx as a
  transport error (`outbound.rs:424-463`); classified for a write in S2b.
- Feature graph per D-23-9-21 B: `timed-http = ["dep:ureq", "dep:rustls", "dep:webpki-roots", "dep:zeroize"]`; `http-kms =
  ["timed-http", "dep:serde_json", "dep:base64", "encrypted-file"]`; `lib.rs` gates every helper and import moved out of `http_kms`
  and keeps `TimedHttp` and `Timeouts` re-exported from `http_kms`.

**Acceptance.** `scoped_socket_23_9` (AC-N3a, AC-N4 socket leg): loopback fixtures held per phase; cancel closes the registered
socket; a late-registered socket writes nothing; **cancel before a `write` and before a `flush` on the `Auth` channel and on an
unarmed resource stream: the peer receives no bytes**; `begin_write` is `false` until the first write or flush attempt under a permit on
the resource channel and stays `false` for unarmed and auth traffic, on TLS and plain HTTP; **a controlled failed header write and a
partial body under a permit: the marker is set and the fixture received no complete request**; an interleaved old-release /
new-register / cancel sequence; literal HTTP and HTTPS and a named host via `bind`; the default 64 KiB cap on `TimedHttp::new`; the
scoped growth zeroizes its chunks; two sequential exchanges open two connections (structural R6 control). Existing `maos-secrets`
tests unchanged. Package check: `-p maos-secrets` under `timed-http` and `http-kms`.

**Plants.** (a) per-exchange timeout instead of the scope deadline; (b) register the socket after the first write; (c) wrap the lower
`DeadlineSocket`; (d) release by slot instead of by token; (e) let the `Auth` channel call `begin_write`; (f) `check_write` skips the
`Auth` channel; (g) `check_write` skipped on `flush` (the flush-after-cancel case reddens).

### S2b — `maos-mcp` protocol (parallel after S1)

**Files owned.** `crates/maos-mcp/src/transport/streamable_http.rs`, `crates/maos-mcp/src/client.rs`,
`crates/maos-mcp/src/oauth/mod.rs`, `crates/maos-mcp/src/transport/mod.rs`, new `crates/maos-mcp/tests/scoped_call_23_9.rs`. **Not**
`crates/maos-mcp/src/lib.rs` (S1 declared the traits).

**Consumes (from S1, exact).** `CallScope` (all methods), `WritePermit`, `Channel`, `McpClient::prepare_write`, `PreparedWrite`,
`McpError::{NotDispatched, RemoteOutcomeUnknown}`, `NotDispatchedReason`. It names no `maos-secrets` type.

**Delivers (exact).**

- The scoped transport graph (`McpTransport::scoped`, `ScopedIo`, `Shared`, `Era`, `OAuthClient::with_io` and `acquire_scoped`,
  `McpClientImpl::scoped`, `ScopedMcpClient`) and **`ScopedMcpClient::prepare_write`** returning a `PreparedWrite` that holds its
  `CallScope`, the era, the lease and the encoded request. **`send(permit)` first validates `permit.scope_id() == scope.id()` and
  returns `NotDispatched(PermitMismatch)` before any I/O otherwise**, then sends the one request. **S2b never calls `arm_write`**:
  only the adapter does (P5). Existing signatures for Researcher and KMS callers do not change.
- One immutable `CallScope` is threaded through `invoke`, `post_oauth`, `initialize`, `legacy_call`, `modern_call`, the flight leader
  and waiter, discovery and repair. No retry recomputes a deadline. `oauth/mod.rs` `current` and `after_unauthorized` (`:376`,
  `:385`) take the scope's remaining time; the flight wait (`:260-275`) is clamped to the scope.
- **Replay sites (H2).** Scanner loops at `:689`, `:710`, `:744` are not retry code.

  | Site | Code | Today | Mutating call after this slice |
  |---|---|---|---|
  | R1 | `invoke`, modern call answers a non-reserved 400 → `initialize` → `legacy_call` (`:406-412`) | resends the body | never: the response ends the call |
  | R2 | `invoke`, cached-legacy call gets `ModernRejection` → `modern_call` (`:397-404`) | resends | never |
  | R3 | `legacy_call`, 404 with a session id → `initialize` → resend (`:379-388`) | resends | never |
  | R4 | `post_oauth`, one 401 retry (`:278-291`) | resends with a token | **never in `send`** (O2); a 401 on a sent write is unknown (D-23-9-28). The **probe** has its own bounded challenge round below |
  | R5 | `McpClientImpl::call`, other transport error walks `fallback_transport` (`client.rs:114-139`) | resends | skipped when `scope.mutating()` |
  | R6 | ureq recycled-connection prelude retry (`unit.rs:256-276`) | resends on a stale pooled socket | structurally impossible (`max_idle_connections(0)`, `http_kms.rs:290-294`); a **structural control** |

  Reads keep today's behaviour at R1–R5.
- **`prepare_write`, the probe contract (finding 4).** Runs when the era is `Unknown` or no usable token is cached or its **known**
  remaining lifetime is below `scope remaining + TOKEN_MARGIN`. **Logical probe methods: at most two**: `tools/list`, then `ping`
  once only if `tools/list` is answered "method not found" or the reserved modern rejection; both failing is
  `NotDispatched(ProbeUnsupported)`. **One challenge round is allowed for the probe only**: `current()` returns no token before the
  first 401 (`oauth/mod.rs:370-377`), so the probe's first 401 with a challenge drives discovery and **one** acquisition
  (`acquire_scoped`, charged to this scope), then the **same logical probe is retried once** with the token; a second 401 is
  `NotDispatched(TokenRejected)` and a second acquisition is `NotDispatched(TokenBudget)`. A **known** lifetime shorter than the
  remaining wall plus the margin is `NotDispatched(TokenLifetimeInsufficient)`; an **absent** lifetime is accepted (D-23-9-35).
  The exact cold sequences are asserted by the tests and recorded in the Implementation Notes:
  *cold modern OAuth*: probe POST (no token) → 401 + challenge → discovery GETs per the 23.1 flow → one token POST → probe POST with
  the token → 200 → *(adapter: intent row, permit)* → the one mutating POST.
  *cold legacy OAuth*: probe POST (no token) → 401 → discovery → one token POST → probe POST with the token → non-reserved 400 →
  `initialize` POST → `initialized` notification POST → legacy `tools/list` POST → *(intent row, permit)* → the one mutating legacy POST.
  **The mutating request is never retried and `send` never calls `current()`, `after_unauthorized` or the mint**; it uses the lease the
  `PreparedWrite` holds.
- **Closed classification of `send`'s end state** (*after `may_have_sent()` is true every end state is `RemoteOutcomeUnknown` unless
  listed as definitive*):

  | End state | Class |
  |---|---|
  | scope cancelled, wall passed, or any step before the permit's first write or flush attempt failed, with `may_have_sent() == false` | `NotDispatched(reason)` |
  | 2xx, well-formed JSON-RPC response with the matching id and well-formed content (including MCP `isError: true`) | `Ok(McpCallResponse)` (a definitive answer) |
  | a well-formed JSON-RPC error object with the matching id | `ServerError` (definitive) |
  | after the marker: timeout, disconnect, cancel, no response, 1xx, 3xx (including `PolicedIo`'s refusal), 4xx including 400, 401, 403 (typed or generic), 404, 409, 422, 5xx | `RemoteOutcomeUnknown` |
  | after the marker: undecodable, oversize, credential-reflecting or mismatched-id body, unexpected envelope | `RemoteOutcomeUnknown` |
  | a failure after the marker but before any byte was written | `RemoteOutcomeUnknown` (the marker is may-send, never narrowed) |

  Malformed result **content** is decided by the adapter's `extract` (S1), and recheck and audit failures by S1; S2b never returns them.

**Acceptance.** `scoped_call_23_9` (AC-N3b, AC-N7 protocol leg) with **scripted ports** (a labelled control; the real resolver and
the real adapter graph are exercised in S3): both cold sequences asserted exactly with one mint and zero mutating bodies before the
permit; **cancelled cold probes** (during the 401, discovery, the token exchange, `initialize`) leave `may_have_sent() == false` and
write no mutating byte; two simultaneous scopes with one cancelled leader: each scope's acquisition count is at most one and the
waiter leads at most one charged to itself; every replay site R1–R5 with a mutating call produces at most one `create_issue`-bodied
request on its own era-mixed fixture variant that **reaches** the branch (R1: probe served, call answered 400; R2: cache legacy,
`ModernRejection`; R3: session expires between probe and call; R4: token rejected at the write; R5: a fallback is configured); every
row of the classification table; short, absent and long `expires_in`; `tools/list` unsupported with `ping` accepted, and both
unsupported; a held discovery and a held token socket closed by cancel; non-HTTP transport refusal; reads unchanged; 23.1
`mcp_oauth_23_1` controls unchanged. Package check: `-p maos-mcp --features oauth`.

**Permit binding (finding 2).** Two scopes each with a committed intent: `send` called with the other scope's permit returns
`NotDispatched(PermitMismatch)` before any I/O (zero bytes, `may_have_sent()` false on both scopes); the matching permit sends.

**Plants (one site each).** (a) recompute the deadline at the probe's retry; (b) R1 guard removed alone; (c) R2 guard; (d) R3 guard;
(e) R4 guard (a 401 in `send` retried); (f) R5 guard; (g) classify a post-marker 4xx as definitive; (h) let `send` call `current()`
(a second mint appears in the exchange count); (i) remove the probe's acquisition charge (a second mint is possible); (j) skip the
permit-to-scope validation in `send` (the cross-permit case reddens). Each witness variant is shown to reach its branch.

### S2c — `spirits/butler` (parallel after S1)

**Files owned.** `spirits/butler/src/lib.rs`, `spirits/butler/tests/` (new `publication_23_9.rs`; migrate `acceptance_18_4.rs:98`,
`inference_seam_18_1.rs:490`, `:627`, the in-crate implementer `lib.rs:2341`, and every `ButlerSeam::attach` caller inside the crate
and its tests: four of the five `ButlerMcpPort` implementers; the fifth, in `crates/maos-bin/src/main.rs:1188`, and all callers outside
the crate migrate in `S3`).

**Consumes (from S1, exact).** `maos_domain::ports::mcp::{McpError, NotDispatchedReason, UnknownDetail, AuditState}`; Butler does not
depend on `maos-kernel-core`, `maos-mcp` or `maos-secrets` and does not name `CallScope`.

**Delivers (exact).**

- `pub trait FiringHandle { pid(), deadline(), is_current() }` (lock-free by contract).
- `ButlerMcpPort` (stays `async_trait`; **required cutover**): `fn paired_read(&self, firing: &dyn FiringHandle) -> PairedRead`
  (synchronous: `block_on_sync` polls once and panics on `Pending`, `lib.rs:2049-2063`) with `PairedRead { calendar:
  Result<Vec<CalendarEvent>, ButlerMcpError>, comms: Result<Vec<CommsMessage>, ButlerMcpError> }`; `fetch_figma_summary(&self,
  firing: &dyn FiringHandle)` gains the handle. **`write_linear_note` is removed from the port** (the Linear write is the bin's
  `call_write` job, below). `calendar_events` and `comms_messages` are removed.
- `Butler::idle_pass_scoped(&self, firing: &dyn FiringHandle)`. **The unscoped `on_idle` of a Butler with a live MCP port makes no
  network call** (it records `pass_error = "scoped firing required"`); the built-in scenario path is unchanged.
- **Inspect, commit, finish (D-23-9-44).** `Butler::inspect_pick(&self, pick) -> Result<PickPlan { action, notification_seq },
  ButlerMcpError>` takes the pending lock, validates range and action (`parse_option`, `lib.rs:1568-1585`) and **consumes nothing**;
  `last_notification` payloads carry a monotonically increasing `seq`. `Butler::commit_pick(&self, plan, work_mode) ->
  Result<PickCommit, ButlerMcpError>` takes the same lock, requires `notification_seq == plan.notification_seq` (else
  `NotificationChanged`, nothing consumed), records the decision, consumes **that exact notification**, and **calls no port and no
  network**: for `LinearNote` it returns the owned `LinearWriteArgs { title, content }`, for Reminder and Snooze it performs the
  existing local effect and returns the finished outcome. `Butler::finish_pick(commit, result: Result<LinearNoteWritten, McpError>)
  -> OptionPickOutcome` is pure. `parse_linear_note_response(&McpCallResponse) -> Result<LinearNoteWritten, ExtractError>` is the
  extractor the bin passes to `call_write`. The door reserves the Linear lane only for a `LinearNote` plan.
- **The publication gate (D-23-9-26, D-23-9-27 A).** `ButlerSeam::attach` gains an explicit `spirit_id: &str`; the seam owns
  `Mutex<BTreeMap<String, Arc<PublicationGate>>>` keyed by the exact manifest Spirit id, shared by every Butler of that id including
  the upgrade successor. **Publication is `gate.publish(firing, effects)`: the gate mutex is taken, then `firing.is_current()` is
  evaluated inside the gate, then the effects run, with no kernel lock held and none taken for write.** The set: `last_notification`,
  the output channel, scalar and halt write with `last_halt_receipt`, `last_assessment`, `refuse()` (a dead firing's `refuse` is a
  no-op), the pick's consume, and the `--once` reader's read. The scalar write is **refused** when the handle's PID differs from the
  scalar port's bound PID.
- **Runtime-owned handle (D-23-9-45).** The Butler has no identity field and the seam keeps no Butler clones (`scene_butler` is
  unchanged). `ScopedIdleHooks<Butler> { idle: fn(&Butler, &Arc<FiringScope>), handle: fn(&Butler) -> Arc<dyn Any + Send + Sync> }`
  are function pointers over `T`; `handle` clones the Butler (its state is `Arc`-shared) into the returned `Arc`.
- **Inference and post-pass.** The firing checks `is_current()` immediately before `infer_proposal` (`lib.rs:1113`); a cancel between
  that check and the call can waste one inference but cannot publish. The post-pass hook (`lib.rs:1028-1030`) takes the **admitted PID
  from the handle** and runs outside the gate after the firing's publication committed.
- Typed option-pick result: `OptionPickOutcome.effect` becomes an enum (`LinearNoteWritten`, `NotDispatched(NotDispatchedReason)`,
  `RemoteOutcomeUnknown(UnknownDetail)`, plus existing effects); never `written` for the latter two; typed, never text. The pick
  returns `Ok(outcome)` for both because the decision is recorded and consumed in either case (O5).
- Lane-busy on both lanes with inference bound reaches `refuse` and clears a pending option for a **live** firing (L8, proposed
  residual).

**Acceptance.** `publication_23_9` as a **fake-handle gate unit test** (a dead handle publishes nothing, no `refuse` wipe, two
firings never interleave, all-or-none, consume serialized, cancel between check and first effect finishes the publication, the
digest uses the admitted PID, the unscoped `on_idle` makes no network call); `inspect_pick`, `commit_pick` and `finish_pick` tests
(concurrent notification replacement between inspect and commit: `NotificationChanged`, nothing consumed; Reminder and Snooze
succeed independent of any lane; `commit_pick` sends nothing and touches no port; `parse_linear_note_response` accepts and rejects
the documented shapes); the hooks' `handle` function returns a clone that shares the Butler's state. It does **not** claim to prove
the kernel epoch, mint rows or real I/O cancellation (S1's N1 and S3's integration witnesses). Package check: `-p butler` only.

**Plants.** per-effect check without the common lock; `refuse` outside the gate; the liveness check outside the gate; the unscoped
`on_idle` performing a network call; consume without the `seq` comparison; `commit_pick` calling the port.

### S3 — `maos-bin` wiring (after S2a, S2b, S2c)

**Files owned.** New `crates/maos-bin/src/butler_lanes.rs` (a **lib module**), `crates/maos-bin/src/lib.rs` (declaration),
`crates/maos-bin/src/main.rs` (`:647-715`, `:1052-1085`, `:1147-1303`, `:7014-7160`, `:7541-7640`, `:11343-11431`),
`crates/maos-bin/src/butler_root.rs` (`:31-49`), `crates/maos-bin/src/mcp_oauth.rs`, `crates/maos-bin/src/bounded_resolver.rs` (only
if `with_deadline` is missing), `crates/maos-bin/Cargo.toml` (D-23-9-21), every other `ButlerSeam::attach` and `ButlerMcpPort` caller
outside `spirits/butler` (the list S1 records), new `crates/maos-bin/tests/butler_mcp_execution_23_9.rs`.

**Consumes (exact).** From S1: `FiringScope`, `LiveScoped`, `live_scoped_identity`, `fire_on_idle_scoped`, `admit_operation_scope`,
`ScopedIdleHooks`, `make_spirit_obj_with_scoped_idle`, `CallScope` and its types, `WriteContext`, `OperationClass`,
`McpClientAdapter::{with_class, call_write, record_outcome}`, the typed `McpError` variants, `try_append_mcp_write_row`. From S2a:
`TimedHttp::scoped`. From S2b: `ScopedIo`, `McpClientImpl::scoped`, `OAuthClient::with_io`. From S2c: `FiringHandle`, the new
`ButlerMcpPort`, `PickPlan`, `PickCommit`, `inspect_pick`, `commit_pick`, `finish_pick`, `parse_linear_note_response`,
`ButlerSeam::attach(spirit_id, ..)`, the gate, `OptionPickOutcome`.

**Delivers.**

- `butler_lanes.rs`: one process-wide lane per server (**calendar, slack, linear, figma**): a dedicated `std::thread` worker fed by
  a bounded channel of capacity 1; one running, zero queued; typed `LaneBusy`; an RAII lease released only when the worker acks
  cancellation or unwinds; a **lane state `Open | Settling | Quarantined`** (a `Settling` or `Quarantined` lane refuses writes); the job
  body is injected (production default is the real body, whose first step is P0) so bin tests can place barriers; named constants
  `WRITE_ACK_GRACE`, `INTENT_GRACE`, `FINALIZE_GRACE`, `APPEND_REPORT_BOUND`. **The lane guard's `Drop` performs no I/O**: it
  finalizes an open claim state-only (`Unknown(IntentOnly)` only if `may_have_sent()`, otherwise `NotDispatched`), marks a `Pending`
  intent as unresolved, and sets the lane `Quarantined`; its test is S3's. Shutdown is a bounded join after cancel.
- The hook thread submits the Calendar and Slack reads, then waits for both results or scope death, then cancels the `CallScope`. The
  liveness check precedes the capability mint, both on the worker; mint runs at `firing.pid()`; the `AtomicU32` `spirit_pid` and its
  fixup (`main.rs:1148`, `:7146-7152`) are removed for the MCP port (D-23-9-03 A).
- Per-call scoped client as in "Scoped OAuth and DNS": resource view, OAuth view, the concrete `ScopedResolver`, `McpClientImpl::scoped`,
  the adapter class (`Read` for the paired reads, `Write` for the door). The **door's `call_id`** is allocated once at D4 as above and
  passed to `CallScope::new` and into the `WriteContext`.
- **Static-server policy (D-23-9-22 A, ruled).** `OutboundPolicy::strict()` with the static-specific `MAOS_MCP_<S>_ALLOW_PRIVATE=1`
  (distinct from `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE`; it does not make the server OAuth, `mcp_oauth.rs:78-80`, `:236-249`); loopback
  `http` literals stay allowed; a refused configuration fails at boot with a typed code naming the setting; non-loopback plain
  `http`, link-local and reserved ranges are permanently refused (`outbound.rs:167-196`, `:233-253`; accepted by the old adapter,
  `main.rs:1343-1356`). A breaking change, released as such.
- **Feature graph (D-23-9-21 B).** Add `"maos-secrets/timed-http"` to `network`; `online-adapters` keeps `"maos-secrets/http-kms"`,
  `"maos-sso/discovery"`, `"maos-mcp/oauth"`. The `network`-only profile compiles `TimedHttp`; `ureq`, `rustls`, `webpki-roots` are
  already in the graph `[INFERENCE]` (S5 checks the lock); no CI file is edited (a named gap).
- **O4, replaced Butler, runtime-owned handle (D-23-9-33, D-23-9-45).** Every Butler builder wires the shared port and the gate through
  `ButlerSeam::attach(spirit_id, ..)` and builds its object with `make_spirit_obj_with_scoped_idle(butler, hooks)`; the door asks the
  kernel for `live_scoped_identity(&scb)`, which returns `LiveScoped { handle, generation, epoch }` from one runtime snapshot, and
  downcasts the **runtime-owned handle** to the Butler. The seam keeps no Butler clones. The `--once` root and the idle watchdog both
  fire through `fire_on_idle_scoped`. **Real published-object witnesses through the real coordinator and a real `AnySpiritObj`:**
  commit then revert (the handle is the predecessor again); **two failed stages while A stays live** (the door still finds A); a
  failed stage **inside B's revert window**; **overlapping stages**; a third swap; and a swap between the handle read and the
  admission (refused, nothing consumed).
- **Director write: one call chain (H3, O3, M8; D-23-9-33).** In `option_pick` (`main.rs:11343-11431`) the order is fixed:
  **D1** `live_scoped_identity` (handle, generation, epoch); **D2** the existing door, principal and context checks (the scope is
  not authorization); **D2b** `Butler::inspect_pick`: Reminder and Snooze skip D3 to D6 and run their existing local effect through
  `commit_pick`; **D3** `admit_operation_scope(&scb, &live)`: refusal is `pick_scope_refused`, nothing consumed; **D4** the door
  allocates the `call_id` once (`ulid::Ulid::new().to_string()`, the canonical 26-character text; the `ulid` dependency is already in
  `maos-bin`; any allocation failure stops here with nothing consumed and nothing sent) and takes the `linear` lane lease (`Open`
  required: busy, `Settling`, quarantined are `pick_lane_busy`, `pick_lane_settling`, `pick_lane_quarantined`, nothing consumed);
  **D5** `Butler::commit_pick(plan)` records the decision and consumes the inspected notification and **sends nothing**, returning
  the owned `LinearWriteArgs` (O5); **D6** the door submits the job. The **worker job body is the bin's** and does **P0** (the
  liveness check first, then the capability mint at `firing.pid()`, then it builds the `WriteContext { token, server, tool, args,
  call_id }`), then calls `adapter.call_write(&scope, ctx, extract)`, where `extract` is Butler's pure
  `parse_linear_note_response`. The waiter maps the typed result with `Butler::finish_pick(commit, result)` and runs the terminal
  protocol. A **P0 failure after D5** (denied capability, mint failure) consumed the decision and replies `pick_not_dispatched` with
  `NotDispatched(CapabilityUnavailable)`, no rows. Door codes: `pick_scope_refused`, `pick_lane_busy`, `pick_lane_settling`,
  `pick_lane_quarantined` (`Conflict`), `pick_not_dispatched` (post-decision, consumed, typed reason), `pick_outcome_unknown` (typed
  `AuditState`), `pick_outcome_finalizing` (a pending intent or outcome append; **never** `NotDispatched`), with the existing codes
  kept. Names proposed.
- The `--once` root reader (`main.rs:7625`, `butler_root.rs:31-49`) takes the gate before reading output and `pass_error`.
- The fifth `ButlerMcpPort` implementer (`main.rs:1188`) migrates; `write_linear_note` is gone from the port.

**Acceptance.** `crates/maos-bin/tests/butler_mcp_execution_23_9.rs` (AC-N2, N2b, N3c including the real `ScopedResolver` test, N4
lease leg, N5 integration, N6b and N6d, N7 door, terminal-race and crash legs including the lane-guard panic and the
report→next-admission→append-failure/hang barriers, and the O4 published-object histories): see the witness table. Existing
`butler_8_14b` and `journey_butler` tests pass. The whole workspace compiles at this join.

**Plants.** `Lane::submit` inline (N2b); mint-before-check and the `ScopedResolver` post-answer check (N3c); lease release at waiter
return (N4); the worker-body liveness check and the recheck skip (N6); `claim` removal, `take_over` removal, claiming
`NotDispatched` on a `Pending` intent, the lane `Settling` set after the report (N7); the lane-guard `Drop` finalization removed
(the panic case never resolves); the door reading the handle from a retained clone instead of the snapshot (the failed-stage
history reddens).

### S4 — witnesses (after S3; new test files plus additive fixture edits)

**Files owned.** `crates/maos-journey-test/tests/butler_mcp_execution_23_9.rs`, and **additive edits** to the existing
`crates/maos-journey-test/src/lib.rs` (a held Slack fixture, a Linear fixture counting `create_issue`-bodied requests and handler
executions, an era-mixed server, a causal release, a header-failure and partial-body fixture). It consumes the daemon binary and
23.1's `ConformantMcp`, `OAuthFixture`, `hold_token_endpoint`.

### S5 — gates and evidence

Size and kernel gates (AC-N9), the feature-graph builds, the hosted-leg record, the evidence ledger, then the independent code and
evidence review. The exact local commands S5 runs (each under the scratch-target rule in Verification):

```
cargo build -p maos-secrets --no-default-features
cargo build -p maos-secrets --no-default-features --features timed-http
cargo build -p maos-secrets --no-default-features --features http-kms
cargo build -p maos-bin --no-default-features
cargo build -p maos-bin --no-default-features --features air-gap
cargo build -p maos-bin --no-default-features --features network,wasm-host     # network without online-adapters
cargo build -p maos-bin                                                        # default: network + online-adapters + wasm-host
cargo tree -p maos-bin --no-default-features -e features -i maos-secrets       # no timed-http
cargo tree -p maos-bin --no-default-features --features network,wasm-host -e features -i maos-secrets   # timed-http, no http-kms
git diff --exit-code Cargo.lock                                                # no new lock entry
```

`maos-kernel-core` already depends on `ureq`, so a "ureq absent" check is not meaningful; the check is where `maos-secrets` compiles
its timed transport. Missing evidence is an open gate, not a pass.

## Witnesses and plants, AC6g and AC-N1..N9

Names and files are **proposed**. A plant is a one-at-a-time proven-red mutation of a **single site**, and each plant run must show
that the witness reached the mutated branch. Structural controls are labelled and are not counted as proven-red plants. Tests are
deterministic, every wait is bounded, no elapsed-time assertion.

**AC6g (restated for a production daemon).** Real `maos` binary, keyed daemon (`MAOS_AUDIT_KEY`, as `run_daemon`), `maos run
spirits/butler/manifest.toml --live --once`, a Calendar fixture behind OAuth with a held token endpoint, a Slack fixture (static
bearer), a Linear fixture. Observed: (1) the Calendar fixture records the daemon's token request and holds it; (2) while it is held,
the Slack fixture records its governed `tools/call` and answers; (3) the test releases the token **causally, after it observes
Slack's answered `tools/call`** (the hold is bounded by the token exchange's 5 s cap, `mcp_oauth.rs:179-186`, so Slack must be ready
first: the fixture signals readiness before the daemon starts); (4) the pass completes using both sources; (5) after exit the
reopened journal holds one args-only row per call and no credential canary appears on any surface. Both transports. Plants (single
sites in S3, named in its Implementation Notes before S4): **P-a** the live `paired_read` waits for the Calendar job's result before
submitting the Slack job; **P-b** `LaneTable::lane(server)` returns the Calendar lane for the Slack server. Boundary (Q5 `out`): one
Butler on the daemon.

| AC | Layer and witness | What it must observe | Plant that must turn it red |
|---|---|---|---|
| N1 | kernel (S1), `tests/firing_scope_23_9.rs`, through `try_transition_observed(expected, next, observe)` with `Phase::{Spinning, AfterClaim, AfterCas}` and a reader-side observer `ReadPhase::AfterFirstEpochRead`: one blocking thread held by a gate, firing admitted (object, generation, epoch bound), `replace_runtime`, gate opens; cancel before and after admission; dispatcher timeout while a test gate is held; **T1** admission refused while a writer is parked at `AfterClaim` (odd epoch); **T2** park at `AfterCas`, a concurrent resume (`Paused→Running`, which never touches the epoch): a scope captured earlier is dead, a fresh admission is refused until release and then succeeds; **T3 two overlapping leaving writers**: A parked at `AfterClaim`, B started: B's observer reports `Spinning` and never `AfterClaim` while A is parked, the epoch is exactly `e+1`, an admission is refused; A released, B then finds `Paused` and returns `RaceLost`; resume; the earlier scope is dead, a fresh admission captures `e+2`, and the total number of epoch increments is exactly two; **T4 writer panic** (observer panics at `AfterClaim` and at `AfterCas` under `catch_unwind`): the epoch is even `e+2` afterwards and scopes are dead (conservative), a fresh admission works; **T5 structural scan**: no non-test source outside `control_block.rs` names `state.store` or `state.compare_exchange`; **T6 coherent read**: a reader (admission, and separately `is_live()`) is parked at `ReadPhase::AfterFirstEpochRead` with an even epoch `c`, a complete pause then resume runs to its release, the reader is released and its second epoch read differs from `c`, so the stale first observation is rejected (admission refused, `is_live()` false); the swap-versus-gate-holder control | the bound **predecessor's** body does not run after replacement; `SkippedStale`; `last_idle_fire_ns` unchanged; a fresh admission runs the successor once; admission is refused at `AfterClaim`; the epoch is never even while a leaving writer is between its claim and its release; a reader overlapping a complete transition never accepts the pre-transition epoch; `cancel()` returns while a test gate is held | 1: remove the pre-body `is_live()` check; 2: add `SkippedStale` to the stamped set; **3: replace the claim CAS with a bare `fetch_add` (T3 reddens: the epoch goes even while A is parked)**; **4: the success release stores `e` instead of `e+2` (T2 and T3 redden: a pause then resume revives the scope)**; **5: the release guard does not run on a panic (T4 reddens: the epoch stays odd and admission is refused forever)**; **6a: admission skips only the odd check (T1 reddens: it parks at an odd epoch and would be admitted)**; **6b: the reader skips only its second epoch read (T6 reddens: the stale first observation is accepted)**. Each of 6a and 6b is an independently compiled single-site mutation; a combined mutation of both is a labelled structural control, not a counted plant. The lock control and T5 are **structural** controls |
| N2 | bin test (S3), **narrowed claim (D-23-9-29)**: real dispatcher and watchdog, production Butler builder, the Calendar lane held, a second Spirit | the second Spirit's `on_idle` completes while the gate is held (scheduler independence, green at baseline; a regression control, not proof that lanes release the blocking pool) | control: 20-9's own plant |
| N2b | bin test (S3): the gated call executes on the **lane worker thread**, and Calendar and Slack run concurrently | with Calendar held, Slack completes on its own lane worker | `Lane::submit` runs the job inline: the thread-identity assertion reddens |
| N3 | **a** (S2a) per-phase holds, the connect clamp, cancel before `write` and before `flush` on `Auth` and unarmed resource: no bytes. **b** (S2b, scripted ports, a labelled control) deadline before the probe, leader/waiter, scripted late name answer, both cold sequences exactly with one mint. **c** (S3) queue, mint, the real tool call, dispatcher outcome, and the **real** `ScopedResolver` late-answer test; static and OAuth | one admission; a phase past the wall ends with the client closing; no later request; no token published by a cancelled leader; **zero mint rows** in c; `BudgetExceeded`; no publication admitted after expiry | a: per-exchange timeout; a2: `check_write` skips `Auth`; a3: `check_write` skipped on `flush`. b: recompute the deadline at the retry. c: mint before the scope check (assert the mint row count); c2: `ScopedResolver` skips its post-answer check |
| N4 | `maos-secrets/tests` and bin test (lease) with barriers | cancel closes the registered socket; a late-registered socket never writes; the old release does not clear a newer one; the lane stays leased until the worker acks; a newer firing gets `LaneBusy` then succeeds | lease released at waiter return; register after the first write; release by slot |
| N5 | **two layers.** S2c: fake-handle gate unit test (as in S2c acceptance). **S3: a real-scope integration test**: a real dispatcher, a real `FiringScope`, `try_transition` pause then resume between two polls, with mint-row and request assertions | unit: a dead handle publishes nothing, no stale overwrite, the digest uses the admitted PID. Integration: after pause then resume between two polls the old firing's worker mints **zero** rows, sends zero requests and publishes nothing | unit: per-effect check without the common lock; `refuse` outside the gate. **Integration (S3): drop the epoch comparison in `is_live()`: the mint row appears.** The kernel epoch itself is proven in N1 |
| N6 | **four subcases with real barriers.** **a Denied** (journey): zero requests and zero mint rows; an existing capability control, not tied to the liveness plant. **b Stale or expired before mint** (bin layer, the **production worker body** with a no-op hook trait whose test implementation parks the worker **before** its liveness check; then `replace_runtime` or the narrowed ceiling passes the wall): zero mint rows. **c Revoke before return** (journey): hold the fixture response, revoke, release: read class `Unauthorized`, no delivery; write class unknown with its intent row. **d Revoke after return, before recheck** (bin layer, injected client wrapper): same | as listed | b: remove the liveness check at the top of the worker body: **the mint row appears**; the request count is not asserted. d: skip the post-return recheck for class `Write` |
| N7 | `maos-mcp/tests` (S2b) and bin/journey door pick (S3/S4). **Branch table witnesses**, one per row (pre-intent error incl. P0 `CapabilityUnavailable`, prepare failure, intent failure, permit refusal, `PermitMismatch`, pre-marker send failure, answer, tool error, JSON-RPC error, unknown, closing-row failure on the worker and on the waiter path). **Race and crash witnesses** with barriers, stated honestly: **(i) a barrier inside the intent commit** with the waiter at the wall: the reply is `pick_outcome_finalizing` (never `NotDispatched`), the lane is `Settling`, zero bodies are sent, and when the worker resumes it records the intent and then the closing `#not_dispatched` row; **(ii) P3 committed, worker panics before `intent_committed`**: the lane guard marks the lane `Quarantined`, no claim, reply `pick_outcome_finalizing`, zero bodies, the committed intent row reads as unknown; **(iii) intent `Committed`, not sent, waiter claims `NotDispatched`, its closing append fails**: reply `NotDispatched`, lane `Quarantined`, stderr `write-closing-unrecorded`, reconciliation reads unknown; worker `Held` then hung (takeover, one outcome row); worker `Appending` blocked; worker panic holding a claim (`Unknown(IntentOnly)` only when `may_have_sent()`); waiter first with the marker set and clear; cancel racing `begin_write`; **report → next admission → append failure or hang: the lane is `Settling`/`Quarantined` and no new write starts**; **repeated-identical-args crash/restart: two writes with identical args, a crash between the second's intent and its outcome, `reconcile` pairs rows by the canonical `call_id` text and treats two intents under one id as unknown**; header-failure, partial-body and flush-after-cancel fixtures | **partitioned:** marker set with no complete request (`<= 1` body, possibly zero); **request received by the server: exactly one** `create_issue`-bodied request and at most one handler execution; **pre-dispatch paths: zero**; an intent row exists before the first write byte on every post-dispatch path; `RemoteOutcomeUnknown`/`IntentOnly` appears only with a committed intent; a `NotDispatched` reply with a failed closing row reconciles as unknown (asserted, not hidden); no delivery after a lost claim; option consumed per O5; busy, settling, quarantined and scope refusals consume nothing; **Reminder and Snooze succeed while the Linear lane is busy or quarantined**; a concurrent notification replacement between inspect and consume consumes nothing | R1–R5 guards (S2b plants b–f); drop the intent append; remove the waiter's takeover; remove `begin_append` revocation (two rows); claim `NotDispatched` while the intent is `Pending` (case i reddens); set the lane `Settling` after the report (a new write starts in the barrier window); drop the `call_id` from the outcome row; consume without the `seq` check; skip the permit-to-scope validation (S2b plant) |
| N8 | existing `mcp_oauth_23_1` controls rerun unchanged | session id kept; 401 uses well-known; typed 403 mints nothing and does not replay initialize; generic 403 stays generic | existing 23.1 plants (E231-P10, E231-P11), rerun and **executed** |
| N9 | measurement, not a plant | `tokei` before and after each kernel-touching slice; `xtask kloc-check --json` (≤ 24,000, alarm 23,000); `check-kernel-baseline` and re-pin; `recovery_lane_ceiling_rule`; the `maos-domain` and `maos-iac` deltas; stripped size against `tests/integration/release-size-limit` (48,836,277 B, superseding 41,943,040 B per the epic), re-measured at landing; the S5 build and tree commands | — |

Original 23.1 AC1-AC9 are preserved by the AC-N8 rerun; AC6(g) is replaced by the restatement above plus AC-N2b.

## Tasks & Acceptance

**Execution** (nothing started).

- [x] `S0` Operator rulings O1-O5, Q1-Q9, D-23-9-01..20 and the 2026-12-06 decisions (D-22 A, D-24/D-28, D-27 A, D-35..D-39 A). Reviews
  of revisions 5 and 6 returned REJECT; revision 7 applies the second.
- [ ] `T1` Scoped non-Claude re-review of revision 7. **Blocks `S1`**, together with the operator's rulings on D-23-9-40 (the I2
  policy for a fallible audit append, sharing the I11 guard) and D-23-9-46 (the honest closing-row rule).
- [ ] `S1` kernel and domain contract. [ ] `S2a`, `S2b`, `S2c` in parallel after `S1`. [ ] `S3` bin wiring. [ ] `S4` witnesses.
  [ ] `S5` gates and evidence. [ ] `T9` independent code and evidence review (a family other than the author's).
- [ ] `T-topo` (conditional, only if the operator picks D-11 B). Not part of AC6g.
- [ ] `T10` Hosted-only legs, **only when the operator dispatches them**. Missing legs stay open gates, never inferred.

**Dependency edges.** `S0 → T1 → S1 → {S2a, S2b, S2c} → S3 → S4 → S5 → T9 → T10`. 23.1 landed (the story's `after: [1]`) precedes
`S2b` and `S3`. `S1` is the only shared-signature slice and has one owner.

**Landing gates.** Non-Claude design review passed; AC6g and AC-N1..N8 witnessed with single-site plants; kernel envelope, exact pin
and release-size ceiling pass; independent code and evidence review resolved; hosted legs only as the operator dispatches them. The
candidate stays local; **merge, tag and release remain three separate operator approvals**, and the 2026-12-06 ruling places merge
at the operator-chosen landing, not after any particular tag. The story closes only with re-derived acceptance evidence,
independent review and landed or hosted proof, or a named operator exception (`docs/testing/proof-contract.md`). The v6 story 23-1
closes only after 23.1 and 23.9.

## Review gate (what a NON-Claude design reviewer must verify)

Five reviews have run (one Claude family, then non-Claude reviews of revisions 2, 3, 4, 5 and 6; revisions 5 and 6 were REJECTs). The
table gives each of the 15 original checks with its status after the review of revision 5 and what a scoped re-review verifies,
each with the file and line read; rows 16 to 20 below are added by revision 7. Nothing is counted as satisfied unless a reviewer said so.

| # | Check | Status after the review of revision 5 | Revision 6 action; what the re-review verifies |
|---|---|---|---|
| 1 | Socket owner: every `IoSubsystemPort` method `transport_inner` calls; cap; `bind` propagation | PARTIAL | unchanged; verify the OAuth view and cap plan |
| 2 | Sent marker above TLS within ureq 2.12's contract | **SATISFIED (structural)** earlier | marker and `check_write` now also on `flush`; verify the wrapper |
| 3 | Feature graph in every profile; lockfile | not compiled | unchanged |
| 4 | Static-server policy | ruled D-22 A | implemented in S3; verify |
| 5 | Replay sites and probe | FAIL (cold OAuth challenge, budget key) | one challenge round for the probe, per-scope budget; verify the exact cold sequences |
| 6 | Classification and terminal owner | FAIL (reporting truth, intent race, definitive errors) | one sequence P0..P9, staged intent, branch table, `Settling`; verify every row |
| 7 | Scope and cancellation | FAIL (epoch race) | claimed-transition epoch (revision 7 rewrite), observed-transition tests; see row 16 |
| 8 | Door write | PARTIAL (identity ownership, non-Linear picks) | strong clones, `inspect_pick`; verify |
| 9 | Publication gate and lock graph | PARTIAL | unchanged; S1 nested-lock record |
| 10 | Opt-in rule | PARTIAL | unchanged |
| 11 | Replaced Butler | PARTIAL | real published-object commit/revert/drop test |
| 12 | Disjointness and compilation | FAIL (cross-slice interfaces, `maos-iac` owner) | S1 owns `maos-iac` and the `maos-mcp` trait declarations, with frozen signatures at the S1 join; verify |
| 13 | Witnesses | FAIL (ownership), N1, N5, N7 re-owned | N1, N5, N7 restated in revision 7; verify each reaches its branch |
| 14 | Envelope | reforecast | +226 to +427 kernel (22,639 against 23,000), +30 to +60 `maos-iac`, +120 to +220 domain; verify |
| 15 | Residual risks | stale | the accepted list is in "Rulings (2026-12-06)"; the others below remain proposed |

**Revision 7 additions to the gate** (each verified by the next scoped re-review):

| # | Check | What it verifies |
|---|---|---|
| 16 | Epoch writers | claimed transition, release guard on every exit, two-overlapping-writers and panic cases, structural scan, the proof sketch |
| 17 | Runtime-owned identity | no seam clones; handle from the same snapshot; two failed stages, revert window, overlapping stages |
| 18 | I11 | one shared Distillate guard, no `kind` parameter, negative test, behaviour-identical existing writers (duplicate, sealed id, routed rollback, consent rupture) |
| 19 | Honest closing rows | `Pending` never answered `NotDispatched`; `IntentOnly` only after a committed intent; N7 crash and panic cases |
| 20 | Call chain and permit | P0 in the bin worker body, `commit_pick`/`finish_pick`, permit-to-scope validation, canonical `call_id` |

Proposed residuals (not in the operator's accepted list): lane-busy `refuse` clearing a pending option for a live firing (L8); a
bounded join and an uninterruptible DNS lookup (L7: the lease stays held, the intent row stands); a post-pass render after a dead
firing's own publication; a worker hung inside the audit append leaves the intent row, `Settling` and `pick_outcome_finalizing`
(read as unknown); **an intent row without a closing row reads as unknown even when the reply was `NotDispatched` (D-23-9-46)**;
a leaving lifecycle writer may briefly yield for a competing leaving writer (readers and `cancel()` never wait); an in-flight door
operation drops its runtime-owned Butler handle on its own bounded return, while any other owned clone, worker or append work and the
audit drain obey their separately stated shutdown and `Settling` behaviour (no hard drain-time bound is claimed); the CI matrix
gap for the `network`-only profile. D-23-9-27 A's weaker admitted-publication guarantee is **accepted** as ruled.

## Implementation Notes

Implemented 2026-12-06 on the local candidate (unmerged), slices S1 -> S2a/S2b/S2c -> S3 -> S4 -> S5, then five fix rounds driven by an
independent non-Claude code review (O6). No change to the Spirit `Ctx`, guest vtable or WIT; the per-server outbound policy, address
binding, original-host SNI, no redirects and the response cap are unchanged; a cancelled OAuth waiter leaves only its wait, a cancelled
leader resolves its own flight and publishes no token; no credentials or entity payloads reach a reply, row or log (the args-only audit
rows carry the governed write arguments by design); a remote effect cannot be rolled back by dropping the socket.

### Landed public surface (by slice)

- **S1a kernel** (`scheduler/{control_block,hook_dispatch,idle_watchdog,scheduler_loop}.rs`, `hot_swap/coordinator.rs`, `api.rs`):
  `FiringScope` (atomics only: `is_live`, `cancel`, `is_cancelled`, `deadline`), `LiveScoped`, `ScopeRefusal`, the claimed-transition
  `activation_epoch` (`try_transition_observed`, `Phase`, `ReadPhase`), `HookDispatcher::{live_scoped_identity, admit_operation_scope,
  fire_on_idle_scoped}`, `make_spirit_obj_with_scoped_idle(ScopedIdleHooks)`, `HookOutcome::SkippedStale`. The admission instant is the
  LAST read of `is_live_observed` (stable epoch and generation, then cancel and wall); a publication admitted before a later cancel may
  finish (D-27 A). `FiringScope` and `LiveScoped` carry `#[i9_exempt]` with entries in `docs/invariants/i9-exemptions.md`.
- **S1b domain** (`ports/mcp.rs`): `CallScope`, `CallId`, `Channel`, `WritePermit`, `SocketCloser`/`SocketReg`, `ArmRefused`, claim and
  terminal types, `NotDispatchedReason`, `UnknownDetail`/`AuditState`, `McpError::{NotDispatched, RemoteOutcomeUnknown}`.
- **S1c iac** (`adapter/transparency_log.rs`): `try_append_mcp_write_row(spirit_pid, token, correlation_id: &str, intent, payload,
  origin)` sharing the I11 `deny_distillate` guard; `AuditAppendError::{WriteFailed, Duplicate}`.
- **S1d adapter** (`maos-kernel-core/src/mcp/mod.rs`): `OperationClass`, `WriteContext`, `McpClientAdapter::{with_class, with_fault_sink,
  call_write, record_unknown, record_not_dispatched}`, `WriteFault`, `FaultSink`, `ExtractError`. A matching JSON-RPC error is rechecked
  (P7) like a success; a failed `#server_error` row is `RemoteOutcomeUnknown(IntentOnly)`.
- **S2a secrets**: feature `timed-http` (`http-kms` builds on it), `TimedHttp::scoped(scope, max_response, channel)`; per-exchange
  timeouts clamp to the scope wall; cancel and wall close the registered socket; no byte after cancel on `Auth` or an unarmed resource.
- **S2b maos-mcp**: `ScopedIo`, `McpClientImpl::scoped`, `ScopedMcpClient`, `OAuthClient::{with_io, acquire_scoped, current_scoped,
  after_unauthorized_scoped}`, `PreparedWrite::send(permit)`; replay sites R1-R5 guarded on a sealed write; a non-OAuth build has the
  same credential-reflection scanner (`zeroize` is a plain dependency of `maos-mcp` now; no lock change). A WRITE answer is definitive
  only when it is one matching, duplicate-free JSON-RPC 2.0 response with exactly one of result/error, a well-formed tool result
  (boolean `isError`; every content block a valid MCP variant; or `structuredContent`), and, over SSE, the only matching event.
- **S2c butler**: `FiringHandle`, `UnscopedFiring`, `PublicationGate::{publish, serialized}`, `ButlerSeam::{gates, gate_for}`,
  `PairedRead`, `ButlerMcpPort::{paired_read, fetch_figma_summary}` (the three per-call methods are gone), `inspect_pick`,
  `commit_pick(plan, work_mode, firing)` (the liveness check runs INSIDE the gate), `finish_pick`, `Butler::{runtime_handle,
  from_runtime_handle, gate, idle_pass_scoped, on_idle_scoped}`, `PickEffect`, `LinearWriteArgs`, `parse_linear_note_response`
  (strict: every block validated, at least one non-empty text block or non-empty `structuredContent`), `LinearExtractError`. A server
  error renders only `server error <code>`.
- **S3 maos-bin** (`butler_lanes.rs`, a lib module): `LaneTable`/`Lane` (one worker and one mutex-guarded `{state, leased, holds}` per
  server; the waiter reserves `Settling` before any claim or take-over), `Lease`, `LaneHooks` (test seams), `ServerEndpoint`,
  `LiveButlerMcpPort`, `ScopedResolver`, `ScopeFiring`, `butler_spirit_obj`, `door_pick`, `PickReply`, `pick_outcome`, `is_butler_scb`.
  Door codes: 409 nothing consumed `pick_scope_refused`, `pick_lane_busy`, `pick_lane_settling`, `pick_lane_quarantined`,
  `pick_notification_changed`; 500 decision consumed `pick_not_dispatched`, `pick_outcome_unknown`, `pick_outcome_finalizing`,
  `pick_write_failed`; boot refusals `mcp_static_uri_refused`, `mcp_static_allow_private_invalid`. Static servers dial under the strict
  policy plus loopback-literal `http` (D-22 A); `MAOS_MCP_<S>_ALLOW_PRIVATE` is registered in `env_contract.rs`; `network` enables
  `maos-secrets/timed-http`. `docs/maos.dev/run-maos.md` records the breaking change.

### Measurements (S5)

| Measure | Base | Now | Plan forecast / limit |
|---|---|---|---|
| `maos-kernel-core` (`xtask kloc-check`) | 22,212 | 22,868 | **+656 against a forecast of +226 to +427 (22,639): above the forecast, below the 23,000 alarm and the 24,000 envelope; see D-23-9-47** |
| `maos-domain` (tokei, src) | 11,422 | 11,857 (+435) | forecast +120 to +220: above |
| `maos-iac` (tokei, src) | 10,905 | 10,959 (+54) | forecast +30 to +60 |
| stripped release `maos` | - | 39,652,680 B | limit 48,836,277 B |

Kernel pin re-pinned (`scripts/repin.py --apply --story 23.9`); four signature hashes in
`docs/ci-baselines/kernel-surface-v0.1-beta.json` refreshed surgically (`HookOutcome`, `McpClientAdapter`, `SpiritControlBlock`,
`AnySpiritObj`; additive: a variant, methods, a field), sixteen new symbols classified in `xtask/kernel-api-classes.toml`.
Gates green: `check-service-boundary`, `check-kernel-baseline`, `kloc-check`, `check-abi-ratification`, `check-empty-kernel`,
`check-env-contract`, `check-test-cost`, `check-dependency-closure`, `check-pub-field-constructors`, `check-workspace-count`,
`check-ticket-tree`, `recovery_lane_ceiling_rule`; `Cargo.lock` unchanged; feature shapes compile (`maos-secrets` with none, `timed-http`
and `http-kms`; `maos-bin` with none, `air-gap`, `network,wasm-host`, default); `cargo tree` shows `timed-http` only under `network` and
no `timed-http`/`http-kms` without it.

### Witnesses and plants (local evidence)

New suites: kernel `firing_scope_23_9` and `mcp_write_adapter_23_9`; domain `call_scope_23_9`; iac `fallible_append_23_9`; secrets
`scoped_socket_23_9`; maos-mcp `scoped_call_23_9` and `static_bearer_23_9`; butler `publication_23_9`; maos-bin
`butler_mcp_execution_23_9` (56 tests); journey `butler_mcp_execution_23_9` (24 tests, production daemon: AC6g on both transports, N6a,
N6c, N7 door picks, static-bearer reflection, malformed answers). The existing `mcp_oauth_23_1` controls (AC-N8) pass unchanged (37).
About 110 one-site plants were run one at a time with hashed restore, each proven red on a named test (kernel T1-T6, K1-K9; domain D1-D7;
adapter A1-A6; iac I1-I3; secrets S2a-a/b/e/f; mcp M-a..M-j and round-5 plants; butler B1-B7; bin B1-B13 and J1-J10). Not red, with
reason: the domain claim rule makes "claim `NotDispatched` on a pending intent" structurally refused (covered by plant D2);
the journey R4 witness is covered at the `maos-mcp` layer (plant M-e); the retained-clone O4 plant is a TWO-site structural control
(builder retention and door lookup), red on the failed-stage and revert histories.

Full-suite note: `cargo test -p maos-bin` shows 19 failing targets that need unprovisioned fixtures (`maos-wasm-runner`,
`recall_probe.wasm`, `worker-cli-fixture`, `MAOS_17_2_CGROUP_MODE`); none touches this story. The one test the story did break,
`butler_8_14b` (a `localhost` static URI), was migrated to a loopback literal under D-22 A, and
`root_spawn_home_isolation_16_1` lists the new journey file.

### Independent review (O6, non-Claude)

Six rounds of code review (`REJECT` r1 four HIGH, r2 three HIGH, r3 one HIGH, r4 one HIGH, r5 four HIGH and one MED, then **APPROVE** r6,
no HIGH or MED). Every finding was fixed with a plant-proven witness: lane settlement races, strict JSON-RPC envelope, duplicate members
and SSE answers, static-bearer reflection in every build, tool-result and block validation, `PickEffect::Failed` as `pick_write_failed`,
`#server_error` audit failure as unknown, the door precheck on the published runtime, the in-gate liveness check for the Director
pick, the cancel/wall read order, redaction of remote error text, and the error-path capability recheck.

### Operator decision D-23-9-47 — **A, ruled 2026-12-07**

The 2026-12-06 ruling bound kernel growth to the plan forecast. The measured growth is above it: `maos-kernel-core` +656 against
+226 to +427 (22,868, below the 23,000 alarm and the 24,000 envelope) and `maos-domain` +435 against +120 to +220. The extra lines are
the claimed-transition observation seams, the strict claim and terminal rules, the in-gate liveness read and the fallible audit
contract that five review rounds required; nothing is dead weight that a reviewer named. **A (RULED):** accept the measured delta
as landed (the alarm is not crossed). **B:** require a trimming pass before the story is `done` (expected to recover tens of lines, not
hundreds, without dropping a required witness). Ruled A on 2026-12-07: the measured delta stands and the story is `done`.

### Accepted residuals and open evidence

- `LinearExtractError` is the Butler's own extractor type (the kernel type is not nameable from Butler); a well-formed tool-error answer
  (`isError: true`) is conservatively an unknown outcome, never written.
- Static-server refusals fail the boot with a typed code (departs from the OAuth "left unconfigured" precedent).
- The seam gate map never evicts ids; a lane stuck `Settling` (hung helper append) stays closed until restart.
- A local unconfigured Linear pick (`Refused`) stays a completed door reply with effect `refused` (pre-existing contract, now pinned).
- Read answers stay lenient (reads are not writes); a read's remote error text still reaches stderr (pre-existing, reported).
- N2 is a dispatcher-level control (the idle watchdog cadence is process-global); N4 "release by slot" is an RAII property proven in
  `maos-domain`; R2 and R5 have no daemon route (covered in `maos-mcp`); there is no daemon-level witness for the door precheck (M2:
  the lib predicate and the pick reaching the published Butler are tested).
- Hosted and macOS legs, the exact-landing-revision review and the `v1.1.0` tag remain deferred (2026-12-06 local-evidence ruling).

## Plan Change Log

- 2026-12-06: draft created from the story, the frozen design and the baseline code. No code, no cargo, no commits.
- 2026-12-06 (revision 2): first independent review applied and the operator's rulings recorded. The rulings are the renegotiation
  of the frozen block: the "Merge only after the v1.1.0 tag" and "no Cargo features" boundaries are replaced; the matrix row
  "no local output after expiry" reads "no publication admitted after expiry".
- 2026-12-06 (revision 3): non-Claude review of revision 2 applied. The frozen "replay a mutating call on anything but a definitive
  401" boundary is aligned to ruling O2 ("never resent"): no replay on any path. Added the scoped transport graph, OAuth and DNS
  views, operation class, classification, checkpoints; New D-rows D-23-9-27..34.
- 2026-12-06 (revision 4): scoped non-Claude re-review of revision 3 applied (APPROVE WITH CHANGES). The lifecycle fence is
  **removed** (it deadlocks against the swap commit's map write lock); liveness is lock-free and checked inside the Butler gate with
  an explicit lock order; cancel is a non-blocking atomic; the sent marker is armed only around the one mutating exchange and only
  on the resource channel; the terminal and audit protocol is exclusive-claim with an unconditional O5 row and a race table;
  write finalization (recheck, extraction, row) is one adapter call; the unscoped dispatch path refuses live I/O; the seam
  registers a Butler only after its publication commits; token lifetime and probe are bounded; checkpoints are package-scoped while
  the S2 slices run; N1, N2b, N3, N6 and N7 plants rewritten. D-23-9-27, D-23-9-30, D-23-9-31, D-23-9-34 amended; new D-23-9-35..37.
- 2026-12-06 (revision 5): scoped non-Claude re-review of revision 4 applied (APPROVE WITH CHANGES). Added: activation epoch (pause
  then resume), live-identity pull instead of post-commit registration, intent-row-first write audit with a stated fallback, staged
  claim lease with takeover, typed outcome and audit state, `check_write` on every channel, bounded probe and token budget, D-23-9-27
  as a three-option operator ruling, a corrected lock-test design, and N1, N5, N6, N7 rewrites. New D-23-9-38 and 39; D-23-9-27,
  30, 33, 36 amended. A new plan section then listed the operator rulings needed before S1 (since recorded in "Rulings (2026-12-06)" and removed).
- 2026-12-06 (revision 6): fifth review (REJECT) applied after verifying each claim against the code. Added: seqlock activation
  epoch; fallible `maos-iac` append with the I2 policy as D-23-9-40; one authoritative write sequence P0..P9 with a
  `prepare_write`/`send(permit)` type split (D-23-9-41); the cold OAuth challenge round for the probe; staged intent state; `call_id`
  correlation; `Settling` lane state; a branch table for every worker end state; `check_write` on flush; `inspect_pick`; strong
  Butler clones with an identity field; per-scope token budget; witness ownership moved to the owning slice. The operator rulings of
  2026-12-06 are unchanged.
- 2026-12-06 (revision 7): sixth review (REJECT, four HIGH) applied after verification. Entries above are history, not the current
  contract. Changed: claimed (single-writer) epoch transition with release guard and proof; runtime-owned Butler handle instead of
  retained clones; the new audit writer shares the I11 Distillate guard and has no `kind`; honest closing-row rule with
  `Finalizing`, D-23-9-46; P0 owned by the bin worker body, `commit_pick`/`finish_pick`, permit-to-scope binding, canonical `call_id`
  encoding, typed reasons, rewritten N1, N5, N7. New D-23-9-46; D-23-9-30, 33, 38, 39, 40, 41, 42, 43, 44, 45 amended.

## Review Triage Log

Earlier reviews are resolved in revisions 2 to 5. Fifth review (non-Claude, revision 5, **REJECT**): every finding was checked
against the real code first, and each is changed or rejected with evidence:

| Finding | Verification and resolution in revision 6 |
|---|---|
| 1 epoch admission race | **Confirmed** (`control_block.rs:568-595`: the state CAS and a separate epoch word are two atomics; an admission between the bump and the CAS captures the new epoch). **Changed, with a different fix than suggested.** The packed state-plus-epoch word is **rejected**: `pub state: AtomicU8` (`control_block.rs:388`) is stored to directly by `crates/maos-kernel-core/tests/hot_swap_saga_compensation.rs:28` and `tests/unit/control_block_state.rs:17`, so retyping it breaks an API and tests. Instead the epoch is a **seqlock**: bumped once before the CAS (odd, in transition) and once after it, on success and on failure (even, stable); admission reads even-epoch, `Running`, same epoch, and refuses otherwise; `is_live()` compares the captured even epoch. Deterministic witness through a phase-observing `try_transition_observed` with two single-site plants (D-23-9-42) |
| 2 no fallible audit append | **Confirmed**: `insert_frame_event*` return `LogBeforeDeliver<()>`; `insert_frame_event_with_id` returns `FrameRowWrite` but every non-duplicate SQLite error still ends in `panic!` (`transparency_log.rs:1481-1513`, `:1611-1621`); the core writer is private. The process has no `panic = "abort"` and no panic hook (`set_hook` absent in `maos-bin`, `maos-kernel-core`, `maos-iac`), so a panic only unwinds its thread. **Changed:** S1 owns an additive fallible `try_append_correlated` in `maos-iac` (the panicking wrappers become `try` plus the same panic, behaviour-identical for every existing caller) with a real-failure-path test, and the new operator ruling D-23-9-40 on the I2 policy |
| 3 ordering across S1 and S2b | **Confirmed** (`client.rs:81-102`, `transport/mod.rs:18-24`: one erased `call`/`invoke`, no phase split). **Changed:** one authoritative sequence P0..P9 below, enforced by types: `McpClient::prepare_write` returns a `PreparedWrite` whose only method is `send(permit)`; `arm_write()` fails unless the intent is committed; S2b no longer arms (D-23-9-41) |
| 4 cold OAuth probe | **Confirmed** (`oauth/mod.rs:370-391`: `current()` yields no token before the first 401; `streamable_http.rs:277-291`). **Changed:** the probe may take **one** challenge round (first 401 → discovery → one acquisition → retry the probe once); a second 401 or a second acquisition is `NotDispatched`; the write never retries; exact cold modern and legacy sequences stated |
| 5 takeover reports before the append result | **Changed.** The first report says `IntentOnly` until persistence is known; the waiter waits `APPEND_REPORT_BOUND` for its single helper thread and reports `Recorded` only on success; the lane moves to `Settling` atomically **before** the report and returns to `Open` only after a successful append and the lease ack; a failure is `Quarantined`; a hung helper leaves `Settling` until restart |
| 6 intent append race with `NotDispatched` | **Changed.** The intent append is a staged state (`NotStarted → Pending → Committed/Failed`) owned by the worker; the waiter never claims `NotDispatched` while the state is `Pending` before `INTENT_GRACE`; `arm_write()` refuses after cancel, so a late commit can never be followed by a send; the worker writes the closing row when it resumes; an orphan intent reads as unknown (conservative, stated) |
| 7 no correlation id | **Confirmed** (the `correlation_id` column exists and `insert_frame_event_with_correlation` writes it, `transparency_log.rs:1173-1209`). **Changed:** a 128-bit `call_id` (ULID from the bin) on every intent and outcome row (D-23-9-43); repeated-identical-args crash/restart test |
| 8 definitive error and pre-send paths | **Changed.** Every end state of the worker is enumerated in a branch table (pre-intent error, prepare failure, intent failure, permit refusal, pre-marker send failure, answer, tool error, JSON-RPC error, unknown), each with its claimant, row and typed return, and a witness |
| 9 empty writes and flush | **Confirmed** (`http_kms.rs:220-232` has a distinct `flush`). **Changed:** `check_write` and the marker apply to `write` and `flush`; N7 is partitioned (marker set with no complete body, versus request received) |
| 10 Linear lane taken before the action is known | **Confirmed** (`lib.rs:1568-1635`: the action is parsed inside `handle_option_pick`, and Reminder and Snooze never touch the port). **Changed:** `Butler::inspect_pick` under the pending lock without consuming; the lane is reserved only for `LinearNote`; `handle_option_pick_planned` consumes the exact inspected notification by sequence number (D-23-9-44); witnesses |
| 11 identity ownership | **Confirmed** (`Butler` is `Clone` over `Arc` state, `lib.rs:939-962`; the runtime constructor takes `T` by value; `scene_butler` holds a strong clone; a `Weak` of a temporary would be dead). **Changed:** a `u64` identity field set by `attach`; the seam keeps strong `Butler` clones (at most the newest two per Spirit id, so a revert target survives) and clears them before the audit drain as `scene_butler` is cleared; the hooks are function pointers over `T` (D-23-9-45); real commit/revert/drop lifetime test |
| 12 witness ownership | **Accepted.** The lane-guard panic test moves to S3; S1 keeps a terminal-cell control; N5 is split into an S2c fake-handle unit test and an S3 real-scope pause/resume integration test, where the plant is exercised |
| 13 stale rulings | **Accepted.** The ruling text is Main's "Rulings (2026-12-06)" section; S0, T1 and the residual list now reference it; only D-23-9-40 (I2 policy) and the review acceptance remain open; D-27 A's weaker guarantee is kept as ruled |
| 14 token budget under shared flights | **Changed.** The budget lives on the per-call `CallScope` (`try_charge_acquisition`, limit one); a flight leader is charged, a joiner is not; a cancelled leader's flight fails, and a joiner may lead one acquisition charged to itself; no entries in shared state, so nothing leaks; two-scope test with a cancelled leader |

**Rejected, with evidence:** only the packed state-and-epoch word suggested in finding 1 (replaced by the seqlock epoch, because it needs no retyping of the public `state` field). No other finding is rejected.

### Sixth review (non-Claude, revision 6, **REJECT**, four HIGH)

Every claim was checked against the code before it was accepted:

| Finding | Verification and resolution in revision 7 |
|---|---|
| H1 seqlock has several writers | **Confirmed.** `try_transition` is a CAS (`control_block.rs:580-595`), not a mutex, and revision 6's bump ran before the claim, so two leaving writers made the epoch even again (A: 0→1, B: 1→2, scope admitted at 2, resume, revived). The only production writer of `state` under any `src/` is `control_block.rs:590`; direct stores exist in **at least 25 test sites** (the plan named two) including a test module in `maos-bin/src/main.rs`. **Changed:** a **claimed** transition. A leaving writer first CAS-claims the odd epoch, so at most one is in flight; later writers yield until release; an RAII guard releases on every exit including a panic; proof sketch in "Activation epoch"; a structural source scan forbids unmediated production writes; tests that store `state` directly are labelled fixtures. D-23-9-42 rewritten; N1 gets an overlapping-writers case, a panic case and six single-site plants whose predicted results are the reachable ones |
| H2 newest-two clones evict the live object | **Confirmed** (staging precedes commit, `main.rs:1052-1085`; a failed stage is discarded, `coordinator.rs:470-497`; `PendingRevert` holds the predecessor, `:525-581`). **Changed:** the seam keeps **no** Butler clones. The scoped-idle capability exposes a **runtime-owned handle** (`Arc<dyn Any + Send + Sync>` produced from the published object), and `live_scoped_identity` returns it from the same snapshot as the generation and epoch. Current and revert lifetimes are the runtime cell's and `PendingRevert`'s by construction; `identity`, `by_identity` and `retire_all` are deleted (D-23-9-45). Witnesses: two failed stages while A stays live, a failed stage inside B's revert window, overlapping stages |
| H3 new writer bypasses I11 | **Confirmed.** Every public writer guards `FrameKind::Distillate` itself (`transparency_log.rs:1189-1196`, `:1290-1301`, `:1395-1399`), the private core does not. **Changed:** the new method has **no `kind` parameter** (fixed `McpInvocation`), calls the **same** extracted `deny_distillate(kind)` helper that the existing wrappers call (one guard, not a copy), and a negative test plus representative-caller tests (duplicate and sealed-id, routed rollback, consent rupture, `halt_on_duplicate`) pin the behaviour (D-23-9-40) |
| H4 closing-row promise | **Accepted.** Durable knowledge is separated from the transient reply: a pending intent append is never answered `NotDispatched` (it is `pick_outcome_finalizing`, lane `Settling`/`Quarantined`); `RemoteOutcomeUnknown`/`IntentOnly` exists only after a committed intent (enforced by `arm_write`); an intent row without a closing row **reads as unknown even when the reply was `NotDispatched`**, stated as the honest weakening (D-23-9-46); N7 tests the honest crash and panic cases |
| 1 P0, D5, D6 call chain | **Accepted.** P0 (liveness check, capability mint, `WriteContext`) is the bin's worker job body and runs before `call_write`; D5 is `Butler::commit_pick`, which records and consumes but sends nothing and returns owned arguments; D6 submits them; `Butler::finish_pick` maps the typed result; `write_linear_note` leaves the port |
| 2 permit not bound to scope | **Accepted.** A `WritePermit` carries the `CallScope`'s process-unique id; `PreparedWrite::send` validates it before any I/O (`NotDispatched(PermitMismatch)`); a cross-permit test and plant |
| 3 N1 plant result | **Accepted** and moot: the protocol changed, N1 restated |
| 4 typed NotDispatched and close errors | **Accepted.** `CapabilityUnavailable` and `PermitMismatch` reasons; the post-decision P0 failure consumes and replies `pick_not_dispatched`; closing-row failure on any path sets `Quarantined`, emits `write-closing-unrecorded`, keeps the reply `NotDispatched` |
| 5 call id | **Accepted.** One canonical text encoding (26-character Crockford base32 ULID) used by both appends and reconciliation, allocated once before D3, failure to allocate stops before any send; no mathematical uniqueness claimed: reconciliation treats more than one intent row under one id as unknown |
| 6 stale list | **Accepted.** Rulings note and Q-intro list the true remaining confirmations |

**Rejected, with evidence:** none outright. Two suggestions were replaced by a different mechanism: "atomically combine state and version" (the public `state: AtomicU8` is stored directly by the test sites above) became the claimed transition word, and the "seam weak index" became a runtime-owned handle with no seam index at all.

## Verification

Run locally (see Implementation Notes for results). Every cargo invocation uses
`env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<scratch target dir> cargo ... --locked --offline`.
Focused sets (names proposed): `-p maos-kernel-core --test firing_scope_23_9` and `--lib`; `-p maos-secrets --features timed-http
--test scoped_socket_23_9` and `--features http-kms`; `-p maos-mcp --features oauth --test scoped_call_23_9`; `-p butler --test
publication_23_9`; `-p maos-bin --test butler_mcp_execution_23_9` (also with `--no-default-features --features network,wasm-host`);
`-p maos-journey-test --test butler_mcp_execution_23_9` and `--test mcp_oauth_23_1`; the callers of every changed exported symbol;
the S5 build and tree commands; then `xtask kloc-check --json`, `xtask check-kernel-baseline --json` and `cargo nextest run -p xtask
--locked --test recovery_lane_ceiling_rule`. Hosted and macOS legs run only when the operator dispatches them.

Supersedes the migrated plan, not its frozen evidence:
`_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md` and
`_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md`.
