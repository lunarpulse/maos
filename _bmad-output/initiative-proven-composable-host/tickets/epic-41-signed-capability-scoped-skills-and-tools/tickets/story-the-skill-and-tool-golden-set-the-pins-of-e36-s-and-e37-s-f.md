---
id: 0
type: story
title: "The skill-and-tool golden set, the pins of E36's and E37's fixtures and the OKR-4 claim text are frozen before any code"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-01]
okrs: [OKR-4]
invariants: [INV-4, INV-8, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-eval/fixtures, tools/verify-evidence/verify.py, xtask/src/check_fixture_frozen.rs, xtask/src/check_corpus.rs]
after: ["37.0"]
refined: false
hitl: true
risk: high
---

# The skill-and-tool golden set, the pins of E36's and E37's fixtures and the OKR-4 claim text are frozen before any code

## Description

Commits the versioned fixture `crates/maos-eval/fixtures/skill-admission-v1/` and its expected verdicts, the pins of `evidence-core-v1` and `evidence-anchor-v1`, and the claim text, in one preparatory commit before any E41 code. Every later slice grades against this set, as E37's slices grade against `evidence-anchor-v1`. The set holds no network exchange: descriptor cases run against a loopback server the harness owns.

## Requirements

- **E41-REQ-01a — Manifest vectors:** The set shall hold a valid skill manifest, a valid tool-server manifest and one invalid file for each refusal of contract `manifest` (unknown field, duplicate key, 33 capabilities, a selector that looks like a wildcard, a path with `..`, a bad semver, a `kind` that disagrees with the pin), each with its expected code.
- **E41-REQ-01b — Signature vectors:** The set shall hold Ed25519 signature vectors made by a generator independent of `maos-audit` and checked with the standalone verifier, with the domain separation tested both ways: a segment-manifest, index, note and receipt signature never verifies as a skill manifest and a skill manifest signature never verifies as any of them.
- **E41-REQ-01c — Admission scenarios:** The set shall hold at least thirty admission cases with the expected code of each: unsigned, unanchored, wrong key, tampered file, extra file, a symlink swapped after hashing, version reuse, downgrade, expired, revoked, a broad capability without acceptance, an authored skill with and without the operator's key, the update sequence.
- **E41-REQ-01d — Descriptor cases:** The set shall hold a renamed tool, a changed schema, a listing whose raw schemas carry `$schema`, `format`, `default`, `anyOf` and nested descriptions but project to the declared ones (admitted, not suspended), an extra tool, a listing that never ends, one that times out and one of nine pages, each with the expected state and the number of requests that reach the loopback server.
- **E41-REQ-01e — Runtime refusals:** The set shall hold the mediated-tool cases (a schedule entry outside the skill included), the WASM-guest cases (recall and skill authoring), the swap cases (a successor listing an unadmitted skill; an unchanged successor of a narrowed Spirit) and the ledger-tamper case of contracts `narrowing`, `wasm_guest` and `admission_ledger`, each expecting zero requests at the loopback server where a call is made and a named code. It shall hold no case about the WASM tool-call import: 41.5 defines its mapping.
- **E41-REQ-01f — Inventory and upgrade:** The set shall hold the inventory cases (a ninth server variant, a configured server with no manifest, an empty denominator per class, a set signed on this Host printed as two figures) and the upgrade cases (an unsigned skill in use today).
- **E41-REQ-01g — Pins and claim text:** The set shall pin `evidence-core-v1` and `evidence-anchor-v1` by tree digest, and shall hold the claim text of contract `claims_and_boundaries`; a claim text that says Excellent shall fail the gate.
- **E41-REQ-01h — Frozen:** `xtask check-fixture-frozen` shall cover the new directory through a row in `xtask/frozen-fixtures.toml`, weakening no existing row: a changed digest without a new version, or a fixture committed after the first E41 code commit, shall fail.

## Acceptance from the design

- The case list is selected for the decided answers to OD-1 to OD-7 and needs OD-11 answered before it is frozen; a different answer changes the set by a new version directory and an explicit regrade, not by an edit.
- `tools/verify-evidence/verify.py:239-254` (`ed25519_verify`) verifies and does not sign. The vectors come from an independent generator kept with the fixture, and that routine is the second implementation that checks them.
- `xtask check-corpus` checks JSONL files and reads no case verdicts: this story writes its own runner.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-8` (golden sets first), `INV-10` (compatibility)
- Must not change: any byte of `evidence-core-v1` or `evidence-anchor-v1`; E37's own gate.
- Writes only the fixture, the gate and the pins; no product code.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-01a to E41-REQ-01f | The runner over the manifest of cases | Every case id printed with its digest; each has an expected file | A runner this story writes |
| E41-REQ-01b | The signature vectors | The second implementation agrees on every verdict | Cross-check test |
| E41-REQ-01g | The pins | The gate passes on today's tree and fails by name on one byte of either earlier fixture | `cargo xtask check-fixture-frozen` |
| E41-REQ-01h | An empty fixture, a one-byte edit, a late commit, a case with no expected file, a wrong pin, a disagreeing vector, a claim saying Excellent | Each fails by name | Planted case |
| Planted reds | The unsigned case marked admitted; the domain-separation vector with the prefix removed; a ninth-variant case expecting 100% | Each fails a named case | Planted red |

Verify: Run the runner (every case id printed), apply each planted edit in turn (each fails by name), revert, and run `cargo xtask check-fixture-frozen` (passes).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/epic-41-signed-capability-scoped-skills-and-tools.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#12-threats-covered-and-not-covered
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml (codes, controls, claims_and_boundaries)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)

## Notes

- Code anchors (main `6c84279b`): `crates/maos-eval/fixtures/*-corpus-v0` is the fixture convention (spine, live conventions); `xtask/src/check_fixture_frozen.rs` and `check_corpus.rs` are the gates.
- 37.0 is done: the E37 fixture it pins exists, and `evidence-anchor-v1` already pins the E36 tree.
