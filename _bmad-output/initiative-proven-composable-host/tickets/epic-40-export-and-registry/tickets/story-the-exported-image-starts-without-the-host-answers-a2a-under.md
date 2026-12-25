---
id: 2
type: story
title: "The exported image starts without the Host, answers A2A under the importer's credential and signed card, and denies every import"
parent: epic-40-export-and-registry
covers: [E40-REQ-03, R6]
okrs: []
invariants: [INV-3, INV-5, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-wasm-host/src/runner.rs, crates/maos-a2a-http/src/lib.rs, crates/maos-a2a-http/src/card.rs, wit/spirit.wit, .github/workflows/container.yml]
after: [1, '36.7', '39.4']
refined: false
hitl: false
risk: high
---

# The exported image starts without the Host, answers A2A under the importer's credential and signed card, and denies every import

## Description

Add the leaf crate `maos-export-runner` (links `maos-wasm-host` as a library and `maos-a2a-http`; no Host crate): serves on `0.0.0.0` port 9000 or `MAOS_EXPORT_PORT`, `GET /ping`, the card at `/.well-known/agent-card.json` and A2A 1.0 `SendMessage` over an `A2aBackend`; refuses to start without `MAOS_EXPORT_BEARER_SHA256` (`export_runner_no_credential`) or without the mounted signed card (`export_runner_no_card`); holds no key; `recall`, `context` and `skills` answer `capability-denied`; one component instance, fuel metered, a guest halt ends the task `failed` with `guest_halt`. Add `maos-spirit export-card sign` for the importer to sign the card offline in E39's 39.4 form. Build the exemplar: a small first-party wasm-component Spirit with no model, built with a path-prefix remap, and the image of both under a plain OCI runtime. The hermetic conformance test covers AgentCore's container contract (port, `/ping`, card path, non-root; ARM64 not claimed). Claim wording: starts without the Host and answers an outside A2A client; not run on another vendor's runtime.

## Requirements

- **E40-REQ-03a — Credential and card first:** The runner shall refuse to start without `MAOS_EXPORT_BEARER_SHA256` or without the mounted signed card.
- **E40-REQ-03b — No key:** The runner shall hold no importer key; the importer signs the card offline in E39's 39.4 form.
- **E40-REQ-03c — Denial:** `recall`, `context` and `skills` shall answer `capability-denied`.
- **E40-REQ-03d — Container contract:** The runner shall serve on `0.0.0.0` port 9000 or `MAOS_EXPORT_PORT`, answer `GET /ping` and serve the card at `/.well-known/agent-card.json`, as non-root.
- **E40-REQ-03e — Exemplar and claim:** The exemplar shall be a wasm-component Spirit with no model, built with a path-prefix remap; the claim shall say it starts without the Host and answers an outside A2A client, and that R6 is partly met.

## Verification

Under a plain OCI runtime with an outside A2A client (E39's pinned a2a-sdk): the importer-signed card verifies, a message returns a task, an import call is denied, a start with no credential or no card refuses, `/ping` and the card path answer on the configured port, the process is non-root, and the image's digest verifies in `verify.py` with the runner vouched by release evidence. A fixture test searches the exemplar's wasm for the build directory and finds none; the report still says `wasm: not scanned`. Planted reds: start with no bearer hash and accept any request; start with no card; answer a `recall` import with an empty success; give the runner a card key file; accept a runner digest no release vouches for. If `maos-wasm-host` cannot be linked as a library the story stops, re-forecasts and says so.

## Invariants & Boundaries

- Binding invariants: `INV-3`, `INV-5`, `INV-10`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, the registry's package signature (D3), E36's frozen bytes.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#6-seam-s2-the-exported-image-and-why-an-import-runs-under-the-importers-authority
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (export.runner)
- vendor — https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/runtime-a2a-protocol-contract.html (read 2026-12-25)

## Notes

- Open: OD-4 (hermetic exit plus the container-contract test), OD-5 (the exemplar: A no model, R6 partly met; D needs 38.8 and a second outbound class). 0 of the 11 shipped manifests is exportable (10 rust-inproc, worker has no [class]). The runner holds no importer key (review finding 6). 36.7 supplies the release subject that vouches the runner.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
