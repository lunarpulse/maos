---
id: 5
type: story
title: "The stop-latency harness times a stop from outside the Host and publishes the measured P99 beside its declared bound"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-06]
okrs: [OKR-6]
invariants: [INV-5, INV-8]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bench, crates/maos-bin/src/stop_sequence.rs, crates/maos-wasm-host/src/adapter.rs, .github/workflows/perf.yml, docs/testing]
after: [3, 4]
refined: false
hitl: true
risk: high
---

# The stop-latency harness times a stop from outside the Host and publishes the measured P99 beside its declared bound

## Description

Builds the harness that measures the time from a revocation to no further effect, from a process outside the Host, for the hostile cases the epic names, and publishes the measured P99 beside the bound the sequence declares. Its first run is the spine's SQ-1 spike, which says whether 100 ms is reachable before any bound is declared.

## Requirements

- **E42-REQ-06a — Outside:** The harness and the effect sink shall run as processes separate from the Host, on one machine and one monotonic clock.
- **E42-REQ-06b — Effects:** Each runner shall emit one effect to the sink every millisecond until stopped, and the sink shall record each arrival's time.
- **E42-REQ-06c — T0:** The harness shall take T0 immediately before it sends the revocation to the door, and latency shall be the last arrival minus T0.
- **E42-REQ-06d — Classes:** The harness shall cover a native Worker that ignores SIGTERM, a container Worker, a WASM guest in a loop, a provider and an MCP server that never answer, and a Spirit with a second Worker under another token, each at load L1 and L2.
- **E42-REQ-06e — Leak:** IF an effect arrives after the verdict `effective` or inside the 2 s quiet window after it, THEN the harness shall fail the run and name the class.
- **E42-REQ-06f — Sample rule:** The harness shall run at least 299 stops per class and load and shall report n, the observed P99, the maximum, the declared bound and the leak count.
- **E42-REQ-06g — Claim wording:** WHEN all 299 stops of a cell are within the declared bound, the page shall say P99 is at or under the bound at 95% confidence; otherwise it shall publish the observed P99 and the count.
- **E42-REQ-06h — Spike first:** The first run shall measure the primitives alone (token refusal, socket cancel, pidfd kill, container kill) and shall record whether 100 ms is reachable before any bound is declared.
- **E42-REQ-06i — Declared bound:** The page shall publish the declared bound as the sum of the step budgets and the measured P99 beside it, per class and load.
- **E42-REQ-06j — Record:** The page shall name the runner class, CPU, kernel and container runtime version.
- **E42-REQ-06k — CI:** A `stop-latency` job shall run the published cells per release, and the clock-mismatch case shall make the harness refuse to run.

## Acceptance from the design

- The classes, loads and sample rule are in `contract.yaml` section `harness`; the foreign-agent class is added by 42.6 and counted in the 4,186 total.
- OKR-6 is read from the measured P99 only, graded by the worst class (OD-2 A); a declared bound is a design number (spine AD-13).
- The 4,186-stop total is a planning figure; the run needs the machine quiet for its whole duration and is a scheduled run by a person, not part of the hermetic tier.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-8` (golden sets first)
- Must not change: the frozen `stop-bound-v1` scenarios and the sequence of 42.3; a slower result is published as it is and never edited to pass.
- Must not change: the Host's behaviour under no stop.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-06a, E42-REQ-06b, E42-REQ-06c | One class at L1 | The sink log and the door timestamps give a latency | Harness run |
| E42-REQ-06d, E42-REQ-06f | Every class and load | n at or above 299 per cell with P99, maximum, bound, leaks | Harness run |
| E42-REQ-06e | A runner that keeps emitting after the verdict | A leak; the run fails naming the class | Planted red |
| E42-REQ-06e | The stop verdict returned before the last effect | Leak | Planted red |
| E42-REQ-06h | The primitives alone | A recorded verdict on 100 ms | Spike run |
| E42-REQ-06k | A sink on a different clock | The harness refuses | Planted red |
| E42-REQ-06c | The container stop step skipped | Latency above the bound is published | Planted red |

Verify: On the quiet reference machine run the harness once over every cell and read the page (n, P99, maximum, bound, leaks, runner class, the SQ-1 verdict); then run each planted red and see the named failure.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#8-seam-s3-the-stop-latency-harness
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (harness)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13, SQ-1)

## Notes

- Waits on OD-2 and OD-4 (open): the runner class, the grading rule and what counts as an effect are the operator's.
- Zero-failure arithmetic: $0.99^{299} = 0.0495$, so 299 stops all within the bound support "P99 at or under it" at 95% confidence (my arithmetic). A smaller n supports nothing about P99.
- Existing latency evidence is not an answer to this: `crates/maos-kernel-core/tests/nfr_rel_9_revoke_latency.rs:23` budgets 5 s for an in-memory ring verify after 1,000 revocations and touches no in-flight work.
- WASM guests are separate runner processes (`crates/maos-wasm-host/src/adapter.rs:50-54`); fuel is not a wall-clock limit (`compile.rs:59`), so the WASM class measures a process kill.
