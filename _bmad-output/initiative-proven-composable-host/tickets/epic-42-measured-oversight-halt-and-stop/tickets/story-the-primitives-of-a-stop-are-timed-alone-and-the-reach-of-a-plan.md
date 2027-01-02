---
title: 'The primitives of a stop are timed alone and the reach of a call scope is probed'
type: feature
ticket: '2'
created: '2027-01-02'
status: in-progress
baseline_revision: 'e4a9ab64acdb2a319d490add5c8927669363fa48'
route: full
route_source: auto
risk: medium
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/tickets/story-the-primitives-of-a-stop-are-timed-alone-and-the-reach-of-a.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E42-REQ-02a, 02b, 02c, 02d, 02e, 02f, 02g; OKR-6; INV-5, INV-9

**Problem:** The stop budgets are planning constants (sum 835 ms), and nobody has shown whether a call scope can reach the kernel's provider call without a kernel edit.

**Approach:** Time each stop primitive alone on a hosted CI runner, commit the raw samples and a page with the verdicts, and try the probe on a scratch branch that is never merged.

## Boundaries & Constraints

**Always:** INV-5 (closed on undecidable): a run that cannot establish a runner fact, reaches under 299 samples or sees two different clocks fails and publishes no verdict. INV-9: no edit under `crates/maos-kernel-core/src`.

**Never:** No production code path changes. No bound is declared (E42-REQ-02e). No measurement on the workstation counts. The probe code does not ship.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| E42-REQ-02a | Spike run | Seven primitives | At least 299 raw samples each | A primitive the runner cannot run fails the run |
| E42-REQ-02b, 02c | Report | The raw samples | n, median, P99, max per primitive; runner class, kernel, runtime version, cgroup and pidfd facts; the sum of the P99s and a stated 100 ms verdict | Fewer than 299 samples: no page |
| E42-REQ-02f | Wrong clock | A sink that stamps on another clock | The harness refuses the run | Planted red |
| E42-REQ-02e | Kernel edit | A probe patch that touches `crates/maos-kernel-core/src` | The report names the file and fails | Planted red |
| E42-REQ-02g | Runner first | Runner without delegated cgroup, container kill or pidfd | No timing; the options go to the operator | Non-zero exit |

</frozen-after-approval>

## Code Map

- `crates/maos-domain/src/ports/mcp.rs:480-560` -- `CallScope`, `register_socket`, `cancel`.
- `crates/maos-kernel-core/src/capability/mod.rs:450,611` -- `recheck`, `revoke_all_for_pid`.
- `crates/maos-bin/src/quarantine.rs` -- `QuarantineGate::quarantine`, the fsync pair of a hold write.
- `crates/maos-kernel-core/src/security/sandbox/mod.rs:214,284` -- `cgroup.kill` and the group kill; both crate-private, so the harness issues the same system calls.
- `crates/maos-kernel-core/src/inference/mod.rs:485-496` -- the synchronous provider call and its recheck (the probe's target).
- `crates/maos-bin/src/provider_catalog.rs:160-170` -- providers take the policed port from `maos-bin`.

## Tasks & Acceptance

**Execution:**
- [ ] `crates/maos-bin/tests/stop_primitives_42_2.rs` -- `#[ignore]`d harness: runner facts first, then token refusal, socket cancel, group kill, cgroup kill, container kill, pidfd signal, hold fsync pair; raw JSONL with a clock id on every timestamp -- it needs `maos-bin` and `maos-kernel-core`, and `maos-bench` cannot depend on `maos-bin` (cycle).
- [ ] `scripts/e42-spike-report.py` -- build the table and verdicts from the raw samples; refuse n below 299, mixed clocks, and a probe patch that touches the kernel.
- [ ] `.github/workflows/e42-spike.yml` -- `ubuntu-24.04`, delegated systemd scope, dispatch and push on `pch/42.2-*`; uploads the raw samples.
- [ ] `docs/testing/e42-spike.md`, `docs/testing/e42-spike-samples.jsonl` -- the committed page and samples of one run.
- [ ] `docs/testing/e42-spike-probe.patch` -- the probe as tried on a scratch branch (inference-port decorator, thread-local scope, scoped wrapper of the policed port), with its yes or no and the files touched.

**Acceptance Criteria:**
- E42-REQ-02d: WHEN the probe is done, the page shall state yes or no and list every file the patch touches.
- E42-REQ-02g: WHEN the page is written, it shall state whether about 10,000 stops split over matrix jobs fit the job time limit, with the per-stop time it assumes marked as an estimate.

## Implementation Notes

## Plan Change Log

## Review Triage Log

## Design Notes

Runner class: `ubuntu-24.04` (x86_64, the release's Linux target). Each primitive is timed from the call to the observed effect (peer EOF, process gone, container exited, renamed file durable), not to the call's return. The sum of P99s is an upper estimate for a sequential stop, not a measured stop.

## Verification

**Commands:**
- `cargo test -p maos-bin --test stop_primitives_42_2 -- --ignored` (local smoke with a low sample count; numbers discarded) -- expected: samples written
- `python3 scripts/e42-spike-report.py --check docs/testing/e42-spike-samples.jsonl` -- expected: pass; each planted red fails by name
- `cargo test -p xtask` -- expected: pass (workflow policy)
