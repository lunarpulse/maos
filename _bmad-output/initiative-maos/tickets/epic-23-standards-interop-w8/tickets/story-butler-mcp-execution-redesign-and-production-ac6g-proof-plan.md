---
title: 'Butler MCP execution redesign and production AC6g proof'
type: feature
ticket: 9
created: '2026-12-06'
status: draft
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

Status `draft` (revision 5): this is a plan for the operator's plan checkpoint, not an implementation. Nothing here is built or
run. Non-Claude design reviews of revisions 2, 3 and 4 each returned APPROVE WITH CHANGES and are applied here; a scoped re-review
of the changed items and the operator rulings below are still required. Every code claim carries the `file:line` read at the
baseline revision plus the 23.1 candidate; anything not read is labelled `[INFERENCE]`. Line numbers are those trees' and will
drift once 23.1 lands further changes.

## Operator rulings still needed before S1

These decisions are not covered by the 2026-12-06 rulings (Q1-Q9, D-23-9-01..20, O1-O6) and must be ruled before `S1` starts. Each
recommendation is the plan's, not an acceptance.

| Row | Ruling needed | Options | Recommendation |
|---|---|---|---|
| D-23-9-22 | Static-server outbound policy: a breaking change (new setting `MAOS_MCP_<S>_ALLOW_PRIVATE`; non-loopback plain `http`, link-local and reserved ranges refused for good) | A default-deny; B permissive constructor in `maos-domain` `outbound.rs` (outside Q8's file bound) | A |
| D-23-9-24, D-23-9-28 | After a possible send, every response without a protocol-proven definitive outcome (generic 4xx, 401, typed 403, 3xx, 5xx) is `RemoteOutcomeUnknown`; a 401 on a sent write is unknown and not resent | B default-unknown (plan) vs a narrower contract the operator would own | default-unknown |
| D-23-9-27 | Publication linearization against replacement, pause, unload and cancel | A gate-only plus epoch; B a fence with the deadlock-free order `fence → map → runtime`; C serialize on the existing lane | A |
| D-23-9-35 | Token lifetime for a write: known-short fails closed, absent lifetime accepted with no guarantee | A as stated; B accept any; C re-acquire (rejected) | A |
| D-23-9-36 | Outcome-row failure: quarantine the `linear` lane until restart | A fail closed; B continue | A |
| D-23-9-37 | One finalization point `call_write` in the adapter | A; B bin-side extraction | A |
| D-23-9-38 | **The audit fallback:** intent row before any send, closing `#not_dispatched` row after an intent, stderr line and quarantine when the outcome row cannot be written; an unconditional outcome row is impossible | A intent-first; B outcome-only with an operator-ruled exception; C sidecar marker (rejected) | A |

To confirm (technical, recommended): D-23-9-21, 23, 25, 26, 29, 30, 31, 32, 33, 34 and 39.

## Questions for the operator

Each question is one real ruling. Answer with the one-word form; unanswered rows take the recommendation only if the
operator says so at the checkpoint. Full options, consequences and evidence are in the D-row named in brackets. Q1-Q9 and the
D-rows were approved on 2026-12-06 (rulings below); D-23-9-21..26 are new and carry a recommendation for the operator to
confirm. Rows not listed here (D-23-9-02/03/04/05/06/09 sub-choices, 11, 13, 14, 18, 19, 20) are technical sub-decisions the
plan recommends and the operator may overrule.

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
| Q9 | [D-23-9-17] Kernel size: land inside the current 24,000 envelope with a measured delta, or raise it? | `hold` or `raise` | `hold`: forecast is +196 to +377 lines `[INFERENCE]` against 1,788 of headroom; stop and re-rule only if the measurement crosses the 23,000 alarm |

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
recorded 22,212 (`[UNVERIFIED]` at this tree). Forecast +196 to +377 `[INFERENCE]` (see the forecast section; earlier figures were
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

**D-23-9-30 — Terminal and audit ownership for a write (revised: intent-first, staged claim, takeover).**

| Option | Consequence |
|---|---|
| **A. The exclusive claim is staged (`Held` then `Appending`); the worker claims only after recheck and extraction; the waiter claims `Unknown` when the worker has not, or takes over a `Held` claim after `FINALIZE_GRACE`; an `Appending` claim is never revoked; the lane guard finalizes a panicked claimant as `Unknown(IntentOnly)`; the intent row (D-23-9-38) is durable before any byte, so the report never waits on an outcome append** | Exactly one resolver in every order; no duplicate append; no success reported before persistence; a hang inside `Appending` leaves `pick_outcome_finalizing` and the intent row, a stated residual |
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

**D-23-9-33 — Door scope binding and order (amended: identity pull replaces registration).**

| Option | Consequence |
|---|---|
| **A. The scoped-idle object carries a process-unique identity; the seam keeps `Weak` handles by identity; the door reads `live_scoped_identity(&scb)` (identity, generation, epoch) from one runtime snapshot and admits with `admit_operation_scope(&scb, live_identity)`; fixed order: lookup, existing checks, scope, lane, decision and consume, dispatch** | No registration, no callback, no stale-callback race; commit, revert and failed stage answer from the cell; a predecessor cannot pair with a successor scope; busy, quarantine and scope refusals consume nothing; post-decision not-dispatched consumes (O5); a small kernel read (+10 lines) |
| B. The seam registers the Butler after commit (revision 4) | **Rejected**: `SwapCommitted` carries pid and boot nonce, not the generation (`control_block.rs:70-84`), a finalizer-free object has no commit hook, and the auto-revert republish (`coordinator.rs:964-968`) would leave the registration stale |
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

**D-23-9-36 — Outcome-row failure for a write (amended: the intent row is durable first).**

| Option | Consequence |
|---|---|
| **A. Fail closed: the intent row stands, report `pick_outcome_unknown` with `AuditState::IntentOnly`, never deliver success, emit the payload-free stderr line `write-outcome-unrecorded`, and quarantine the `linear` lane until the daemon restarts (new writes refused with `pick_lane_quarantined`)** | A second write cannot compound a missing outcome; the operator reconciles from the intent row and restarts; a rare, loud state |
| B. Report unknown and continue | Later writes proceed with an unresolved outcome |

Recommendation: **A**.

**D-23-9-37 — Where a write is finalized (new, from the third review).**

| Option | Consequence |
|---|---|
| **A. One adapter call `call_write` does the recheck, the caller's content extraction, the terminal claim and the row, so there is exactly one finalization point and no success is logged before it** | Closes the extraction-after-success gap; S1 owns the row logic and S3 passes the extractor |
| B. Keep extraction in the bin after the adapter returns | The adapter has already logged and claimed a success when extraction fails; a duplicate or contradictory row |

Recommendation: **A**.

**D-23-9-38 — Write audit: intent row first, and the fallback when the audit store is down (new, from the fourth review).** The
binding ruling O5 says `RemoteOutcomeUnknown` writes an args-only row. An *unconditional outcome row* cannot be guaranteed: if the
store dies after the send, or the process crashes, no outcome row can be written. Revision 4's "always a row" claim was therefore
withdrawn.

| Option | Consequence |
|---|---|
| **A. An args-only intent row is appended before the write permit is armed; no send happens unless it exists (`NotDispatched(AuditUnavailable)` otherwise); outcome rows (`success`, `#unknown`, `#not_dispatched`) follow; an intent row without an outcome row reads as unknown; if an outcome row cannot be appended the intent row stands, a payload-free stderr line `write-outcome-unrecorded` is the documented fallback, and the lane is quarantined (D-23-9-36)** | Every possibly sent write has a durable row before the first byte, so unknown is never reported without one and a crash is covered; costs one extra row per write, and **a NotDispatched after the intent writes a closing `#not_dispatched` row, a narrow departure from O5's "NotDispatched writes no row" that needs this ruling** |
| B. Outcome-only rows (revision 4) with an explicit operator-ruled exception for audit-down and crash | Simpler; a possibly executed write can have no record at all |
| C. A local durable sidecar marker when the store is down | A new persistence surface and recovery logic; rejected |

Recommendation: **A**. The honest statement for the operator: an unconditional *outcome* row is impossible; an unconditional
*record of the possible write* is achievable and is what A provides.

**D-23-9-39 — Activation epoch for pause and resume (new, from the fourth review).**

| Option | Consequence |
|---|---|
| **A. A monotonic `activation_epoch` on the SCB, bumped before the CAS that leaves `Running`; scopes capture and compare it; lock-free** | Pause then resume between two polls cannot revive an old scope; about +5 to +15 kernel lines; a spurious bump on a failed CAS only kills live scopes |
| B. Poll the state only (revision 4) | A pause and resume between polls revives the scope: rejected |
| C. Bump the runtime generation on pause | Changes publication-generation semantics that replacement and revert rely on; rejected |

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
| `scheduler/hook_dispatch.rs` | scope before `spawn_blocking` from one snapshot, stale check, cancel on timeout and drop, `BudgetExceeded` for opted-in firings, `admit_operation_scope`, `live_scoped_identity`, `fire_on_idle_scoped` | +90 to +165 |
| `scheduler/control_block.rs` | `scoped_idle` capability with identity, finalizer-free constructor, `activation_epoch` (no fence unless D-23-9-27 B is ruled) | +45 to +95 |
| `scheduler/idle_watchdog.rs` | `SkippedStale` in the not-stamped set; use the scoped entry | +2 to +6 |
| `scheduler/scheduler_loop.rs` | exhaustive `HookOutcome` match (`:622-628`) | +1 |
| `hot_swap/coordinator.rs` | two exhaustive matches | +2 |
| `mcp/mod.rs` | typed `McpError` arms, `OperationClass`, `WriteContext`, `call_write`, `record_unknown`, the intent-first rows, the staged claim use | +55 to +105 |
| `api.rs` | re-exports | +1 to +3 |
| `io/mod.rs` | none under O1 = S | 0 |

Total **+196 to +377**, below the alarm: 22,212 + 377 = 22,589 against 23,000 (the prior +166 to +322 omitted the epoch, the identity
read and the intent-first rows; if D-23-9-27 B is ruled add about +15 to +35 in `coordinator.rs` and `control_block.rs`).
`maos-domain` (`ports/mcp.rs` only): the typed results, `CallScope` with `Channel`, `WritePermit`, `SocketReg`, the staged claim
types and `check_write`: **+100 to +190**, ungated by `kloc.toml` but governed by the standing rule, reported at S1. **Stop and
re-rule** if the running gated kernel total crosses the 23,000 alarm after any kernel-touching slice (D-17).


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

## Shared contract (fixed by S1 for kernel and domain; S2c for Butler; consumed read-only afterwards)

S1 delivers **only the kernel and domain views** (the Butler `FiringHandle` belongs to S2c); every interface states its owner.
Names and exact shapes are proposals the owner may adjust, but the *listed behaviours* are binding, and each owner pastes the
final public signatures into the Implementation Notes before the next slice starts.

| View | Crate (owner slice) | Type | Binding behaviour |
|---|---|---|---|
| Kernel scope | `maos-kernel-core` (S1) | `pub struct FiringScope` re-exported from `api.rs`: `pid()`, `generation()`, `epoch()`, `deadline() -> Instant` (real-time wall), `is_live()`, `cancel()`, `is_cancelled()`; `pub struct LiveIdentity { identity: u64, generation: u64, epoch: u64 }` | Created in the dispatcher from **one** `runtime_snapshot_with_generation()` read, so object, generation and epoch are bound atomically at admission; the closure runs the **bound** object, never re-reads the cell. `is_live()` = not cancelled ∧ `runtime_generation()` equals the captured generation ∧ **the SCB `activation_epoch` equals the captured epoch** ∧ state `Running` ∧ wall not passed, **read from atomics only (no lock)**. `cancel()` is an atomic store that never blocks and never takes a lock |
| Activation epoch | `maos-kernel-core` (S1) | SCB field `activation_epoch: AtomicU64` | `try_transition` does `fetch_add(1, SeqCst)` **before** the CAS whenever the current state is `Running` and the target is not (pause, unload, shutdown, quiesce); a resume never decrements it. A bump whose CAS then fails only kills live scopes (conservative). Because the bump precedes the state change, a pause followed by a resume between two polls cannot return the epoch to a captured value (D-23-9-39) |
| Butler firing handle | `spirits/butler` (S2c) | `pub trait FiringHandle: Send + Sync { fn pid(&self) -> u32; fn deadline(&self) -> Instant; fn is_current(&self) -> bool; }` | Butler never names a kernel type; S3 implements it over `FiringScope::is_live()` |
| Transport call scope | `maos-domain` `ports/mcp.rs` (S1) | `#[derive(Clone)] pub struct CallScope` (std only): `new(deadline, mutating)`, `deadline()`, `mutating()`, `cancel()`, `is_cancelled()`, `check_write(Channel) -> Result<(), Cancelled>`, `register_socket(Box<dyn SocketCloser>) -> Result<SocketReg, Cancelled>` (RAII token), `arm_write() -> Result<WritePermit, Cancelled>` (RAII), `begin_write(Channel) -> Result<(), Cancelled>`, `may_have_sent() -> bool`, `set_intent_recorded()`, `claim(TerminalKind) -> Result<ClaimToken, Lost>`, `begin_append(&ClaimToken) -> Result<(), Revoked>`, `take_over() -> Result<ClaimToken, NotRevocable>`, `finalize(&ClaimToken, Outcome)`, `terminal()`; `enum Channel { Resource, Auth }`; `pub trait SocketCloser: Send { fn close(&mut self); }` | **One mutex** (a leaf lock) guards `cancelled`, the socket slot (with a registration generation), the permit and sent flags, the intent flag and the claim state. `cancel()` sets `cancelled` and closes the registered socket under the lock. **`check_write(channel)` runs before every write attempt on every channel and returns `Err(Cancelled)` after cancel or the deadline; `begin_write(Channel::Resource)` is `check_write` plus a mark-before-attempt, conservative *may-send* marker that counts only while a `WritePermit` is held; `Channel::Auth` and an unarmed resource stream check but never mark.** `arm_write()` fails after cancel or once a terminal state is claimed. Once set, `may_have_sent` never resets; a zero-byte or failed write after it is still may-have-sent. A cancel that wins the lock first makes `begin_write` return `Err(Cancelled)` and the state stays `false` forever (stable `NotDispatched`). `SocketReg` drops only its own registration. Home chosen by D-23-9-23 |
| Typed results | `maos-domain` `ports/mcp.rs` (S1) | `McpError::NotDispatched(NotDispatchedReason)`, `McpError::RemoteOutcomeUnknown(UnknownDetail)`; `enum NotDispatchedReason { Cancelled, WallPassed, ProbeFailed, ProbeUnsupported, TokenLifetimeInsufficient, TokenBudget, NoScopedTransport, AuditUnavailable, LaneRefused, ScopeRefused }`; `struct UnknownDetail { audit: AuditState }`; `enum AuditState { Recorded, IntentOnly }` | Both pass through `McpClientAdapter` unflattened and reach the door as types, never as text |

### Write finalization and the terminal protocol (H3, H5, M6; D-23-9-30, D-23-9-31, D-23-9-37, D-23-9-38)

`McpClientAdapter::new` keeps its signature and means *read*; S1 adds `McpClientAdapter::with_class(.., OperationClass::{Read, Write})`.
A `Write` adapter exposes, with `WriteContext { token: CapabilityToken, server, tool, args }` created after the mint and shared with
the scope: `call_write<T>(&self, scope: &CallScope, ctx: &WriteContext, extract: &dyn Fn(&McpCallResponse) -> Result<T,
ExtractError>) -> Result<T, McpError>` and `record_unknown(&self, scope: &CallScope, ctx: &WriteContext, detail: UnknownDetail) ->
Result<(), AuditError>`. The waiter needs no token before the mint because **no intent row, permit or terminal state exists before
it**.

**Audit is intent-first (D-23-9-38).** Every write has an args-only `McpInvocation` **intent row** appended *before* `arm_write()`,
so no byte can leave without a durable record. The row keeps the same args-only payload as the success path; its intent string is
`mcp:<server>/<tool>#intent` (a closing `#not_dispatched` or `#unknown` outcome row carries the matching suffix, a success row
keeps today's `mcp:<server>/<tool>`). **An intent row without an outcome row reads as unknown.** If the intent append fails the
call is `NotDispatched(AuditUnavailable)` and nothing is sent. If the audit store is down, no write is ever sent; if it fails after
the send, the intent row is the record, the payload-free stderr line `write-outcome-unrecorded` is emitted, and the lane is
quarantined (D-23-9-36). The existing read class is unchanged.

**`call_write` worker sequence.** W1 capability check and mint (done by the port). W2 append the intent row (`set_intent_recorded`).
W3 `arm_write()`. W4 transport call. W5 post-return recheck. W6 the caller's content extraction. W7 `claim(Returned)`, only now: a
lost claim means discard everything and write nothing. W8 `begin_append(&token)`: it fails if the waiter took the claim over.
W9 append the outcome row (success, or `#unknown` when recheck or extraction failed) and `finalize`. Nothing is logged or delivered
before W7, so an extraction or recheck failure cannot follow an already-claimed success.

**Staged claim.** The claim state is `Open → Claimed{kind, owner, stage: Held} → Claimed{.., stage: Appending} → Final(outcome)`.
`take_over()` succeeds only on a `Held` claim (the worker has not started its append); the revoked worker's `begin_append` then
fails. An `Appending` claim is never revoked (an append may be committing), so a duplicate row is impossible. The lane guard's
`Drop` finalizes any open claim of its worker as `Unknown(IntentOnly)` when the worker panics.

| Event order | Winner | Row | Reported | Late actor |
|---|---|---|---|---|
| Worker claims `Returned` and completes the append before the wall | worker | success row (or `#unknown` if recheck or extraction failed) | the worker's `Final`, read by the waiter after the ack | the waiter's `claim` fails and it reads `Final` |
| Worker claims `Returned`, stays `Held` past `FINALIZE_GRACE` (hang or lock wait) | waiter by `take_over()` | the intent row already exists; the waiter appends `#unknown` **after** reporting | `pick_outcome_unknown` (`UnknownDetail`) immediately | the worker's `begin_append` fails; it discards everything |
| Worker is `Appending` and blocked or slow past `FINALIZE_GRACE` | nobody (not revocable) | intent row only | `pick_outcome_finalizing` (a result was received, the outcome row is pending; the log convention reads intent-only as unknown) | the worker's append completes later and finalizes; a hang is a stated residual surfaced by the bounded join |
| Worker panics while holding a claim | the lane guard | intent row; outcome row best effort | `Unknown(IntentOnly)` | — |
| Wall passes, cancel sent, no ack within `WRITE_ACK_GRACE`, `may_have_sent() == true`, `Open`: waiter claims `Unknown` | waiter | intent row exists, so it reports **immediately**, then appends `#unknown` (best effort, on its own bounded helper thread) | `pick_outcome_unknown` | the worker's later `claim` fails: it discards the response, writes nothing, acks |
| Same, `may_have_sent() == false` (stable: cancelled under the lock, no byte can leave) | waiter claims `NotDispatched` | none if no intent row exists; the closing `#not_dispatched` row if the intent row exists | `pick_not_dispatched` | the worker, if it returns, loses the claim |
| Cancel races `begin_write` | the scope mutex orders them | begin_write first: the unknown path; cancel first: `NotDispatched` | as above | — |
| Intent append fails | the worker | none persisted | `NotDispatched(AuditUnavailable)`, nothing sent | — |
| Outcome-row append fails (waiter or worker) | the claimant | the intent row stands | `Unknown { audit: IntentOnly }`; never delivered as success; payload-free stderr line; the lane is quarantined | — |
| Worker never returns (stalled DNS or local operation) | the waiter after grace | the intent row exists | `pick_outcome_unknown` or `pick_not_dispatched` as above | the lease stays held and the bounded join at shutdown records it |

### Scoped transport graph (M1, D-23-9-32)

`McpClientImpl` holds `Arc<dyn McpTransport>` keyed by transport id, so a per-call view cannot name a concrete transport. Design (S2b):

- `McpTransport` gains a default method `fn scoped(&self, view: &ScopedIo) -> Option<Arc<dyn McpTransport>> { None }`, where
  `ScopedIo { scope: CallScope, resource: Arc<dyn IoSubsystemPort>, oauth: Option<Arc<dyn IoSubsystemPort>> }`. Non-HTTP transports
  keep the default; a scoped call on a transport that returns `None` is refused as `NotDispatched(NoScopedTransport)`.
- `StreamableHttpTransport` moves its era cache and its OAuth client into one `Arc<Shared>`; `scoped` returns a new transport over
  the **same** `Arc<Shared>` with the scoped `resource` I/O, so the era and the token a probe fills are visible to the write. The era
  becomes `enum Era { Unknown, Modern, Legacy(LegacySession) }` (today `legacy: None` means "modern or never probed",
  `streamable_http.rs:55-64`, `:393-415`).
- `OAuthClient` (non-`Clone`) splits into `OAuthClient { shared: Arc<OAuthShared>, io }`; `OAuthShared` holds config, discovery
  cache, token cell, the flight and the per-scope acquisition budget; `OAuthClient::with_io(&self, io) -> OAuthClient` clones the
  `Arc`. Shared OAuth **state**, never shared unscoped sockets.
- `McpClientImpl::scoped(&self, io: ScopedIo) -> ScopedMcpClient` (`ScopedMcpClient: maos_mcp::McpClient`) maps every transport
  through `scoped`; it assumes one client per server (`main.rs:1343-1368`), which S2b confirms by reading before code.

### Who cancels (H4)

| Source | Mechanism | Owner |
|---|---|---|
| Dispatcher timeout branch (`hook_dispatch.rs:713-729`) | `FiringScope::cancel()` (atomic store) before returning `BudgetExceeded`; the dispatcher never waits on the Butler gate or any Butler lock | S1 |
| Dispatch future dropped (`--once` root drop, `main.rs:7541-7543`) | a drop guard calls `cancel()` (atomic store) | S1 |
| Replacement | `is_live()` reads the generation atomic | S1 (read), S3 (observes) |
| Pause, unload, shutdown | `is_live()` reads the **activation epoch** (bumped before the state CAS) and the state; a resume cannot revive the scope | S1 (read), S3 (observes) |
| The wall | the bin waiter `recv_timeout(min(poll, remaining))` against `FiringScope::deadline()`; it cancels the `CallScope` at the first wake at or after the wall (a scheduler wake, not an exact instant; every I/O deadline is itself the absolute wall, and `check_write` refuses after it, so a late wake cannot dial or write past it) | S3 |
| Socket close | the bin waiter, on the first poll that sees `!is_live()`, calls `CallScope::cancel()` | S3 |
| DNS | the concrete `ScopedResolver` checks `scope.is_cancelled()` before and after resolution and clamps its deadline to the scope's remaining time; a late answer is refused before bind and dial | S3 |

**Cancel versus publication admission (H4).** `cancel()` never waits. The publication check is made inside the Butler gate and reads
the cancel flag: cancel before the check refuses the publication; cancel after the check lets the admitted publication finish
(D-09). The dispatcher returns at its Tokio wall regardless of any gate holder; the plan does **not** claim the gate holder's local
work is time-bounded, only that nothing at the dispatcher or the cancel path waits for it.

### Scoped OAuth and DNS (H2)

Per call, S3 builds **two** scoped I/O views, both through `PolicedIo` with a per-call resolver view:

- resource view: `TimedHttp::for_oauth(..)`-routed inner (a literal address is sent directly by `PolicedIo::through`, not via `bind`,
  `outbound.rs:378-398`) with `.scoped(scope, 10 MiB, Channel::Resource)`;
- OAuth view for discovery, metadata and token: the same with `.scoped(scope, 64 KiB, Channel::Auth)` (the existing OAuth cap) and
  the existing per-server OAuth policy; handed to `OAuthClient::with_io`.

The resolver view is the **concrete** `ScopedResolver { inner: BoundedResolver, scope: CallScope }` implementing `ResolveHost`
(S3, `butler_lanes.rs`): it resolves with `min(RESOLVE_DEADLINE, scope remaining)` using `BoundedResolver::with_deadline`
(`bounded_resolver.rs:134-140`; a generic `R: ResolveHost` has no such method) and re-checks the scope after the answer. Flight
sharing: a cancelled leader resolves its own flight with failure and publishes no token; waiters are bounded by their **own** scope.

### Lock order and publication linearization (H1, H4; D-23-9-27)

There is **no lifecycle fence** in the recommended design: revision 3's fence deadlocks against the swap commit, which holds the
scheduler map's write lock while calling `publish_runtime_if_current` (`hot_swap/coordinator.rs:497-510`, `:525-530`, `:964-968`),
while a gate holder's scalar write resolves its PID by name under `Scheduler::resolve_pid`'s map read lock (`main.rs:482-491`,
`:520-549`, `scheduler_loop.rs:187-194`). The table below states **invariants S1 must verify against the real code**, not a proof;
the commit also takes runtime publication locks, journals and registers a monitor under the map write lock
(`coordinator.rs:508-581`), and a gate holder reaches capability, halt, transparency-log, journal and ledger locks, so S1 records the
real nested graph before code (S1 deliverable).

| Layer | Lock | Rule |
|---|---|---|
| Kernel | `Scheduler.spirits` map `RwLock` → SCB runtime-cell `RwLock` | the existing order of swap commit and revert; **R1: never held while taking any Butler lock, the seam lock, the gate or the scope mutex** |
| Kernel atomics | `runtime_generation`, `activation_epoch`, state CAS, `FiringScope.cancelled` | lock-free; the only liveness inputs |
| Butler | `PublicationGate` → Butler state mutexes → scalar port locks → capability, halt, TL, journal, ledger locks the port reaches → **scheduler map read lock** via `resolve_pid` | **R2: nothing under the gate takes a kernel write lock or waits for a kernel transition**; the gate also wraps the pick's ledger and attestation path (`lib.rs:1568-1600`) |
| Adapter | capability registry and transparency-log locks used by `call_write`, `record_unknown` and the intent and outcome appends | **R3: taken on the worker or waiter thread only, never under the gate or the scope mutex** |
| Leaf | `CallScope` mutex | **R4: never held while taking any other lock**; `close()` under it is a socket shutdown only |

**Linearization.** The liveness check inside the gate is the admission point. An admitted publication finishes (D-09) even if a
replacement, pause or cancel follows; the gate serializes publications and every one re-checks inside it, so a stale publication
can never land after a newer generation's publication, but it **can land after the transition instant and before the successor's
first publication**. This weaker guarantee (versus "close the generation") is **the content of D-23-9-27 A** and is proposed, not
accepted, until the operator rules; D-23-9-27 B and C restore stronger guarantees at a stated cost.

### Live identity of the current Butler (H3, D-23-9-33)

The scoped-idle capability carries a process-unique object `identity` (`u64`) from the seam; the seam holds a `Weak<Butler>` per
identity. The door reads `HookDispatcher::live_scoped_identity(&scb)` (identity, generation, epoch from **one** runtime snapshot) and
looks the Butler up by identity. There is no registration after commit and no host callback, so there is no stale callback to
revalidate: commit, revert (which republishes the predecessor with a new generation) and failed stage all answer from the same cell
the dispatcher uses.

### Scoped-opt-in rule (M1, M7; D-23-9-34)

The stale refusal (`SkippedStale`, never stamped), the pre-body check and the `BudgetExceeded` reclassification apply only to
objects that declare a scoped idle callback **and only** for `on_idle`. Detection is a **pre-dispatch capability method** on
`AnySpiritObj`, `fn scoped_idle(&self) -> Option<&ScopedIdle>` (default `None`), read from the bound object at admission before
queueing; `make_spirit_obj_with_scoped_idle` installs it. The idle watchdog and the `--once` root call `fire_on_idle_scoped(&Arc<SCB>)`.
The existing `fire_on_idle(&SCB)` entry is kept for callers that hold no `Arc`; it fires an opted-in object through its unscoped
`on_idle`, and **a Butler with a live port makes no network call on that path** (S2c), so the unscoped entry cannot perform
unscoped I/O. S1 enumerates every `fire_on_idle` caller. `on_schedule`, frames and swap hooks keep resolving the active object at
execution time (`control_block.rs:520-524`; a stale refusal on `on_schedule` would lose the tick, `schedule_watchdog.rs:408-413`);
the worker spirit (`supervision.rs:1832-1840`) and WASM objects are unchanged. The dispatcher's wall stays Tokio's (paused-clock
tests unchanged); sockets and the waiter use the real `Instant` in the scope.

## Implementation order (slices) and compilation checkpoints

`S0` operator answers (done) → `T1` non-Claude re-review of the changed items → `S1` kernel and domain contract (one owner,
sequential) → `S2a ∥ S2b ∥ S2c` (three crates, disjoint files) → `S3` bin wiring (the only slice that edits `main.rs`) → `S4`
witnesses → `S5` gates and evidence → independent code and evidence review (`T9`). The old `T6` is dissolved into `S2b`. 23.1's
transport code must be final before `S2b` starts. No slice runs a full build or suite mid-flight; the integrator runs the
checkpoints below once at each join.

**Compilation checkpoints (M6, revised).**

1. After `S1`: the **whole workspace compiles**. `S1` owns every exhaustive-match arm and call site its additive changes break
   workspace-wide, including inside the `S2` crates (mechanical arms only), and records the caller lists above.
2. **While `S2a`, `S2b` and `S2c` run concurrently in the shared worktree**, only **package-scoped** checks are valid:
   `-p maos-secrets` (features `timed-http` and `http-kms`), `-p maos-mcp --features oauth`, `-p butler`. No workspace check is
   attempted in this window, because `S2c`'s `ButlerMcpPort` and `ButlerSeam::attach` cutover leaves `maos-bin` and every other
   crate that implements the port or calls `attach` non-compiling until `S3`. `S2c` migrates the callers inside `spirits/butler`;
   `S3` migrates all others from the list `S1` recorded.
3. After `S3`: the whole workspace compiles and the bin tests run (the single workspace check after `S1`). Both scoped call sites
   are proven: the idle watchdog in `S1`'s kernel test, the `--once` root in `S3`'s bin test.

### S0 — rulings and review

Operator rulings are recorded above. The first non-Claude review (revision 2) returned APPROVE WITH CHANGES; this revision
applies it. A scoped non-Claude re-review of the items marked in the Review gate is still required before `S1` starts. Plan
status stays `draft` until that verdict is accepted.

### S1 — kernel and domain contract (one owner, sequential)

**Files owned.** `crates/maos-kernel-core/src/scheduler/{hook_dispatch,control_block,idle_watchdog,scheduler_loop}.rs`,
`crates/maos-kernel-core/src/hot_swap/coordinator.rs` (`:325-331`, `:470-476`), `crates/maos-kernel-core/src/mcp/mod.rs`,
`crates/maos-kernel-core/src/api.rs`, new test `crates/maos-kernel-core/tests/firing_scope_23_9.rs` (kernel tests stay out of
`src/`); `crates/maos-domain/src/ports/mcp.rs`; compile-only migrations in `crates/maos-bin/src/supervision.rs` (`:1832-1840`)
and `crates/maos-bin/src/hook_pump.rs` (`:505-554`); **mechanical exhaustive-match arms in every other crate including
`maos-mcp`, `maos-secrets`, `spirits/butler`** (checkpoint 1). S1 also **records in the Implementation Notes** (by `lsp
references`): every caller of `fire_on_idle`, every `ButlerSeam::attach` caller, every `ButlerMcpPort` implementer (each with its
migrating slice), and the **real nested lock graph** reachable from a gate holder (capability policy, halt registry, transparency
log, journal, ledger and attestation paths: `main.rs:520-563`, `capability/working_memory/orchestrator.rs:53-94`,
`halt/mod.rs:526-592`, `spirits/butler/src/lib.rs:1302-1342`, `:1568-1600`) against the invariants R1–R4 of the contract section.

**Consumes.** Nothing new.

**Delivers.** `FiringScope` (lock-free `is_live()` with generation **and activation epoch**, non-blocking `cancel()`); the SCB
`activation_epoch` bumped before the CAS that leaves `Running` (D-23-9-39); `HookDispatcher::live_scoped_identity(&scb) ->
Option<LiveIdentity { identity, generation, epoch }>`; `HookOutcome::SkippedStale` in the not-stamped set; the pre-dispatch
`scoped_idle` capability carrying the object `identity`, `make_spirit_obj_with_scoped_idle(.., identity)` (finalizer-free;
`make_spirit_obj_with_host_hooks` needs a finalizer and schedule callbacks, `control_block.rs:304-316`) and `fire_on_idle_scoped`;
the idle watchdog calling the scoped entry; `CallScope`, `Channel`, `WritePermit`, `SocketCloser`, `SocketReg`, the staged claim
types (`ClaimToken`, `TerminalKind`, `Outcome`), `NotDispatchedReason`, `UnknownDetail`, `AuditState` and the two typed `McpError`
variants (domain); `OperationClass`, `WriteContext`, `McpClientAdapter::{with_class, call_write, record_unknown}` (kernel); and the
public non-hook entry. **No lifecycle fence and no new lock in `control_block.rs`** unless the operator rules D-23-9-27 B.

**Public kernel entry for a non-hook scope (O3, H3, M8).** `HookDispatcher::admit_operation_scope(&self, scb: &Arc<SpiritControlBlock>,
expected: LiveIdentity) -> Result<Arc<FiringScope>, ScopeRefusal>`. The wall is the existing firing ceiling, `hook_cap_seconds(scb,
"on_idle")` = `min(effective cap, firing_ceiling_seconds, 30 s)` (`hook_dispatch.rs:449-461`). It refuses a non-running SCB and any
of identity, generation or epoch different from `expected` with a typed `ScopeRefusal`; it creates no blocking task, timer or lease.
**A scope is an execution bound, never an authorization**: the door keeps every existing authorization, principal and context check
and the capability mint (D-23-9-33).

**Acceptance.** `firing_scope_23_9`: AC-N1 (all cases, including **pause then resume between two polls**); the **swap-versus-gate-holder
control**, designed so it can complete: thread W takes the scheduler map write lock (through the real commit path or its
test stand-in), signals `w_in` and waits on `h_attempting`; thread H takes a test gate mutex, signals `h_in`, signals
`h_attempting` immediately before calling `Scheduler::resolve_pid` (which blocks on the map read lock), and the main thread, after
seeing `w_in`, `h_in` and `h_attempting`, lets W finish **without W touching the gate**; H's read then completes; both threads
must join within a bounded wait. It is a labelled structural control, not a proven-red plant. Adapter tests: `Read` and `Write`
recheck paths, `call_write` finalization, the intent-first protocol, every row of the race table, the append-failure rows and the
lane-guard panic finalization; a kernel watchdog test showing the scoped entry is used; existing kernel tests unchanged; the
workspace compiles (checkpoint 1). Kernel delta measured and the nested-lock record present.

**Plants.** AC-N1's three single sites (pre-body check, stamped set, epoch comparison); drop the drop-guard `cancel()` (the
dropped-future case reddens); remove the intent append from `call_write` (the intent-before-byte assertion reddens); remove the
waiter takeover or the `begin_append` revocation (the race-table cases redden).

### S2a — `maos-secrets` socket (parallel after S1)

**Files owned.** `crates/maos-secrets/src/http_kms.rs`, new `crates/maos-secrets/src/timed_http.rs`, `crates/maos-secrets/src/lib.rs`,
`crates/maos-secrets/Cargo.toml`, `crates/maos-secrets/tests/` (new `scoped_socket_23_9.rs`). **Not** `crates/maos-bin/Cargo.toml` (S3).

**Consumes (from S1, exact).** `maos_domain::ports::mcp::{CallScope, Channel, SocketCloser, SocketReg, Cancelled}`. Nothing from `maos-mcp`.

**Delivers (exact).**

- `TimedHttp::scoped(&self, scope: CallScope, max_response: usize, channel: Channel) -> TimedHttp`: absolute deadline
  `min(scope.deadline(), now + existing caps)`; `connect` clamped to the remaining wall (as `request` does at
  `http_kms.rs:294-298`); a test seam `effective_connect_timeout()` makes the clamp assertable without a blocked SYN.
- `bind` propagates the scope, the cap and the channel (today it rebuilds `Self { route, timeouts }`, `:497-509`). The literal route
  (`for_oauth`) also accepts `.scoped`, because `PolicedIo` sends literal IPs directly to the inner port, not through `bind`.
- The registry: `DeadlineTls::connect` (`:171-192`) takes the socket (`io.socket()` → `try_clone`) and calls
  `scope.register_socket(..)` before any write; `Err(Cancelled)` ends the exchange as `IoError::Timeout` before TLS or request
  bytes; the returned `SocketReg` is held for the exchange and dropped at its end.
- The write checks and the sent marker sit **above** TLS: the connector wraps the stream it returns (rustls stream, or the plain
  `DeadlineSocket` for `http`) in a writer that, before **every** write attempt on **every** channel, calls
  `scope.check_write(channel)` and refuses with `IoError::Timeout` after cancel or the deadline; only on a `Channel::Resource` view
  **while the transport holds a `WritePermit`** does the same call also set the sticky may-send flag (mark-before-attempt). The
  `Auth` channel and an unarmed resource stream (probe, `initialize`) check but never mark. A refused check writes nothing. The check
  is not atomic with the following syscall: a cancel that lands between them is handled by the socket shutdown, and for an armed
  write the attempt already counts as may-send. Wrapping the lower `DeadlineSocket` would count handshake bytes and is not allowed.
  `max_idle_connections(0)` stays on the scoped agent (R6).
- Response cap passed in (`max_response`); `new` and `for_oauth` keep 64 KiB. For the scoped path `read_capped` collects into a
  list of `Zeroizing` chunks (no `Vec::reserve` on a buffer holding body bytes), then makes one final `Zeroizing` buffer and
  zeroizes the chunks; the 64 KiB paths keep the single fixed allocation. `PolicedIo` refuses a 3xx as a transport error instead
  of passing status (`outbound.rs:424-463`), an observable difference from the kernel adapter, classified for a write in S2b.
- Feature graph per D-23-9-21 B: `timed-http = ["dep:ureq", "dep:rustls", "dep:webpki-roots", "dep:zeroize"]`; `http-kms =
  ["timed-http", "dep:serde_json", "dep:base64", "encrypted-file"]`; `lib.rs` gates every helper and import moved out of
  `http_kms` under the correct feature and keeps `TimedHttp` and `Timeouts` re-exported from `http_kms`.

**Acceptance.** `scoped_socket_23_9` (AC-N3a, AC-N4 socket leg): loopback fixtures held per phase (a client-side connect phase is
asserted through the clamp seam; handshake, header write, body write, response header, response body are held by the fixture);
cancel closes the registered socket (peer sees EOF); a socket registered after cancel writes nothing; **cancel before a write on the
`Auth` channel and on an unarmed resource stream: the peer receives no bytes** (`check_write`); `begin_write` is `false` until the
first write attempt **under a permit on the resource channel** and stays `false` for unarmed resource traffic and for any
auth-channel traffic, on TLS and on plain HTTP; an interleaved old-release / new-register / cancel sequence leaves the newer
registration intact; literal HTTP and HTTPS and a named host via `bind` are each exercised; the default 64 KiB cap applies to
`TimedHttp::new`; the scoped growth zeroizes its chunks; two sequential exchanges open two connections (structural R6 control).
Existing `maos-secrets` tests unchanged. Package check: `-p maos-secrets` under `timed-http` and `http-kms`.

**Plants.** (a) per-exchange timeout instead of the scope deadline; (b) register the socket after the first write; (c) wrap the
lower `DeadlineSocket`; (d) release by slot instead of by token; (e) let the `Auth` channel call `begin_write`; (f) `check_write`
skips the `Auth` channel (the cancel-before-write case reddens).

### S2b — `maos-mcp` protocol (parallel after S1)

**Files owned.** `crates/maos-mcp/src/transport/streamable_http.rs`, `crates/maos-mcp/src/client.rs`,
`crates/maos-mcp/src/oauth/mod.rs`, `crates/maos-mcp/src/transport/mod.rs`, `crates/maos-mcp/src/lib.rs` (re-exports only), new
`crates/maos-mcp/tests/scoped_call_23_9.rs`.

**Consumes (from S1, exact).** `CallScope` (all methods), `WritePermit`, `Channel`, `McpError::{NotDispatched,
RemoteOutcomeUnknown}`. It consumes `Arc<dyn IoSubsystemPort>` views exactly as today and names no `maos-secrets` type.

**Delivers (exact).**

- The scoped transport graph: `McpTransport::scoped`, `ScopedIo`, `Shared`, `Era`, `OAuthClient::with_io`, `McpClientImpl::scoped`,
  `ScopedMcpClient`. Existing signatures for Researcher and KMS callers do not change.
- One immutable `CallScope` is threaded through `invoke`, `post_oauth`, `initialize`, `legacy_call`, `modern_call`, the flight
  leader and waiter, discovery and repair. No retry recomputes a deadline. `oauth/mod.rs` `current` and `after_unauthorized`
  (`:376`, `:385`) take the scope's remaining time; the flight wait (`:260-275`) is clamped to the scope. A cancelled leader
  resolves its own flight and cannot publish a token.
- **Replay sites, the real ones (H2).** Scanner loops at `:689`, `:710`, `:744` are not retry code.

  | Site | Code | Today | Mutating call after this slice |
  |---|---|---|---|
  | R1 | `invoke`, modern call answers a non-reserved 400 → `initialize` → `legacy_call` (`:406-412`) | resends the body | never: the response ends the call |
  | R2 | `invoke`, cached-legacy call gets `ModernRejection` → `modern_call` (`:397-404`) | resends | never |
  | R3 | `legacy_call`, 404 with a session id → `initialize` → resend (`:379-388`) | resends | never |
  | R4 | `post_oauth`, one 401 retry (`:278-291`) | resends with a token | **never for a mutating call** (O2); a 401 on a sent write ends the call (D-23-9-28) |
  | R5 | `McpClientImpl::call`, other transport error walks `fallback_transport` (`client.rs:114-139`) | resends (latent: Butler sets no fallback, `main.rs:1368`) | skipped when `scope.mutating()` |
  | R6 | ureq recycled-connection prelude retry (`unit.rs:256-276`) | resends on a stale pooled socket | structurally impossible: each scoped exchange builds its own agent with `max_idle_connections(0)` (`http_kms.rs:290-294`); a **structural control** (server-side connection count), not a proven-red plant |

  Reads keep today's behaviour at R1–R5 (the probe and every non-mutating call may still use them).
- **O2-a, the non-mutating probe contract (M5, M4).** For a mutating call `invoke` first runs `ensure_negotiated(scope)` when the era
  is `Unknown` or the OAuth token cell is empty or its **known** remaining lifetime is below `scope remaining + TOKEN_MARGIN`. The
  bounds are stated separately. **Logical probe methods: at most two**, `tools/list` first and `ping` once only if `tools/list` is
  answered "method not found" or the reserved modern rejection; both failing is `NotDispatched(ProbeUnsupported)`. **HTTP exchanges:**
  the existing negotiation (modern attempt, on a non-reserved 400 `initialize`, the `initialized` notification, the legacy call) and
  the discovery GETs, each at most once; S2b records the exact exchange sequence of a cold legacy OAuth fixture in the Implementation
  Notes and the test asserts it exactly. **OAuth acquisitions: at most one per call across discovery, legacy, flight and repair**, held
  as a per-scope budget in `OAuthShared`; a second need, including `after_unauthorized`, makes the probe fail as
  `NotDispatched(TokenBudget)` (a 401 on a probe of a write call is **not** retried). Token lifetime is the issuer's: a **known**
  lifetime shorter than the remaining wall plus the margin is `NotDispatched(TokenLifetimeInsufficient)`; an **absent** lifetime is
  accepted with no guarantee (D-23-9-35). The probe sets `Era` to `Modern` or `Legacy(session)`. Then `scope.arm_write()` (which
  fails after cancel or a terminal claim) is taken immediately before the one mutating `tools/call` on the resource view, **after
  the adapter has appended the intent row** (D-23-9-38); its `WritePermit` is dropped when that exchange ends. The probe,
  `initialize`, discovery and token traffic never arm.
- **Closed classification (M3, M6, D-23-9-24 B) of a mutating call's end state.** Rule: *after `may_have_sent()` is true every end
  state is `RemoteOutcomeUnknown` unless listed as definitive below.*

  | End state | Class |
  |---|---|
  | scope cancelled, wall passed, or connect, TLS, discovery, token, probe, DNS, intent append, or any step before the write permit's first write attempt failed, with `may_have_sent() == false` (stable once cancelled) | `NotDispatched(reason)` with the matching `NotDispatchedReason` |
  | transport kind has no scoped view, probe unsupported, token lifetime insufficient, token budget | `NotDispatched(reason)` |
  | 2xx whose body is a well-formed JSON-RPC response with the matching id and a result whose content is well formed (including an MCP `isError: true` tool-level failure: the server answered) | the existing success, or the existing tool-error / `ServerError` (definitive answers) |
  | a well-formed JSON-RPC error object with the matching id | `ServerError` (definitive answer) |
  | after the marker: timeout, disconnect, cancel, no response, 1xx, 3xx (including `PolicedIo`'s refusal), 4xx including 400, 401, 403 (typed or generic), 404, 409, 422, 5xx | `RemoteOutcomeUnknown` |
  | after the marker: a 2xx with an undecodable, oversize, credential-reflecting or mismatched-id body, an unexpected envelope, or malformed result content (decided by the adapter's `call_write` extractor, D-23-9-37) | `RemoteOutcomeUnknown` |
  | a failure after the marker but before any byte was written | `RemoteOutcomeUnknown` (the marker is may-send, never narrowed) |
  | post-return capability recheck or outcome-row append failure on a returned write (S1 adapter) | `RemoteOutcomeUnknown` (with `AuditState::IntentOnly` for an append failure) |

**Acceptance.** `scoped_call_23_9` (AC-N3b, AC-N7 protocol leg) with **scripted ports** (a labelled control; the real resolver test
is in S3): leader and waiter (leader cancelled), discovery, probe, initialize, repair; every replay site R1–R5 with a mutating call
produces exactly one `create_issue`-bodied request, each on its own era-mixed fixture variant that **reaches** the branch without
bypassing the probe (R1: the probe is served, the call answered 400; R2: the cache is legacy and the call draws `ModernRejection`;
R3: the session expires between probe and call; R4: the token is rejected at the write; R5: a fallback is configured and the
transport errors); every row of the classification table; cancel during a cold OAuth token exchange, during discovery and during the
legacy `initialize` probe: `may_have_sent() == false`, zero `create_issue` bodies, `NotDispatched`, zero invocation rows (the intent
row is appended only after the probe); a 401 on a probe is `NotDispatched(TokenBudget)` with exactly one mint; a short, an absent
and a long `expires_in`; `tools/list` unsupported with `ping` accepted, and both unsupported; the exact exchange sequence above; a
held discovery and a held token socket closed by cancel; non-HTTP transport refusal; reads unchanged; 23.1 `mcp_oauth_23_1`
controls unchanged. Package check: `-p maos-mcp --features oauth`.

**Plants (one site each).** (a) recompute the deadline at the probe's retry; (b) R1 guard removed alone; (c) R2 guard alone; (d) R3
guard alone; (e) R4 guard alone; (f) R5 guard alone; (g) classify a post-marker 4xx as definitive; (h) arm the write permit before
the probe request (the cold-probe cancellation case reddens); (i) let a probe 401 re-mint (the exchange-sequence and one-mint
assertion reddens). Each witness variant is shown to reach its branch.

### S2c — `spirits/butler` (parallel after S1)

**Files owned.** `spirits/butler/src/lib.rs`, `spirits/butler/tests/` (new `publication_23_9.rs`; migrate the existing implementers
`acceptance_18_4.rs:98`, `inference_seam_18_1.rs:490`, `:627`, the in-crate implementer `lib.rs:2341`, and every `ButlerSeam::attach`
caller inside the `spirits/butler` crate and its tests: four of the five `ButlerMcpPort` implementers; the fifth, in
`crates/maos-bin/src/main.rs:1188`, and all callers outside the crate migrate in `S3`).

**Consumes (from S1, exact).** `maos_domain::ports::mcp::McpError::{NotDispatched, RemoteOutcomeUnknown}`; Butler does not depend on
`maos-kernel-core`, `maos-mcp` or `maos-secrets` and does not name `CallScope`.

**Delivers (exact).**

- `pub trait FiringHandle { pid(), deadline(), is_current() }` (lock-free by contract: S3 implements it over `FiringScope::is_live()`).
- `ButlerMcpPort` (stays `async_trait`; every implementer migrates; **required cutover**, see the checkpoints):
  `fn paired_read(&self, firing: &dyn FiringHandle) -> PairedRead` (required, synchronous: `block_on_sync` polls once and panics
  on `Pending`, `lib.rs:2049-2063`) with `PairedRead { calendar: Result<Vec<CalendarEvent>, ButlerMcpError>, comms:
  Result<Vec<CommsMessage>, ButlerMcpError> }`; `write_linear_note(&self, firing: &dyn FiringHandle, title: &str, content: &str)` and
  `fetch_figma_summary(&self, firing: &dyn FiringHandle)` gain the handle. `calendar_events` and `comms_messages` are removed.
- `Butler::idle_pass_scoped(&self, firing: &dyn FiringHandle)`. **The unscoped `on_idle` of a Butler that has a live MCP port
  makes no network call** (it records `pass_error = "scoped firing required"` and publishes nothing), so a caller that reaches
  the object through the unscoped entry (`fire_on_idle(&SCB)` or any future caller) cannot perform unscoped I/O (M7); the
  built-in scenario path without a port is unchanged.
- **The publication gate (M2, M5, D-23-9-26, D-23-9-27).** `ButlerSeam::attach` gains an explicit `spirit_id: &str`; the seam owns
  `Mutex<BTreeMap<String, Arc<PublicationGate>>>` keyed by the exact manifest Spirit id (entries live for the seam's lifetime, no
  alias semantics), and every Butler object attached for one id, including the upgrade successor, shares that gate. **Publication
  is `gate.publish(firing, effects)`: the gate mutex is taken, then `firing.is_current()` is evaluated *inside* the gate, then the
  effects run, with no kernel lock held and no kernel lock taken for write**; lock order is in the contract section. The set:
  `last_notification`, the output channel, scalar and halt write with `last_halt_receipt`, `last_assessment`, `refuse()` (a dead
  firing's `refuse` is a no-op), the pick's consume of `last_notification` (`lib.rs:1574-1600`), and the `--once` reader's read of
  output and `pass_error`. The scalar write's PID is resolved by name today (`main.rs:545-549`, `:1057-1059`); inside the gate the
  write is **refused** when the handle's PID differs from the scalar port's bound PID. The scalar PID resolution takes the
  scheduler map's **read** lock inside the gate; that is the one allowed cross edge and the reason no kernel lock may wait on the gate.
- `ButlerSeam` identity: `next_identity() -> u64` and `by_identity(u64) -> Option<Arc<Butler>>` over a `Weak` map; the Butler's
  scoped-idle object carries the identity (S1's constructor takes it). No `register_live` and no installed-generation field (H3).
- **Inference and post-pass (M5).** The firing checks `is_current()` immediately before `infer_proposal` (`lib.rs:1113`); a cancel
  that lands between that check and the call can waste one inference but cannot publish, because publication re-checks inside the
  gate. The claim is "no publication and no inference start after expiry was observed". The post-pass hook (`lib.rs:1028-1030`, a
  digest render, today resolving a late `pid_of()`, `:427-431`) takes the **admitted PID from the handle** and runs outside the gate
  only after the firing's publication committed; a firing that dies after its publication may still run its own post-pass (a local
  render attributed to the admitted identity), stated and accepted.
- Typed option-pick result: `OptionPickOutcome.effect` becomes an enum (`LinearNoteWritten`, `NotDispatched(NotDispatchedReason)`,
  `RemoteOutcomeUnknown(UnknownDetail)` with `UnknownDetail { audit: AuditState }`, plus existing effects); never `written` for the
  latter two, and the flag travels as a type, never as text. `handle_option_pick(pick, work_mode, port, firing)` returns `Ok(outcome)`
  for both because the decision is recorded and the pending notification consumed in either case (O5). Pre-decision refusals return
  their existing or new `ButlerMcpError` **without consuming**.
- Lane-busy on both lanes with inference bound reaches `refuse` and clears a pending option for a **live** firing: the existing rule
  for a failed pass, accepted (L8).

**Acceptance.** `publication_23_9` (AC-N5) with a fake handle and barrier-controlled scalar port; existing Butler tests pass with
migrated implementers. Package check: `-p butler` only (the workspace is not expected to compile until `S3`).

**Plants.** per-effect check without the common lock; `refuse` outside the gate; the liveness check moved outside the gate; the
unscoped `on_idle` performing a network call.

### S3 — `maos-bin` wiring (after S2a, S2b, S2c)

**Files owned.** New `crates/maos-bin/src/butler_lanes.rs` (a **lib module**), `crates/maos-bin/src/lib.rs` (declaration),
`crates/maos-bin/src/main.rs` (`:647-715`, `:1052-1085`, `:1147-1303`, `:7014-7160`, `:7541-7640`, `:11343-11431`),
`crates/maos-bin/src/butler_root.rs` (`:31-49`), `crates/maos-bin/src/mcp_oauth.rs`, `crates/maos-bin/src/bounded_resolver.rs` (only
if `with_deadline` is missing), `crates/maos-bin/Cargo.toml` (D-23-9-21), every other `ButlerSeam::attach` and `ButlerMcpPort`
caller outside `spirits/butler` (the list S1 records), new `crates/maos-bin/tests/butler_mcp_execution_23_9.rs`.

**Consumes (exact).** From S1: `FiringScope`, `live_scoped_identity`, `fire_on_idle_scoped`, `admit_operation_scope`, `CallScope`,
`Channel`, `WritePermit`, `WriteContext`, `OperationClass`, `McpClientAdapter::{with_class, call_write, record_unknown}`, the typed
`McpError` variants. From S2a: `TimedHttp::scoped`. From S2b: `ScopedIo`, `McpClientImpl::scoped`, `OAuthClient::with_io`. From S2c:
`FiringHandle`, the new `ButlerMcpPort`, `ButlerSeam::{attach(spirit_id, ..), identity allocator, lookup by identity}`, the gate,
`OptionPickOutcome`.

**Delivers.**

- `butler_lanes.rs`: one process-wide lane per server (**calendar, slack, linear, figma**): a dedicated `std::thread` worker fed by
  a bounded channel of capacity 1; one running, zero queued; typed `LaneBusy`; an RAII lease released only when the worker acks
  cancellation or unwinds (a panic acks); a later firing is refused until then. The job body is injected (production default is
  the real body) so the bin tests can place barriers. Shutdown is a bounded join after cancel; a hung DNS lookup cannot be
  interrupted (L7), the join times out and is recorded. A lane can be `Quarantined` (D-23-9-36): it refuses writes until restart.
- The hook thread submits the Calendar and Slack reads, then waits for both results or scope death (poll plus wall), then cancels
  the `CallScope`. The liveness check precedes the capability mint, both on the worker; mint runs at `firing.pid()`; the
  `AtomicU32` `spirit_pid` and its fixup (`main.rs:1148`, `:7146-7152`) are removed for the MCP port (D-23-9-03 A). The comment
  `main.rs:1268-1269` is removed.
- Per-call scoped client as in "Scoped OAuth and DNS": resource view (10 MiB, `Channel::Resource`), OAuth view (64 KiB,
  `Channel::Auth`), the concrete `ScopedResolver` over `BoundedResolver`, `McpClientImpl::scoped`, and the adapter class (`Read`
  for the paired reads, `Write` for the door). Static and OAuth servers both take this path; static auth is not routed through OAuth.
- **Static-server policy (D-23-9-22 A).** A static server's resource POST is vetted by `OutboundPolicy::strict()` with a
  **static-specific** setting read only for static servers, `MAOS_MCP_<S>_ALLOW_PRIVATE=1` (distinct from `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE`;
  it does not make the server OAuth, `mcp_oauth.rs:78-80`, `:236-249`). Loopback `http` literals stay allowed as in 23.1. A refused
  configuration fails at boot for that server with a typed code naming the setting. **Irrecoverable refusals under D-22 A:** plain
  `http` to a non-loopback host, link-local and other reserved ranges (`outbound.rs:167-196`, `:233-253`), all accepted by the old
  kernel adapter (`main.rs:1343-1356`). A breaking change, released as such; D-22 B would need its own ruling.
- **Feature graph (O1 = S, i; D-23-9-21 B).** Add `"maos-secrets/timed-http"` to `network`; `online-adapters` keeps
  `"maos-secrets/http-kms"`, `"maos-sso/discovery"`, `"maos-mcp/oauth"`. Consequences: the `network`-only profile compiles
  `TimedHttp` in `maos-secrets`; `ureq`, `rustls` and `webpki-roots` are already in the graph through `maos-kernel-core` `[INFERENCE]`
  so no new lock entry is expected (S5 checks); `--no-default-features` and `air-gap` do not enable `timed-http` (S5 checks by
  feature tree); stripped size re-measured; no CI file is edited (a named gap).
- **O4, replaced Butler, live identity (H3, M7; D-23-9-33).** Every Butler builder wires the shared port and the gate through
  `ButlerSeam::attach(spirit_id, ..)` and builds its object with `make_spirit_obj_with_scoped_idle(.., identity)`, where `identity`
  is a process-unique `u64` from the seam; the seam keeps a `Weak<Butler>` per identity (pruned on lookup). There is **no registration
  step and no callback**: the door asks the kernel for `live_scoped_identity(&scb)`, which returns `(identity, generation, epoch)`
  from the **one** runtime snapshot the dispatcher itself uses, then finds the Butler by identity in the seam. Commit, revert (the
  predecessor is republished with a new generation and is still alive in the cell) and a failed stage are all correct because the
  triple is read from the cell, and a staged object is not in the cell. A swap that lands after the read makes
  `admit_operation_scope` refuse (`pick_scope_refused`, nothing consumed). The `--once` root and the idle watchdog both fire through
  `fire_on_idle_scoped` (the watchdog in S1, the root here); witnesses: commit then revert, failed stage, swap between the identity
  read and the admission, and that after an upgrade the successor's pass uses its own state and PID while the predecessor's late
  publication is refused.
- **Director write (H3, O3, M8).** In `option_pick` (`main.rs:11343-11431`) the order is fixed: (1) `live_scoped_identity(&scb)` and
  the seam lookup by identity; (2) the existing door, principal and context checks run (the scope is not authorization); (3)
  `admit_operation_scope(&scb, live_identity)`: refusal is `pick_scope_refused`, **nothing consumed**; (4) the `linear` lane lease:
  busy is `pick_lane_busy` and quarantined is `pick_lane_quarantined`, **nothing consumed**; (5) decision recorded and the pending
  notification consumed (existing order, O5); (6) the write on the lane worker through `McpClientAdapter::call_write` (class
  `Write`, a `WriteContext` shared with the scope, the Butler's content extractor passed in); (7) the waiter runs the terminal protocol
  of the contract section. Door codes: `pick_scope_refused`, `pick_lane_busy`, `pick_lane_quarantined` (`Conflict`),
  `pick_not_dispatched` (post-decision, consumed, carrying the typed reason), `pick_outcome_unknown` (message "decision recorded;
  remote outcome unknown", carrying the typed `AuditState`), `pick_outcome_finalizing` (a result was received and its outcome row is
  pending; the intent row exists), with the existing `no_pending_notification`, `pick_out_of_range`, `undeclared_action`,
  `acceptance_ledger_failed` kept. Names proposed.
- The `--once` root reader (`main.rs:7625`, `butler_root.rs:31-49`) takes the gate before reading output and `pass_error`; it may
  wait for a finishing publication, which is stated and accepted.
- The fifth `ButlerMcpPort` implementer (`main.rs:1188`) migrates.

**Acceptance.** `crates/maos-bin/tests/butler_mcp_execution_23_9.rs` (AC-N2, N2b, N3c including the real `ScopedResolver` test, N4
lease leg, N6b and N6d, N7 door and terminal-race legs): see the witness table. Existing `butler_8_14b` and `journey_butler` tests
pass. The whole workspace compiles at this join.

**Plants.** Per the witness table: `Lane::submit` inline for N2b, mint-before-check and the `ScopedResolver` post-answer check for N3c,
lease release at waiter return for N4, the worker-body liveness check and the recheck skip for N6, the intent append, the takeover
and the `begin_append` revocation for N7.

### S4 — witnesses (after S3; new test files plus additive fixture edits)

**Files owned.** `crates/maos-journey-test/tests/butler_mcp_execution_23_9.rs`, and **additive edits** to the existing
`crates/maos-journey-test/src/lib.rs` (a held Slack fixture, a Linear fixture counting `create_issue`-bodied requests and handler
executions, an era-mixed server, a causal release). It consumes the daemon binary and 23.1's `ConformantMcp`, `OAuthFixture`,
`hold_token_endpoint`.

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

`maos-kernel-core` already depends on `ureq`, so a "ureq absent" check is not meaningful; the check is where `maos-secrets`
compiles its timed transport. Missing evidence is an open gate, not a pass.

## Witnesses and plants, AC6g and AC-N1..N9

Names and files are **proposed**. A plant is a one-at-a-time proven-red mutation of a **single site** (planted in the real tree,
restored, one image; `docs/testing/proof-contract.md` "Plants (AC7)"), and each plant run must show that the witness reached the
mutated branch. Structural controls (assertions that cannot be turned red by a one-site mutation) are labelled as such and are
not counted as proven-red plants. Tests are deterministic, every wait is bounded, no elapsed-time assertion.

**AC6g (restated for a production daemon).** Real `maos` binary, keyed daemon (`MAOS_AUDIT_KEY`, as `run_daemon`), `maos run
spirits/butler/manifest.toml --live --once`, a Calendar fixture behind OAuth with a held token endpoint, a Slack fixture (static
bearer), a Linear fixture. Observed: (1) the Calendar fixture records the daemon's token request and holds it; (2) while it is
held, the Slack fixture records its governed `tools/call` and answers; (3) the test releases the token **causally, after it
observes Slack's answered `tools/call`** (the hold is bounded by the token exchange's 5 s cap, `mcp_oauth.rs:179-186`, so Slack
must be ready first: the fixture signals readiness before the daemon starts); (4) the pass completes using both sources; (5) after
exit the reopened journal holds one args-only row per call and no credential canary appears on any surface. Both transports.
Plants, each a single site in S3's `butler_lanes.rs`/the live port (S3 names the exact statements in its Implementation Notes
before S4 starts): **P-a** the live `paired_read` waits for the Calendar job's result before submitting the Slack job; **P-b**
`LaneTable::lane(server)` returns the Calendar lane for the Slack server. Boundary (Q5 `out`): one Butler on the daemon.

| AC | Layer and witness | What it must observe | Plant that must turn it red |
|---|---|---|---|
| N1 | kernel, `tests/firing_scope_23_9.rs`: one blocking thread held by a gate, firing admitted (object, generation and epoch bound), `replace_runtime`, gate opens; plus: cancel before admission, cancel after admission, dispatcher timeout while a test gate is held, **pause then resume between two polls**, and the swap-versus-gate-holder control (S1 test design) | the bound **predecessor's** hook body does **not** run after replacement (the test counts bodies per object); `SkippedStale`; `last_idle_fire_ns` unchanged; a fresh admission runs the successor once; after pause then resume the old scope's `is_live()` stays false; `cancel()` returns while the test gate is held; the dispatcher returns at its wall without waiting on the gate | single site 1: remove the pre-body `is_live()` check in the dispatch closure: the bound predecessor's body runs once (asserted) and the outcome is no longer `SkippedStale`. Single site 2: add `SkippedStale` to the stamped set. **Single site 3: drop the epoch comparison in `is_live()`: the pause→resume case reddens.** The swap-versus-gate-holder test is a **structural control** (no single-site plant exists, because the cycle needs the rejected fence) |
| N2 | bin test (S3), **narrowed claim (D-23-9-29)**: real dispatcher and watchdog, production Butler builder, the Calendar lane held at a gate, a second Spirit | the second Spirit's `on_idle` completes while the gate is held. This restates the scheduler's existing independence (20-9's `idle_watchdog_fires_due_spirits_side_by_side`, `on_idle_substrate.rs:286-287`, is green at baseline): a **regression control, not proof that lanes release the blocking pool**; the hook thread still waits on the pool for at most the wall | control plant only: 20-9's own (await the fire inline in `dispatch_due`) |
| N2b | bin test (S3): the gated call executes on the **lane worker thread**, not the hook thread (thread identity asserted), and Calendar and Slack run concurrently | with Calendar held, Slack's call completes on its own lane worker | single site: `Lane::submit` executes the job inline (`job()` on the caller's thread) instead of sending it to the worker: the thread-identity assertion reddens and Slack stalls behind Calendar |
| N3 | **split.** **a** `maos-secrets/tests` (S2a): per-phase holds and the connect clamp seam; cancel before a write on the `Auth` channel and on an unarmed resource stream: no bytes reach the peer. **b** `maos-mcp/tests/scoped_call_23_9.rs` (S2b), with **scripted I/O ports** (a labelled control): the scope's deadline passed (bounded poll of `Instant::now()`) before the probe; leader/waiter with the leader cancelled; a scripted delayed name answer after cancel never dials; the exact exchange sequence of a cold legacy OAuth fixture with one mint and zero mutating bodies before the permit. **c** bin (S3): queue, mint, real tool call, dispatcher outcome, and the **real** `ScopedResolver` late-answer-after-cancel test. Static and OAuth both | one admission; a phase held past the wall ends with the client closing; no later phase request; no token published by a cancelled leader; **zero mint rows** in c; `BudgetExceeded`; "no publication is admitted after expiry" | a: per-exchange timeout instead of the scope deadline; a2: `check_write` skips the `Auth` channel. b: recompute the deadline at the retry. c: mint before the scope check with the queue held (the witness asserts the mint row count); c2: `ScopedResolver` skips its post-answer liveness check |
| N4 | `maos-secrets/tests` (socket) and bin test (lease) with explicit barriers | cancel closes the registered socket; a late-registered socket never writes; the old release does not clear a newer registration; the lane stays leased until the worker acks; a newer firing gets `LaneBusy`, then succeeds after the ack | release the lease when the waiter returns; second: register after the first write; third: release by slot not token |
| N5 | `spirits/butler/tests/publication_23_9.rs` (S2c), barrier-based | a dead firing publishes nothing (no `refuse` wipe); no inference started after a dead check; two firings never interleave; all-or-none; consume serialized; cancel exactly between check and first effect finishes the publication (D-09); replacement during a publication, predecessor and successor on one gate (no stale publication after the successor's); **pause then resume between two polls: the old firing's gate check fails (epoch), so no publication, no mint and no I/O**; digest uses the admitted PID; the unscoped `on_idle` of a Butler with a live port makes no network call and records `pass_error` | per-effect check without the common lock; `refuse` outside the gate; check outside the gate; (kernel side, N1) the epoch comparison removed from `is_live()` |
| N6 | **four subcases with real barriers.** **a Denied** (journey): manifest without the scope: zero requests, zero mint rows; an existing capability control, **not** tied to the liveness plant. **b Stale or expired before mint** (bin layer, the **production worker body** with a no-op hook trait whose test implementation parks the worker **before** its liveness check; then `replace_runtime`, or the test dispatcher's narrowed ceiling passes the wall; then release): baseline zero mint rows and zero requests. **c Revoke before return** (journey): hold the fixture response, revoke through the operator surface, release: read class `Unauthorized` with no delivery; write class unknown with its intent row. **d Revoke after return, before recheck** (bin layer with an injected client wrapper holding between transport return and recheck): same expectations. The injected hook trait and client wrapper have production no-op defaults and are recorded as a production gap for the journey legs | as listed | b: remove the liveness check at the top of the worker body (single site): **the mint row appears (the mutation-sensitive signal)**; the request count is not asserted for the plant because the scoped socket or the waiter's next poll may still stop it, and that downstream defence is intentional. d: skip the post-return recheck for class `Write`: the response is delivered |
| N7 | `maos-mcp/tests` (S2b: R1–R5 variants, classification, `isError`, malformed content) and bin/journey door pick against a Linear fixture (S3/S4). **Terminal races** per the race table, each with barriers: worker claims then hangs before `begin_append` (waiter takes over after `FINALIZE_GRACE`, the worker's `begin_append` fails, exactly one outcome row); worker in `Appending` blocked (waiter reports `pick_outcome_finalizing`, intent row only); worker panic inside the claim (lane guard finalizes unknown/`IntentOnly`); waiter first with marker set; waiter first with marker clear; cancel racing `begin_write`; intent append failure (nothing sent); outcome append failure (quarantine, stderr line, `IntentOnly`); permanently stalled worker | **post-dispatch paths**: exactly one `create_issue`-bodied wire request and at most one handler execution; **pre-dispatch paths** (cancel before the marker, probe failure, intent append failure): zero such requests; an intent row exists **before** the first write byte on every post-dispatch path; `remote_outcome_unknown` is never reported without that row; a NotDispatched after the intent writes the closing `#not_dispatched` row and before it writes nothing; no delivery after a lost claim; option consumed per O5; busy and scope refusals consume nothing | one site at a time: the R1, R2, R3, R4, R5 guards (S2b plants b–f); drop the intent append (the intent-row-before-byte assertion reddens); remove the waiter's takeover (the hang-before-append case never resolves: bounded join fails); remove `begin_append` revocation (two outcome rows); make `check_write` skip the `Auth` channel (cancel-before-write on auth reddens) |
| N8 | existing `mcp_oauth_23_1` controls rerun unchanged | session id kept; 401 uses well-known; typed 403 mints nothing and does not replay initialize; generic 403 stays generic | existing 23.1 plants (E231-P10, E231-P11), rerun and **executed** |
| N9 | measurement, not a plant | `tokei` before and after each kernel-touching slice; `xtask kloc-check --json` (≤ 24,000, alarm 23,000); `check-kernel-baseline` and re-pin; `recovery_lane_ceiling_rule`; the `maos-domain` delta; stripped size against `tests/integration/release-size-limit` (48,836,277 B, superseding 41,943,040 B per the epic), re-measured at landing; the S5 build and tree commands | — |

Original 23.1 AC1-AC9 are preserved by the AC-N8 rerun; AC6(g) is replaced by the restatement above plus AC-N2b.

## Tasks & Acceptance

**Execution** (nothing started).

- [x] `S0` Operator rulings O1-O5, Q1-Q9, D-23-9-01..20 (2026-12-06). First non-Claude review (revision 2): APPROVE WITH CHANGES,
  applied here.
- [ ] `T1` Scoped non-Claude re-review of the changed items (Review gate). **Blocks `S1`.** The operator rulings listed in "Operator
  rulings still needed before S1" are also required before `S1`.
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

Three non-Claude reviews have run (of revisions 2, 3 and 4), after one Claude-family review. The table gives each of the 15 original checks with
its status after the latest review and what the next scoped re-review verifies, each with the file and line read. Nothing here is
counted as satisfied unless a reviewer said so.

| # | Check | Status after the review of revision 4 | Revision 5 action; what the re-review verifies |
|---|---|---|---|
| 1 | Socket owner: every `IoSubsystemPort` method `transport_inner` calls; cap; `bind` propagation | PARTIAL, resolver layer resolved in revision 4 plan | unchanged; verify the OAuth view and cap plan |
| 2 | Sent marker above TLS within ureq 2.12's contract | **SATISFIED (structural)**, direction confirmed again | `check_write` on every channel added; verify the wrapper checks before every write |
| 3 | Feature graph in every profile; lockfile | not compiled; commands listed | unchanged |
| 4 | Static-server policy | needs the operator ruling on D-22 | listed in "Operator rulings still needed" |
| 5 | Replay sites and probe | PARTIAL | logical-probe versus exchange bounds, one-acquisition budget, 401-on-probe refusal; verify the exact cold-legacy-OAuth sequence |
| 6 | Classification and terminal owner | FAIL (no-row case, claimant stall) | intent-first audit, staged claim lease with takeover, typed outcome; verify every row of the race table |
| 7 | Scope and cancellation | PARTIAL (pause then resume) | activation epoch, lock-free; verify atomic ordering and the pause→resume witness |
| 8 | Door write | PARTIAL (registration after commit) | live-identity pull; verify commit, revert, failed stage and delayed-callback cases (there are no callbacks) |
| 9 | Publication gate and lock graph | PARTIAL (graph not total) | invariants R1–R4, S1 maps the real nested locks, M2 test design; verify |
| 10 | Opt-in rule | PARTIAL | unchanged; verify callers |
| 11 | Replaced Butler | PARTIAL | identity pull; verify every builder |
| 12 | Disjointness and compilation | RESOLVED in plan | unchanged |
| 13 | Witnesses | FAIL (barriers, predicates) | N1, N3, N5, N6, N7 rewritten; verify each reaches its branch |
| 14 | Envelope | reforecast | +196 to +377 kernel, +100 to +190 domain; verify |
| 15 | Residual risks | FAIL (no-row, guarantee weakened) | restated below as **proposed** residuals pending the operator's rulings |

Proposed residuals, not accepted until the operator rules (see "Operator rulings still needed before S1"): lane-busy `refuse`
clearing a pending option for a live firing (L8); a bounded join and an uninterruptible DNS lookup (L7: the lease stays held, the
intent row stands); under D-23-9-27 A, a publication admitted before a transition finishes after it; a post-pass render after a
dead firing's own publication; a worker hung inside the audit append leaves only the intent row and `pick_outcome_finalizing`
(the log convention reads it as unknown); a write outcome-row failure quarantines the lane until restart (D-23-9-36); the CI matrix
gap for the `network`-only profile.

## Implementation Notes

Not started. Constraints carried from the design: no change to the Spirit `Ctx`, guest vtable or WIT; per-server outbound policy,
address binding, original-host SNI, no redirects and the response cap unchanged; a cancelled OAuth waiter leaves only its wait, a
cancelled leader resolves its own flight and cannot publish a token; no credentials or entity payloads in diagnostics; a remote
effect cannot be rolled back by dropping the socket. The legacy-initialize 403 selection is 23.1's landed scope (AC-N8 reruns it).
Each slice owner appends the exact public signatures it landed here.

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
  30, 33, 36 amended. A new plan section lists the operator rulings still needed before S1.

## Review Triage Log

First review (Claude family, revision 1): resolved in revision 2. Second review (non-Claude, revision 2): resolved in revision 3.
Third review (non-Claude, revision 3): resolved in revision 4. Fourth review (non-Claude, revision 4, APPROVE WITH CHANGES):
every finding is changed or rejected with a reason:

| Finding | Resolution in revision 5 |
|---|---|
| H1 O5 has a no-row case on append failure | **Changed, and the claim is restated honestly.** An unconditional *outcome* row is impossible if the audit store dies after a send. The plan therefore appends a durable args-only **intent row before the permit is armed** (D-23-9-38): no byte is sent unless that row exists, so a possibly sent write always has a row before it can be reported; an intent row without an outcome row reads as unknown. If the store is down before the send, nothing is sent (`NotDispatched(AuditUnavailable)`). Outcome-row failure keeps the intent row, reports `IntentOnly`, quarantines the lane and writes a payload-free stderr line (the documented fallback). Ruled as D-23-9-38, because a closing `#not_dispatched` row after an intent is a narrow departure from O5's "NotDispatched writes no row" |
| H2 pause then resume revives a scope | **Changed.** A monotonic activation epoch on the SCB, bumped (seq-cst) **before** the CAS that leaves `Running`; every `FiringScope` captures it and `is_live()` compares it, so resume never revives an old scope; lock-free; D-23-9-39; pause→resume-between-polls witness and single-site plant |
| H3 Butler registration after commit is not implementable (no generation in `SwapCommitted`, revert) | **Changed.** No registration and no callback: the seam keeps `Weak` handles by an object `identity` carried in the scoped-idle capability, and the door reads `live_scoped_identity(&scb)` (identity, generation, epoch) from **one** runtime snapshot, then looks the Butler up by identity and admits with the full triple. Commit, revert and failed stage are all covered because the answer is read from the cell the dispatcher uses (D-23-9-33) |
| H4 worker-first claim can hang or panic unresolved | **Changed.** The claim is a staged lease (`Held` then `Appending`); a waiter takes over a `Held` claim after `FINALIZE_GRACE`, the worker's later `begin_append` fails; a panic unwinds through the lane guard, which finalizes the open claim as unknown/`IntentOnly`; a hang inside `Appending` is reported as `pick_outcome_finalizing` with the intent row durable, and is a stated residual; `record_unknown` never blocks the report (the intent row is already durable) |
| M1 D-27 weakens approved guarantees; lock graph is not a proof | **Changed.** D-23-9-27 is now an explicit operator ruling with A (gate-only plus epoch), B (a fence with a deadlock-free order) and C (serialize on the existing lane), with recommendation A; the lock table is stated as invariants R1–R4 and S1 must map the real nested locks (capability, halt registry, TL, journal, ledger) before code; residuals are labelled proposed until ruled |
| M2 lock-test barrier cannot complete | **Changed.** The barrier asks the writer to hold the map write lock until the reader has *attempted* its read, then releases the writer, which never waits for the gate; both must join. It is a labelled **structural control**: no single-site plant exists because the cycle needs the rejected design |
| M3 unarmed traffic and cancel | **Changed.** `check_write(Channel)` runs before **every** write attempt on every channel and refuses after cancel or deadline; only an armed resource write also sets the sticky flag; `arm_write()` fails after cancel or a terminal claim; witnesses for auth and unarmed cancel-before-write |
| M4 probe and token bounds | **Changed.** At most two logical probe methods; the total exchange sequence of a cold legacy OAuth fixture is asserted exactly; OAuth acquisitions are capped at one per call across discovery, legacy, flight and repair, and a 401 on a probe of a write call is `NotDispatched` (no re-mint) |
| M5 N6b plant can stay green | **Changed.** The injected barrier sits **before** the production worker body's liveness check (the production body is under test through a no-op hook trait); the mint row is the mutation-sensitive signal; the request count is not asserted for the plant because downstream defences may still block it |
| M6 typed result contract | **Changed.** `McpError::NotDispatched(NotDispatchedReason)` and `McpError::RemoteOutcomeUnknown(UnknownDetail { audit: AuditState })`, typed to the door; `WriteContext` (token, server, tool, args) owned by the scope so the waiter can record; no string matching |
| Accepted by the reviewer without change | The removal of write retries, the resource route, the marker-versus-probe discrimination and the package-scoped checkpoints |

Earlier dispositions are in the revision history of this file (revisions 2 to 4).

## Verification

None run for this draft. When implementation proceeds, every cargo invocation uses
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
