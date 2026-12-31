---
id: 14
type: story
title: "Every reader of the evidence applies the same rules"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-03, E37-REQ-07, E37-REQ-08, E37-REQ-09, E37-REQ-11]
after: [12]
okrs: [OKR-2]
invariants: [INV-4, INV-10, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-iac/src/adapter/transparency_log/export/inclusion.rs, tools/verify-evidence/verify.py, tools/verify-evidence/README.md, crates/maos-cli/src/subcommands.rs, crates/maos-audit/src/segment.rs, crates/maos-audit/src/sealed_export.rs, schemas/audit-bundle.schema.json, crates/maos-journey-test/tests/evidence_anchor_37.rs, tools/verify-evidence/tests/run_anchor.py]
refined: true
hitl: false
risk: high
---

# Every reader of the evidence applies the same rules

## Description

Closes retrospective findings F16 to F21, F26 and F27. The inclusion proof, both verifiers and the CLI apply one set of eligibility and algorithm rules, and read the v2 audit schemas.

## Requirements

- **E37-REQ-09a — Proof eligibility:** IF the bundle export eligibility check fails under the erasure lock, THEN the Host shall refuse the inclusion proof.
- **E37-REQ-08a — Secondary notes:** IF a secondary checkpoint note lacks a required algorithm, THEN `verify.py` shall refuse it.
- **E37-REQ-08b — Old manifests:** IF a v1 manifest lacks a required algorithm, THEN `verify.py` shall refuse it.
- **E37-REQ-03k — v2 segment:** WHEN `maosctl audit verify-bundle` reads a valid `maos.audit-segment.v2` manifest, it shall verify it.
- **E37-REQ-03l — v2 audit bundle:** WHEN a reader gets a valid `maos.audit-bundle.v2`, it shall verify the signatures list.
- **E37-REQ-03n — v2 refusal:** IF a v2 artifact is tampered, untrusted or lacks a required algorithm, THEN the reader shall refuse it.
- **E37-REQ-03m — v1 stays readable:** The readers shall keep verifying `maos.audit-bundle.v1` with unchanged verdicts.
- **E37-REQ-07a — Verifier README:** The verifier README shall describe the witness flags, the v2 trust file and the old-reader behaviour.
- **E37-REQ-07b — Fixture verdicts:** The fixture runner shall compare the witness verdict of every case that declares one.
- **E37-REQ-07c — Old reader:** The clean-room run shall show that the E36 verifier refuses a v2 trust file.
- **E37-REQ-11a (OKR-2) — Journey row:** WHEN the journey exports an inclusion proof, the journey shall check that it proves the requested row.
- **E37-REQ-11b (OKR-2) — Journey outage:** WHEN the witness is stopped, the journey shall check the refresh reason `witness_unreachable`.

## Invariants & Boundaries

- Binding invariants: `INV-4` (offline verification), `INV-10` (issued evidence stays verifiable), `INV-11` (no payloads in signed records).
- Must not change: `ABI_VERSION`, the two frozen fixtures, the independence of `verify.py` from the Rust sources, and no v2 writer (that is backlog work).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| 09a | Forget a row while its proof is being built; ask again after the erasure completes | First refused; then a proof of the scrubbed row | Automated test |
| 08a, 08b | Ed25519-only note by `--consistent-with`, `--witness-checkpoint`, bundled; Ed25519-only v1 manifest | Refused with `policy_downgrade` under a trust file that requires ML-DSA-44 | Fixture or verifier test |
| 03k, 03l, 03m | v2 segment manifest; v2 audit bundle; v1 bundle | Exit 0 for each valid file; v1 verdicts unchanged | CLI test |
| 03n | v2 bundle and segment manifest with an altered byte, an unpinned key, a stripped ML-DSA signature | Each refused with a named error | CLI test |
| 07a | Read the README | No sentence says witnessing is unavailable | Review |
| 07b, 07c | Run `run_anchor.py` | Every declared verdict compared; the E36 leg refuses v2 trust | CI |
| 11a, 11b | Run `evidence_anchor_37` | The journey asserts the row id and the outage reason | CI |

Verify: An Ed25519-only note or manifest is refused wherever ML-DSA-44 is required.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md
- retrospective — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail-retrospective.md (F16 to F21, F26, F27)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml

## Notes

- Decision (operator, 2026-12-31, F20): the `maos.audit-bundle.v2` reader is built in this story; writing stays deferred (OD-4b).
- Assumption: a new frozen case needs a new fixture version, as E37-REQ-01 rules; otherwise the case is a test beside the fixture.
- Decision (operator, 2026-12-31): story of the Epic 37 replan. Of its fixes, F17 and F18 are conditions of the v1.2.0 tag (narrowed by the operator on the same day from F16 to F19 and F21); they are fixed ahead of this story, with `tools/verify-evidence/tests/test_required_algorithms.py` as their test.
- Decision (operator, 2026-12-31): Requirements and Verification approved.
- Decision (Sofia, 2026-12-31): this story narrows `RELEASE-HOLDS.md` row 37.m for its findings; the last of 37.12 to 37.14 to close removes it.
