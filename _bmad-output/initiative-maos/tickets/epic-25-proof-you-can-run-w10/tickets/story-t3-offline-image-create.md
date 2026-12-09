---
id: 3
type: story
title: "T3 offline image create"
parent: epic-25-proof-you-can-run-w10
covers: [R1]
sources: ["_bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10.md", "_bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/tickets/story-maos-verify-plan.md"]
companions: []
after: [1]
refined: true
hitl: false
risk: high
---

# T3 offline image create

## Description

An operator running the 25.1 enforcement check can rely on T3 creating its container from the inspected local image without contacting a registry for it. This guarantee applies to ordinary T3 launches too.

## Requirements

1. **Local image only (R1 / FR75).** Given an attested local digest, when any supported T3 path issues a create, then the runtime receives a mandatory never-pull option before the digest-qualified image operand. A regression test checks the effective option on every create path; the existing local-image success path still works.
2. **Image lost after inspection (R1 / FR75).** Given a successful inspection but no local image at create time, when create needs the image, then it fails without fetching it, retrying with a weaker policy, or starting the payload. The enforcement leg must not report success.
3. **Evidence follows the landing (R1 / FR75).** Given the changed kernel, when the exact pin, size gates and installed I9 evidence are checked, then the gates pass within the unchanged budget and the evidence verifies for this kernel. An old scan record or mismatched record digest cannot pass.

## Boundaries

Preserve attestation, digest mismatch refusal, rootless enforcement, container isolation, CID custody and existing verdict meanings. No new gate, dependency, feature or default skip. This closes the image-fetch window only; it does not prove host-wide network silence, package assets or accept 25.1 or 25.2.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10.md, Requirements R1 and Delivered evidence and claim boundaries
- evidence — _bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/tickets/story-maos-verify-plan.md, Implementation notes

## Notes

- Waits on 25.1 (maos verify) because this landing updates its shipped I9 asset and manifest.
- Decision: 2026-12-09 operator assigned the shared T3 create fix to this separate kernel story. Full review: a wrong argv policy breaks a trust-boundary guarantee. Independently trace the final runtime invocation; a proxy-only witness is not proof of no pull.
