---
id: 2
type: story
title: "An export reads one signed package and writes an OCI layout with no key, principal, payload, sealed text or path"
parent: epic-40-export-and-registry
covers: [E40-REQ-03]
okrs: ["OKR-3"]
invariants: ["INV-2", "INV-11"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-spirit-cli/src/publish.rs, crates/maos-spirit-cli/src/signing.rs, crates/maos-registry/src/install.rs, crates/maos-manifest/src/manifest.rs, docs/controls/failure-modes.toml]
after: [1]
refined: false
hitl: false
risk: high
---

# An export reads one signed package and writes an OCI layout with no key, principal, payload, sealed text or path

## Description

Add `maos-spirit export <spirit>@<version> --out <layout.tar> --signing-key <path>`. The source is an installed, admitted package (the boot gate's checks); the input is the `SignedPackage` bytes and the export key only; every eligibility check of contract `export.eligibility` runs before any output file exists; the OCI image layout is written in-process; the canary scan runs before the layout is closed; the attestation of 40.1 is written beside it. The runner binary is named by digest and supplied by the caller until 40.3 builds it (a fixture binary stands in the tests).

## Requirements

- **E40-REQ-03a — Allow-list:** The builder shall open no path outside the package, the export key and the named runner binary; a test shall build a layout in a process whose home directory does not exist.
- **E40-REQ-03b — Eligibility:** Each ineligible fixture manifest shall be refused with its named code and no output file shall exist afterwards.
- **E40-REQ-03c — Canary scan:** The output shall be scanned for the audit key, evidence key, export seed, key files and the Host name; a hit shall delete the partial and refuse `export_canary_found`.
- **E40-REQ-03d — Report:** The redaction report shall carry class names and counts, never content.
- **E40-REQ-03e — No daemon, no push:** The layout shall be written without a container daemon and shall be pushed by nobody; no dependency shall be added.

## Acceptance from the design

- The layout's digests verify under `tools/verify-export`.
- The OCI layout version and media types are read at a pinned tag before the first line is written and the tag is recorded in the plan.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-11`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-03a | A planted read of the install directory | The canary test or the missing-home test fails | Planted red |
| E40-REQ-03b | Each eligibility fixture | Its code; no file | Rust test |
| E40-REQ-03c | The redaction fixture's output | No canary byte in any member | Byte scan test |
| E40-REQ-03e | `cargo tree` diff | No new package | Lock check |

Verify: Run the export tests (pass) and `tools/verify-export` over a built layout (exit 0). Apply the planted edits (read the install directory; run the eligibility checks after the first file; skip the canary scan below a size); each is caught; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#4-what-leaves-the-host-in-an-exported-spirit-and-what-must-not
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (export)

## Notes

- Needs one real eligible package: until 40.3 builds the exemplar Spirit (OD-5 A) the tests use the `echo-spirit` guest from `crates/maos-wasm-host/guests/`, which is a test guest, not a shipped Spirit (claim 40-r.c). The source must be admitted by this Host's own gate; an unadmitted source is `export_source_unadmitted`.
