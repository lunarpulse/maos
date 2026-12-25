---
id: 6
type: story
title: "A cloud registry record's approval status becomes a stop signal after an operator-run probe"
parent: epic-40-export-and-registry
covers: [E40-REQ-07]
okrs: ["OKR-3"]
invariants: ["INV-2", "INV-5"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-domain/src/outbound.rs, crates/maos-bin/src/outbound_io.rs, docs/controls/failure-modes.toml]
after: [5]
refined: false
hitl: true
risk: medium
---

# A cloud registry record's approval status becomes a stop signal after an operator-run probe

## Description

Droppable. Part 1 (operator): run `scripts/probe-aws-registry.sh`, which creates one throw-away record in the operator's account, reads it, deprecates it, reads it, deletes it and writes the raw responses to a directory; the operator commits the output as a new version of the fixture. Part 2 (after part 1): add the `aws_record` source: a SigV4 `GetRegistryRecord` read of each bound record with a role limited to that action, through the policed outbound factory and a declared endpoint class, mapping `deprecated`, `rejected` or a deleted record to `hold_and_stop`.

## Requirements

- **E40-REQ-07a — Probe first:** No adapter test shall be written before the probe's output is committed as a fixture.
- **E40-REQ-07b — Least privilege:** The adapter shall issue only `GetRegistryRecord` for bound record ids; a request for any write action shall be a compile-time absence and a test.
- **E40-REQ-07c — Unknown status:** A status string the fixture does not list shall be refused `registry_cloud_response_invalid`; it shall never read as not stopped.
- **E40-REQ-07d — Outbound:** The call shall go through the policed factory and refuse when the endpoint class is undeclared.
- **E40-REQ-07e — SigV4:** The request signing shall be built over `ring` and `sha2` and shall pass AWS's published SigV4 test vectors (the link and read date are recorded in the plan); a crate is not added without the operator.

## Acceptance from the design

- The claim row 40-r.g is written: AWS's own quarantine does not reach an operator-made record; the mapping is MAOS's.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-5`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-07c | A response with an unknown status | `registry_cloud_response_invalid`; no effect | Fixture test |
| E40-REQ-07b | The set of request actions the adapter can build | Only `GetRegistryRecord` | Unit test |
| E40-REQ-07d | An undeclared endpoint class | Refused before any byte | Loopback stub |
| Planted red | Treat an unknown status as not stopped | The unknown-status case fails | Planted red |

Verify: After the probe fixture is committed, run the adapter tests (pass). Apply the planted edit (unknown status read as not stopped); the unknown-status case fails; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#9-seam-s5-a-stop-from-outside-who-may-send-it-and-what-the-cloud-costs
- external — https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/registry-quarantining-records.html (read 2026-12-25)
- external — https://aws.amazon.com/bedrock/agentcore/pricing/ (read 2026-12-25)

## Notes

- Droppable: dropping it leaves OKR-3 Good and the MAOS-feed quarantine intact and the claim row says no cloud registry is supported. Holds for OD-1 (which registry) and OD-6 (what the Host discloses). The probe needs the operator's AWS account and its cost is on that page's pricing; the operator runs it, not an agent. The AWS facts in the contract are documents, not responses, until the probe.
