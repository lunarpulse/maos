---
id: 2
type: story
title: "The primitives of a stop are timed alone and the reach of a call scope is probed before any bound is declared"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-02]
okrs: [OKR-6]
invariants: [INV-5, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bench, crates/maos-kernel-core/src/inference/mod.rs, crates/maos-bin/src/provider_catalog.rs, crates/maos-domain/src/ports/mcp.rs, crates/maos-bin/src/quarantine.rs, crates/maos-kernel-core/src/security/sandbox/linux.rs, docs/testing]
after: [0]
refined: true
hitl: true
risk: medium
---

# The primitives of a stop are timed alone and the reach of a call scope is probed before any bound is declared

## Description

Runs the spine's SQ-1 spike first: it times each primitive of a stop alone on the quiet machine and answers whether a call scope can reach the kernel's provider call without a kernel edit. Its numbers decide the declared bound, whether 100 ms is reachable and the kernel forecast, before the stories that depend on them are built.

## Requirements

- **E42-REQ-02a — Primitives:** The spike shall time the token refusal, the socket cancel, the process-group kill, the cgroup kill where a cgroup exists, the container runtime kill, a pidfd signal of the direct child and the fsync pair of a hold write, each over at least 299 samples.
- **E42-REQ-02b — Record:** The page shall record per primitive n, median, P99 and maximum, and the runner class, kernel, container runtime version and whether a delegated cgroup and a pidfd were available.
- **E42-REQ-02c — 100 ms:** The page shall say whether 100 ms is reachable by the sum of the primitives.
- **E42-REQ-02d — Probe:** The probe shall state yes or no on whether a scope can be attributed to a Spirit at the policed port and reach the kernel's synchronous provider call without an edit under `crates/maos-kernel-core/src`, naming the files touched.
- **E42-REQ-02e — No bound:** The story shall declare no bound.
- **E42-REQ-02f — Clock:** IF a primitive is timed with a mismatched clock, THEN the harness shall refuse the run.

## Acceptance from the design

- The probe uses a decorator of the Host's inference port and a thread-local scope read by a scoped wrapper of the policed port; providers take that port from `maos-bin` (`crates/maos-bin/src/provider_catalog.rs:160-165`).
- The run is done once by a person on the quiet machine; its numbers are committed.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-9` (kernel size)
- Must not change: any production code path beyond the probe's scratch branch; the probe's result decides, it does not ship.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-02a, E42-REQ-02b | The spike run | A page with every primitive's n, median, P99, maximum and the runner facts | Review |
| E42-REQ-02c | The page | A stated verdict on 100 ms | Review |
| E42-REQ-02d | The probe | Yes or no with the files touched | Review |
| E42-REQ-02f | A sink on another clock | The harness refuses | Planted red |
| E42-REQ-02e | A probe that edits a kernel file | The report names the edit and fails the story | Planted red |

Verify: Read `docs/testing/e42-spike.md` against the committed raw samples (n at or above 299 per primitive), and run the two planted reds.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#8-seam-s3-the-stop-latency-harness
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (SQ-1, AD-13)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- The spine puts this measurement first (SQ-1); v1.0.0 put it sixth.
- The run is done by the operator on the quiet machine right after the fixes of Epics 38 and 39 are merged, with all other sessions paused (operator, 2027-01-01). The harness is ready before that.
- Code anchors (re-read on 6c84279b): the kernel's provider call and its post-call recheck are `crates/maos-kernel-core/src/inference/mod.rs:485-491`; the kernel agent has no timeout (`crates/maos-kernel-core/src/io/mod.rs:88-90`); a cgroup exists only with limits and a delegated writable cgroup (`crates/maos-kernel-core/src/security/sandbox/linux.rs:493-523`).
