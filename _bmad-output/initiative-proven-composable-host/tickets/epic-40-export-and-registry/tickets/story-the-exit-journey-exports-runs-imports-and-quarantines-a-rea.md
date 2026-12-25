---
id: 8
type: story
title: "The exit journey exports, runs, imports and quarantines a real run, then grades OKR-3"
parent: epic-40-export-and-registry
covers: [E40-REQ-09]
okrs: ["OKR-3"]
invariants: ["INV-6", "INV-9"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-journey-test, RELEASE-HOLDS.md, xtask/kernel-core-baseline.toml]
after: [3, 4, 5, 7, "39.9", "epic-42-measured-oversight-halt-and-stop"]
refined: false
hitl: true
risk: medium
---

# The exit journey exports, runs, imports and quarantines a real run, then grades OKR-3

## Description

Add one journey on one hermetic Host: export the exemplar Spirit and verify the layout with the standalone verifier; run the image under a plain OCI runtime and call it from an outside A2A client; re-import it on a Host that pins the publisher and on one that does not; quarantine the real Docker Agent case through a publisher-signed yank and show zero arrivals afterwards in the verified bundle; print the stop-source status; then run the OKR-3 grading on the three real cases of E38 and E39 with the named judges, and commit the record. Write the claim rows 40-r.a to 40-r.j into `RELEASE-HOLDS.md`.

## Requirements

- **E40-REQ-09a — Journey:** The journey shall pass in the default feature shape and shall compile and run the offline export and verify commands in the air-gap shape.
- **E40-REQ-09b — Kernel:** No E40 commit shall touch `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml` (path-scoped, as E41's 41.8).
- **E40-REQ-09c — Claims:** The claim rows shall state the ten limits of the contract, each with its witness or its boundary, and the effective stop policy shall be printed beside the word quarantine.
- **E40-REQ-09d — Grade:** The OKR-3 record shall be committed with its denominators; a band not supported by the record shall be worded as the band the record supports.
- **E40-REQ-09e — Second runtime:** A run on a real second runtime (OD-4) shall be recorded only if the operator approved and ran it, with the runtime named in the claim; otherwise the claim says the exit is hermetic.

## Acceptance from the design

- The journey's attached output shows each refusal as a catalogued code and each effect as a row in the log.

## Invariants & Boundaries

- Binding invariants: `INV-6`, `INV-9`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-09a | The journey | Passes; the verifier exits 0 on the export and on the run's bundle | Hermetic journey tier |
| E40-REQ-09b | The path check over the epic's commits | Empty | Path check |
| E40-REQ-09d | The committed record | Band, cases, items and roles printed; no band over zero cases | Kit output |
| Planted red | Skip the quarantine step; word Good with a role missing | The zero-arrivals check and the kit's role check fail | Planted red |

Verify: Run the journey (pass); run the path check (empty); run the kit over the committed record (the band line prints). Apply the planted edits; each is caught; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#11-the-kernel-ledger-ad-1
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-7, AD-13)

## Notes

- Waits on E42's stop-sequence slice for the stop leg to go through the shared sequence; until then it goes through 38.9's hook and the claim says so. The grading run needs the named user and the LLM judge's approved run (OD-3); the operator and the user fill their forms before the verdict is shown. The band text is the operator's to ratify (PRD OQ-4); this story prints the reading and does not assert a band the record does not support.
