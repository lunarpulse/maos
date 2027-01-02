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

Runs the spine's SQ-1 spike first: it times each primitive of a stop alone on an isolated hosted CI runner of a named class and answers whether a call scope can reach the kernel's provider call without a kernel edit. Its numbers decide the declared bound, whether 100 ms is reachable and the kernel forecast, before the stories that depend on them are built.

## Requirements

- **E42-REQ-02a — Primitives:** The spike shall time the token refusal, the socket cancel, the process-group kill, the cgroup kill where a cgroup exists, the container runtime kill, a pidfd signal of the direct child and the fsync pair of a hold write, each over at least 299 samples.
- **E42-REQ-02b — Record:** The page shall record per primitive n, median, P99 and maximum, and the runner class, kernel, container runtime version and whether a delegated cgroup and a pidfd were available.
- **E42-REQ-02c — 100 ms:** The page shall say whether 100 ms is reachable by the sum of the primitives.
- **E42-REQ-02d — Probe:** The probe shall state yes or no on whether a scope can be attributed to a Spirit at the policed port and reach the kernel's synchronous provider call without an edit under `crates/maos-kernel-core/src`, naming the files touched.
- **E42-REQ-02e — No bound:** The story shall declare no bound.
- **E42-REQ-02g — Runner first:** Before any timing, the story shall record that the runner class offers a container kill, a delegated cgroup and a pidfd, and whether the samples of the stop harness (design D14, about 10,000 stops) fit its job time limits when split; IF one of these fails, THEN the story shall return the options to the operator.
- **E42-REQ-02f — Clock:** IF a primitive is timed with a mismatched clock, THEN the harness shall refuse the run.

## Acceptance from the design

- The probe uses a decorator of the Host's inference port and a thread-local scope read by a scoped wrapper of the policed port; providers take that port from `maos-bin` (`crates/maos-bin/src/provider_catalog.rs:160-165`).
- The run is done once on the named runner class, started by dispatch; its numbers are committed.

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
- Decision (operator, 2027-01-01): the run does not use the workstation, which cannot be made quiet. It runs on an isolated hosted CI runner of a named class, started by dispatch; this amends OD-2 A. The three runner facts and the job time limits are not checked yet (E42-REQ-02g).
- Runner facts, measured 2027-01-02 (throwaway workflow, run 53160191742) on `ubuntu-24.04` and `ubuntu-24.04-arm`: kernel 7.0.0-1020-azure, 4 CPUs, Docker 28.0.4. pidfd: yes. Delegated cgroup: none in a plain job step; available under `sudo systemd-run --scope -p Delegate=yes` with the scope handed to the runner user, where `cgroup.kill` emptied a three-process group in 0.46 ms (x86_64) and 1.43 ms (arm64), one sample each. Container kill, 100 samples: median 45 ms, P99 63 ms, max 65 ms (x86_64); median 47 ms, P99 54 ms, max 60 ms (arm64). Still open: whether the split samples fit the job time limits.
- Code anchors (re-read on 6c84279b): the kernel's provider call and its post-call recheck are `crates/maos-kernel-core/src/inference/mod.rs:485-491`; the kernel agent has no timeout (`crates/maos-kernel-core/src/io/mod.rs:88-90`); a cgroup exists only with limits and a delegated writable cgroup (`crates/maos-kernel-core/src/security/sandbox/linux.rs:493-523`).
