---
id: 0
type: story
title: "The card and MCP wire golden set and the pins are frozen before any code"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-01]
okrs: [OKR-3]
invariants: [INV-8, INV-4, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, crates/maos-eval/fixtures/evidence-core-v1, crates/maos-a2a-http/tests/wire_and_cards.rs]
after: ['35.1']
refined: false
hitl: true
risk: high
---

# The card and MCP wire golden set and the pins are frozen before any code

## Description

Commit, in one preparatory commit, the versioned fixture `crates/maos-eval/fixtures/reach-v1/` holding only cases that depend on neither unbuilt E38 or E43 behaviour nor an open operator decision other than OD-1: the card verification cases (pinned, unpinned, retired, a retiring key that must not raise the floor, dual-signed, tampered, duplicate members, `jku`, `jwk`, `x5c`, `crit`, an unprotected header, five signatures, a card signed over the specification's rule and over the SDK's rule, an empty extensions array, a rolled-back epoch, the same epoch with different bytes, a card without the epoch whose digest changed, an `ETag` change alone), the MCP wire cases (discover, `tools/list`, `maos.run_task` with and without the Tasks extension, without or with a short key, a bad `Origin`, a mismatched protocol header or `Mcp-Name`, an unknown method, the task methods' error shapes, empty `inputRequests` without elicitation) and the authority and structure cases. Each case has an expected file; the generator is written by someone who builds none of 39.2 to 39.7 and its card cases are also read by a standard-library verifier. Register the frozen row and its `[[epic_order]]` rule in `xtask/frozen-fixtures.toml` with the existing gate. Re-read both specifications at the pinned commits (A2A v1.0.1 `3303592588e3`, MCP 2026-07-28 `5f5440bb26a6`, ext-tasks v0.2.3 `cc9aaac1047a`), record each file's sha256 and answer: the SDK's treatment of a card with `securitySchemes` and no `securityRequirements`; whether `attributes` of a verified principal keeps the `scope` claim. The words, issue, case and halt fixtures are NOT frozen here: 39.1, 39.4 and 39.8 each commit theirs first.

## Requirements

- **E39-REQ-01a — Set before code:** WHEN story 39.0 closes, the repository shall hold `crates/maos-eval/fixtures/reach-v1/` with a `maos.golden-fixture.v1` manifest, inputs, one expected file per case and a generator, committed before any commit that implements stories 39.1 to 39.9.
- **E39-REQ-01b — Independent of the unbuilt:** The set shall contain only cases that depend on neither unbuilt E38 or E43 behaviour nor an undecided operator decision; the words, issue, case and halt fixtures are committed first by 39.1, 39.4, 39.8 and 39.9.
- **E39-REQ-01c — Pins by commit:** The manifest shall name the A2A tag v1.0.1 (3303592588e3), the MCP core tag 2026-07-28 (5f5440bb26a6) and the Tasks extension tag v0.2.3 (cc9aaac1047a) and the sha256 of every file read; a pin that names `latest` shall fail.
- **E39-REQ-01d — Register and freeze:** The story shall add a `frozen` row and an `[[epic_order]]` rule to `xtask/frozen-fixtures.toml` using the existing `cargo xtask check-fixture-frozen`.
- **E39-REQ-01e — The cases:** Card verification (both canonical rules, a retiring key, the epoch cases), the MCP wire and the authority and structure cases of `contract.yaml` `fixture.stage_1_story_39_0`.
- **E39-REQ-01f — Independent author, second implementations:** The generator shall be written by someone who builds none of 39.2 to 39.7; the card cases shall agree with `tools/verify-agent-card` and the a2a-sdk verifier.
- **E39-REQ-01g — Record:** The story shall record whether the SDK's client accepts a card with `securitySchemes` and no `securityRequirements`, and whether a verified principal's `attributes` keeps the `scope` claim.

## Acceptance from the design

- The pins name commits; the manifest records every file digest.
- A case that cites a clause absent at the pinned commit (for example A2A section 7.6.4) fails the freeze.
- The card cases include a card signed over the specification's rule and one signed over the SDK's rule, and the specification's own worked example (`specification.md:2030-2056` at the tag).

## Invariants & Boundaries

- Binding invariants: `INV-8`, `INV-4`, `INV-10`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

The runner prints every case id of the manifest and the pinned commits; `cargo xtask check-fixture-frozen` passes on the clean tree and fails by name on each planted case: an empty fixture; one byte edited in any input or expected file; a fixture committed after the first E39 code commit; a manifest case with no expected file; a pin that names `latest` instead of a commit; a card case whose expected verdict disagrees with the standard-library verifier or with the SDK; a case that cites a clause absent at the pinned commit (for example A2A section 7.6.4). The record holds every file digest and the answers to the two questions.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#7-seam-c1-signed-agent-card-verification-enforced
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (fixture, specs)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/docs/specification.md (tag v1.0.1, read 2026-12-25)
- spec — https://github.com/modelcontextprotocol/modelcontextprotocol/tree/5f5440bb26a62e2cf3440b92da5a667efa03b267/docs/specification/2026-07-28 (tag 2026-07-28, read 2026-12-25)
- spec — https://github.com/modelcontextprotocol/ext-tasks/blob/cc9aaac1047a9440b07486e38f37060bbebeef4c/specification/2026-07-28/tasks.md (tag v0.2.3, read 2026-12-25)

## Notes

- Accepted by the operator, 2027-01-01, with these limits:
  - there is no record that the authors of the golden set took no part in the implementation (E39-REQ-01f);
  - the agreement of `a2a-sdk` with the card corpus was checked once and is no repeatable check; the SDK gate of 39.4 covers the Host's own card only;
  - `check.py` refuses a citation it knows to be wrong; it does not show that every cited clause exists;
  - the readers print what differs, not every case id with its pins.
- Decided by the operator, 2026-12-25: OD-1 A (the pins). A correction after the freeze is a new version directory and an explicit regrade. AD-12 is read as binding the set that grades OKR-3; E38's real-case-v1 is that set and E39's real-case-v2 is frozen before the run it grades (39.8), not before 39.0, because it names E38 and E43 behaviour that does not exist yet. This is a reading of the spine, not an amendment.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
