---
id: 0
type: story
title: "The reach golden set, the case version real-case-v2 and the pin of E38's corpus are frozen before any code"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-01]
okrs: [OKR-3]
invariants: [INV-8, INV-4, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, crates/maos-eval/fixtures/evidence-core-v1, tools/verify-evidence/verify.py]
after: ['35.1']
refined: false
hitl: true
risk: high
---

# The reach golden set, the case version real-case-v2 and the pin of E38's corpus are frozen before any code

## Description

Freezes, before any E39 code exists, the cases every later slice is red against: what an outside caller is told for every stored state, halt value and reason; who can and cannot answer a halt; what a card check must accept and refuse; the MCP wire; the retry cases; the foreign-runner cases; and the three runs of the OKR-3 case. A person can break one byte of one expected file, or one expected word, and watch the gate fail by name. The set is written by someone who builds none of the code under test, and its card cases are also read by a verifier written for the purpose.

## Requirements

- **E39-REQ-01a — Sets before code:** WHEN story 39.0 closes, the repository shall hold `crates/maos-eval/fixtures/reach-v1/` and `crates/maos-eval/fixtures/real-case-v2/`, each with a `maos.golden-fixture.v1` manifest, inputs, one expected file per case and a generator, committed before any commit that implements stories 39.1 to 39.8.
- **E39-REQ-01b — Register and freeze:** The story shall add a `frozen` row for each fixture to `xtask/frozen-fixtures.toml` with its tree digest and an `[[epic_order]]` rule for the E39 subject pattern and implementation paths (`crates/maos-reach`, `crates/maos-mcp-server`, `tools/verify-agent-card`, `tools/verify-reach`), using the existing `cargo xtask check-fixture-frozen`.
- **E39-REQ-01c — Cases the design names:** The sets shall hold every case of `contract.yaml` `fixture.case_groups`, selected for the recommended answers to the open decisions; a ruling that differs re-selects the cases before the freeze.
- **E39-REQ-01d — The hard cases:** The word table shall include a stored `halted` task with an unknown halt, a `running` task whose Spirit has a pending halt, a `completed` task whose terminal row is not yet logged, and each of the 21 reasons; the halt-answer cases shall include a tool named `resolve_halt`, the operator assertion header at each face and a same-name caller on the other face; the card cases shall include a card signed over its stripped form and a same-epoch card with different bytes.
- **E39-REQ-01e — Independent author:** The generator shall be written by someone who builds none of 39.2 to 39.7, shall not import or share source with the Host, and the story shall record author and method before the freeze.
- **E39-REQ-01f — Second implementation:** The card cases shall agree with `tools/verify-agent-card` (written in this story's window by a second author and finished by 39.3) and, once OD-7 is ruled A, the wire cases shall parse in the outside SDKs; a case on which two implementations disagree shall fail the freeze.
- **E39-REQ-01g — E38 pin:** The manifest shall record the tree digest of E38's frozen `real-case-v1`; E38's files shall not be edited.
- **E39-REQ-01h — Record:** The story shall record the sha256 of each outside page read (A2A v1.0.1 text, MCP 2026-07-28 transport, authorization and discover pages, Tasks extension v0.2.3) and the answers to: the MCP reserved error range, the `_meta` key rules, the `server/discover` schema.

## Acceptance from the design

- The case list follows `contract.yaml` `fixture.case_groups`; the word cases are generated from `vocabulary` rows, not typed twice.
- `real-case-v2` carries C1, C2 and C3 with expected words per step, the answer hash, the dispatch-row count per task and the served rows per (task, face, word).
- A correction after the freeze is a new version directory and an explicit regrade.

## Invariants & Boundaries

- Binding invariants: `INV-8` (golden sets first), `INV-4` (a third party can check), `INV-11` (no payloads in rows: the marker cases).
- Must not change: any byte under `real-case-v1` or `evidence-core-v1` or their register rows.
- Must not change: Host behaviour. This story adds fixture directories, register rows and a generator, and no production code path.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E39-REQ-01a, E39-REQ-01c, E39-REQ-01d | Inspect both fixture directories and manifests | One expected file per manifest case; every `case_groups` group present; the hard cases present | Runner prints every case id and the digest of `real-case-v1` |
| E39-REQ-01b | Edit one byte of any input or expected file; commit a fixture change after the freeze | `cargo xtask check-fixture-frozen` fails and names the file or commit | Planted red |
| E39-REQ-01d | Change the expected word of `halted` with an unknown halt to `INPUT_REQUIRED` | The freeze check or the second-implementation check fails on that case | Planted red |
| E39-REQ-01e, E39-REQ-01f | Make a card case disagree with `tools/verify-agent-card` | The freeze check fails on that case | Planted red |
| E39-REQ-01g | Change the recorded `real-case-v1` pin; edit one byte of an E38 file | The gate fails by name | Planted red |
| E39-REQ-01h | Read the record | Page digests and the three answers | Review |

Verify: From a clean checkout run `cargo xtask check-fixture-frozen` (passes), then edit one byte of one `reach-v1` file and one E38 file in turn (each fails and names the file), revert, and read the runner's case list against `contract.yaml`.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/epic-39-reachable-from-other-substrates.md, sections Done when, Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#13-the-okr-3-case-and-its-evidence
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (fixture, case)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)
- spec — https://a2a-protocol.org/latest/specification/ (read 2026-12-25)
- spec — https://modelcontextprotocol.io/specification/2026-07-28.md (read 2026-12-25)

## Notes

- Open decisions this story's case list depends on: OD-1, OD-2, OD-3, OD-5, OD-6, OD-7, OD-8, OD-9, OD-11. None is ruled. The recommended answers are built into the set; the operator's ruling is recorded here before the freeze.
- This story starts after E38's corpus is frozen (E38's entry condition). It does not choose the agent; the task of this design records the operator's choice of Docker Agent v1.174.0 (Apache-2.0, released 2026-12-23).
- Code anchors: the gate is `xtask/src/check_fixture_frozen.rs` and the register `xtask/frozen-fixtures.toml` (E36's `evidence-core-v1` row and `[[epic_order]]` rule are the model). E37's 37.0 is the model for the independent generator and the second implementation.
