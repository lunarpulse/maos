---
id: 6
type: story
title: "Air-gap build repair"
parent: epic-29-residual-closure
covers: ["R6"]
after: []
refined: true
hitl: false
risk: high
---

# Air-gap build repair

## Description

Restore the host's no-network builds without turning off local security checks. Keep compile-only evidence separate from evidence that the enterprise posture works without an outbound route.

## Acceptance criteria

1. **Reproducible regression boundary (R6).** Given the integration failure, when the builder checks the documented profiles across the historical interval, then the record identifies the first failing air-gap revision and its passing parent, commands, diagnostics and per-profile outcomes. An unavailable build input is not a failing revision.
2. **Supported builds (R6).** Given the candidate, when the five profiles in the plan are checked independently, then all compile. Both no-network controls still refuse `run` with `BuildShapeUnsupported`, exit 2, and no fabricated audit row. The default build retains byte-identical observable behavior on the same deterministic inputs.
3. **Offline safeguards (R6).** Given valid and invalid local operator credentials or installer files, when an exposed local operation requires authorization, then it uses installed trust, preserves the established audit outcome, and refuses before mutation on invalid input. An offline purge must account for retained Worker data and must not delete a busy or unverified workspace or silently claim it was removed.
4. **Bootable enterprise posture (R6).** Given each documented bootable posture profile, when its hermetic 23.6 tests run, then valid local identity emits the expected audit record and invalid identity cannot mint one; the adapter-removal and default control assertions execute in their respective shapes. Zero executed tests is not evidence.
5. **Standing verification (R6).** Given the verification set landed by 29.4, when a reviewer runs the appended air-gap row, then it actually checks the no-network binary and exercises the separate network-enabled posture witnesses. Omitting the control or substituting a zero-test profile fails the inventory check.

## Boundaries

No new supported runtime, network adapter, dependency, feature or gate. A compile control cannot certify isolation; the shipped default binary in a host-enforced namespace remains the deployment model. Preserve existing default authorization, audit, purge and budget semantics. No provider calls, hosted proof or kernel changes.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure.md`, R6 (initiative R7).
- runbook — `docs/runbooks/ag-1-air-gap-deployment.md`, Deployment model and Enterprise posture in the enclave.
- posture — `docs/runbooks/ent-1-enterprise-daemon-posture.md`, bootable build requirement.
- precedent — `_bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/tickets/story-enterprise-posture-in-air-gap-plan.md`, profile tests and verification evidence.
- standing verification — `docs/testing/proof-contract.md`, with the 29.4 verification-set addition.

## Notes

- Decision (operator, 2026-12-10): independent start; append the proof row only after 29.4 lands. Full review: a green compile can hide a removed authorization or audit path. Independently trace each changed feature boundary to its production caller and re-execute the negative witnesses.
