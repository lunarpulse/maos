---
id: 6
type: story
title: "The stop-latency harness times a stop from outside the Host with a process that does not obey"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-06]
okrs: [OKR-6, OKR-1]
invariants: [INV-5, INV-6, INV-8]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bench, crates/maos-bin/src/stop_sequence.rs, crates/maos-tlog/src/scrub.rs, crates/maos-tlog/src/expiry.rs, crates/maos-iac/src/adapter/transparency_log/export.rs, .github/workflows/perf.yml, docs/testing]
after: [4, 5, '36.2B', '36.2B2', '36.3', '43.2']
refined: true
hitl: true
risk: high
---

# The stop-latency harness times a stop from outside the Host with a process that does not obey

## Description

Builds the harness that measures the time from a stop to no further effect, from a process outside the Host, with runners that do not obey and effects that only the process's death can stop. It publishes the measured P99 beside the declared bound, including cells where the log writer is held and the Host dies mid-stop.

## Requirements

- **E42-REQ-06a — Outside:** The harness and the effect sink shall run as processes separate from the Host, on one machine and one monotonic clock, and the harness shall refuse a sink on another clock.
- **E42-REQ-06b — Unmediated effects:** WHERE the class is a native Worker or a container, each runner shall connect to the sink itself every millisecond, so that only the process's death stops the effects; a mediated class shall be separate and labelled as proving the fence only.
- **E42-REQ-06c — Classes:** The harness shall cover a native Worker ignoring SIGTERM, a native Worker with a forking grandchild, a container Worker, a WASM guest in a loop, a provider, an MCP HTTP server, an MCP stdio server and an A2A peer that never answer, a Spirit with a second Worker under another token, and a wide tree of eight Workers one of which forks.
- **E42-REQ-06d — Triggers and loads:** The harness shall time the door, the budget denial and the quarantine each as the trigger, at loads L1 and L2.
- **E42-REQ-06e — T0:** The harness shall take T0 immediately before it sends the trigger, and latency shall be the last arrival minus T0.
- **E42-REQ-06f — Leak and survivor:** IF an effect arrives after the verdict `effective` or inside the 2 s quiet window, or a process of the tree exists after the verdict as seen from outside, THEN the harness shall fail the run and name the class.
- **E42-REQ-06g — Held writer:** The harness shall run cells in which the log writer is held by a scrub, an expiry step, an export and a task-store commit when the stop arrives, and a cell in which the Host is killed between intent and record.
- **E42-REQ-06h — Sample rule:** The harness shall run at least 299 stops per class, trigger and load; all within the declared bound shall be reported as P99 at or under it at 95% confidence.
- **E42-REQ-06i — Extension:** A cell with exactly one miss in its first 299 shall extend once to 473 stops, declared before the run, and keep the claim with at most one miss in all 473; a second miss shall publish the observed P99 and the count.
- **E42-REQ-06j — Page:** `docs/testing/e42-stop-bound.md` shall give per cell n, observed P99, maximum, the declared bound, leaks and survivors, the runner class, CPU, kernel, container runtime version and pidfd, and the declared bound shall be set after 42.2.
- **E42-REQ-06k — Two runs:** The published figure shall be a run on the isolated hosted runner class that 42.2 checked, started by dispatch and named with the figure, and a `stop-latency` CI job shall run per release as a labelled regression run on its runner class.

## Acceptance from the design

- Grading is by the worst class (OD-2 A); the foreign-agent class is added by 42.7.
- The total is a planning figure of about ten thousand stops; the run is split across isolated runners of one class as its job time limits require.
- The effect path of the held-writer cells is unmediated, so the cell tests the kill, not the fence.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-6` (bounded cost), `INV-8` (golden sets first)
- Must not change: the frozen `stop-bound-v1` scenarios, the stop sequence of 42.4 and the Host's behaviour under no stop; a slower result is published as it is.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-06a, E42-REQ-06b, E42-REQ-06e | One class at L1 | Sink log and trigger timestamp give a latency; a sink on another clock is refused | Harness run, planted red |
| E42-REQ-06c, E42-REQ-06d, E42-REQ-06h | Every class, trigger and load | n at or above 299 per cell with P99, maximum, bound, leaks, survivors | Harness run |
| E42-REQ-06f | A tree kill that signals the direct child only | The forking-grandchild cell shows a survivor | Planted red |
| E42-REQ-06f | A verdict returned before the last effect | A leak | Planted red |
| E42-REQ-06g | A stop behind a held writer; a Host killed mid-stop | Bound holds; the stop recorded after release or `recovered` | Harness run |
| E42-REQ-06g | A stop that takes the held writer's lock | The bound is missed by the hold time | Planted red |
| E42-REQ-06i | A cell with one miss | Extends once; a second miss publishes the observed P99 | Harness run |
| E42-REQ-06b | A native class with a mediated-only effect | Refused as a class definition | Planted red |

Verify: On the named hosted runner class run the harness once over every cell and read the page (n, P99, maximum, bound, leaks, survivors, runner facts); run each planted red and see the named failure.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#8-seam-s3-the-stop-latency-harness
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#10-seam-s5-a-stop-behind-a-held-writer-and-a-host-that-dies-mid-stop
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (harness)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13, SQ-1)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- Decided by the operator, 2026-12-25: OD-2 A and OD-4 A; neither holds this story.
- Arithmetic: 299 stops all within the bound give $0.99^{299}=0.0495$; one miss in 473 gives $0.99^{473}+473\cdot0.01\cdot0.99^{472}=0.0498$ (my arithmetic); a smaller n supports nothing about P99.
- Existing latency evidence is not an answer: `crates/maos-kernel-core/tests/nfr_rel_9_revoke_latency.rs:23` budgets 5 s for an in-memory ring verify after 1,000 revocations.
- The old separate story for a stop during a scrub, expiry, export or commit is folded in here and in 42.4: the kill touches none of those; what is measured is that the stop's own writes do not wait on them. The E36 writer-lock hold times are unconfirmed and are measured first. WASM guests are separate runner processes (`crates/maos-wasm-host/src/adapter.rs:50-54`), so that class measures a process kill.
