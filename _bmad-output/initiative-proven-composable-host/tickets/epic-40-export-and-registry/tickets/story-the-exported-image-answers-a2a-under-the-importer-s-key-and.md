---
id: 3
type: story
title: "The exported image answers A2A under the importer's key and credential and denies every import"
parent: epic-40-export-and-registry
covers: [E40-REQ-04]
okrs: ["OKR-3"]
invariants: ["INV-3", "INV-5"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-a2a-http/src/lib.rs, crates/maos-a2a-http/src/jws.rs, crates/maos-wasm-host/src/runner.rs, wit/spirit.wit, packaging/release-subjects.json]
after: [2, "39.4"]
refined: false
hitl: false
risk: high
---

# The exported image answers A2A under the importer's key and credential and denies every import

## Description

Build the new leaf crate `maos-export-runner` over `maos-wasm-host` (as a library) and `maos-a2a-http`: it implements `A2aBackend`, refuses to start without `MAOS_EXPORT_BEARER_SHA256`, serves the card template with the importer's URL and, when given, signs it ES256 with the importer's key, provides the frames path and denies `recall`, `context` and `skills`. Build the exemplar first-party `wasm-component` Spirit (OD-5 A, no model) and one image from them with 40.2. Add the runner as a release subject so E36.7's SBOM and provenance cover it.

## Requirements

- **E40-REQ-04a — Credential first:** With no `MAOS_EXPORT_BEARER_SHA256` the runner shall exit with `export_runner_no_credential` before binding a port; a wrong bearer shall be refused before the component is touched.
- **E40-REQ-04b — Denied imports:** A guest call to `recall`, `context` or `skills` shall return `capability-denied`, not an empty success.
- **E40-REQ-04c — Card:** The served card shall carry the importer's URL and the attestation digest, shall carry no exporter key, and shall verify under the SDK with the importer's ES256 key.
- **E40-REQ-04d — Outside client:** The acceptance run shall use an A2A client that is not MAOS code (E39's pinned Python SDK, test-only) against the image under a plain OCI runtime.
- **E40-REQ-04e — Library link:** If `maos-wasm-host` cannot be linked without the Host's process boundary, the slice shall record the refactor it needs and be re-forecast before it continues.

## Acceptance from the design

- `tools/verify-export` verifies the image the runner is in.
- The exemplar Spirit and the claim wording say it proves portability and the authority boundary, not model quality (OD-5).

## Invariants & Boundaries

- Binding invariants: `INV-3`, `INV-5`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-04a | Start with no credential; call with a wrong bearer | Refused; the component never ran | Container test and a stub counter |
| E40-REQ-04b | The exemplar guest calls each denied import | `capability-denied` for all three | Guest test |
| E40-REQ-04c | Fetch the card, verify with the SDK and the importer's public key | Valid, URL as set, digest equals `export.json` | Outside client |
| Planted red | Answer a recall import with an empty success; start without a credential | The import test and the start test fail | Planted red |

Verify: Run the image under a plain OCI runtime with the outside client (card verifies, a message returns a task, an import call is denied, a start with no credential refuses). Apply the planted edits; each case fails; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#6-seam-s2-the-exported-image-and-why-an-import-runs-under-the-importers-authority
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (OD-1, OD-3: the A2A pin and the card forms)

## Notes

- Needs a container runtime on the machine that runs the acceptance; that is a hermetic-CI job (the journey-hermetic tier), not a developer cost run, and nothing is run to write this plan. ARM64 is not claimed; whether AgentCore accepts A2A 1.0 is unconfirmed (OD-4). The slice waits on 39.4 for the card canonical form (RFC 8785 and ES256) it reuses.
