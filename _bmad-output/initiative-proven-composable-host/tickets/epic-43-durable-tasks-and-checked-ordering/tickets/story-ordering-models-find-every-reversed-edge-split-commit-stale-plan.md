---
title: 'pch/43.1 Ordering models find every reversed edge, split commit, stale attempt and double terminal'
type: feature
ticket: 1
created: '2026-12-25'
status: in-review
baseline_revision: '9abd128b'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-ordering-models-find-every-reversed-edge-split-commit-stale.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - docs/formal/README.md
  - docs/adr/ADR-090-ordering-model-and-trace-check-prove-safety-in-a-finite-space.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R2 (epic); INV-1, INV-8; AD-9, AD-10; operator ruling OD-4 A (2026-12-24).

**Problem:** The order of a directed task's writes (store commit, acceptance row, marker, queue, attempt, dispatch marker, assignment row, delivery, terminal commit, terminal row) is held in prose. Nothing checks it, and nothing would notice a reversed edge, a split commit, a stale attempt that finishes a task or a second terminal outcome.

**Approach:** A finite TLA+ model with one operator per action, checked by TLC offline from pinned tools, with fifteen planted faults that must each be caught; a trace gate, `cargo xtask check-trace`, that checks the event order of real runs against the precedence table of the model; one ADR that states what is and is not proved.

## Boundaries & Constraints

**Always:** Safety only, under atomic durable commits and a single store writer. The tools are development and CI tools: pinned by digest, outside the repository, run offline, never linked into or bundled with a shipped binary. A fault the model exposes goes to the architect before 43.2. Each later story that adds a write adds its row to `docs/formal/transition-map.md` and its trace emitter in the same story.

**Never:** Change production code (Host, store, log), `crates/maos-eval/fixtures/task-crash-v1` or `xtask/frozen-fixtures.toml`. Add a `maos-kernel-core` line. Pin a release whose assets can be replaced.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| V1 | Correct model | `run.sh check`, both configurations | every invariant holds; state counts reported | a violation fails the run |
| V2 | Fifteen mutants | `run.sh mutants` over `mutants.tsv` | each names its invariant; trace length recorded | a mutant that passes, or breaks another invariant, fails |
| V3 | Independence | `run.sh reach` | delivery done with the checkpoint behind is reachable | unreachable fails |
| V4 | Trace check | `check-trace` over good and reversed traces | good passes; each of 14 reversed edges fails naming the edge and sequence number | unknown event, missing id, non-increasing sequence refused |
| V5 | Map | `run.sh map`; unit test | actions, code sites and event names are one set, no event twice | a deleted row fails |
| V6 | Pin | jar or JRE of another digest | refused before any run | fetch fails closed |
| V7 | ADR | text test | the six exclusions are listed | a deleted one fails |

</frozen-after-approval>

## Code Map

New: `docs/formal/` (`TaskOrdering.tla`, three configs, `mutants.tsv`, `run.sh`, `fetch-tools.sh`, `tools.lock`, `transition-map.md`, `README.md`, `traces/`), `xtask/src/check_trace.rs`, `docs/adr/ADR-090-...`. Edited: `xtask/src/main.rs` (`CheckTrace`), `xtask/src/prepush.rs`, `xtask/gate-registry.toml`, `xtask/release-ready-required.toml`, `.github/workflows/discipline.yml` (step `check-trace`, job `formal-model-check`), `docs/adr/index.md`, the contract `model.candidate` line and the story text (tool pin).

## Tasks & Acceptance

- [x] Pin TLC v1.7.4 (`936a2620...`, MIT) and Temurin 25.0.5.1+2 (`2edef9e4...`, GPLv2 with Classpath Exception) in `tools.lock`; fetch fails closed; CI caches by the lock's digest. v1.8.0 was dropped: its assets were re-uploaded after the contract recorded a digest.
- [x] Model: 23 actions, fourteen invariants by name, fifteen mutants as switches, two plants for the runner's own controls.
- [x] Bounds split into `intake` and `recovery` (the contract's single product did not finish in 27 minutes); recorded in the ADR with what the split leaves unproven.
- [x] Runner: `check`, `mutants`, `reach`, `map`, `selftest`, `all`; digest check on every run; at most 8 workers under `nice -n 19`.
- [x] `check-trace`: event table, 14 precedence rows, once-only, after-terminal, second-terminal, stale-attempt and attempt-owner rules; unit tests with a reversed trace per row.
- [x] Registration: main, prepush, registry, required list, workflow step and job.
- [ ] Cargo session (builder of the task store): `cargo test -p xtask check_trace`; `check-trace` over `traces/good.jsonl` (pass) and `traces/reversed.jsonl` (fail, `assignment-row-before-delivery`); `check-ship-gate-completeness`; `check-fixture-frozen`; fmt and clippy of xtask.
- [ ] Architect: review ADR-090 number and the split bounds; confirm no flaw the model exposes needs a contract change before 43.2.

## Implementation Notes

The model found no flaw in the design at the stated bounds. Some invariants stretch their names (see the ADR): the assertion gate and the re-run class check live in `recovery_classifies_every_task_without_runner`. No mutant reaches `no_delivery_after_terminal` first; a runner plant shows the invariant can fail.

## Plan Change Log

- 2026-12-25: TLC v1.8.0 replaced by v1.7.4 (Main): the v1.8.0 assets were re-uploaded on 2026-12-24 after the contract recorded their digest. Model state counts are identical under both jars.

## Verification

`docs/formal/fetch-tools.sh` once, then `docs/formal/run.sh all` (no network; CI runs it under `unshare -n`). Results of the last run are in `docs/formal/README.md` and the ADR.
