---
id: 5
type: story
title: "The exit journey exports, runs, imports and quarantines a real run"
parent: epic-40-export-and-registry
covers: [E40-REQ-06, R6]
okrs: []
invariants: [INV-3, INV-6, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-journey-test/tests, RELEASE-HOLDS.md, docs/controls/failure-modes.toml, xtask/kernel-core-baseline.toml]
after: [1, 2, 3, 4, '38.10', '42.7']
refined: false
hitl: true
risk: high
---

# The exit journey exports, runs, imports and quarantines a real run

## Description

One hermetic journey: export the exemplar, verify the layout and both statements with `verify.py`, start the image under a plain OCI runtime and call it with an outside A2A client, import it into a fresh Host under the importer's pins (admitted at `PublicUntrusted`), then quarantine the real Docker Agent run of E38's case by a signed yank on the MAOS feed with a `hold_and_stop` binding and show that the run stops through E42's sequence and the hold survives a restart, a replay does not undo the door's release, and the status line says which sources protect what. Write the claim rows of contract `claims_and_boundaries` into RELEASE-HOLDS (R6 partly met; no cloud registry; withholding not detected; the image was not run on another vendor's runtime). Run the path-scoped kernel check: no E40 commit touches `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml`. The five feature shapes compile.

## Requirements

- **E40-REQ-06a — Journey:** The journey shall export, verify, run under a plain OCI runtime with an outside A2A client, import into a fresh Host and quarantine the real run through E42's sequence.
- **E40-REQ-06b — Claims:** RELEASE-HOLDS shall carry the rows of contract `claims_and_boundaries`, including R6 partly met, no cloud registry, withholding not detected and not run on another vendor's runtime.
- **E40-REQ-06c — Kernel:** No E40 commit shall touch `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml`.

## Verification

The journey prints every step and passes; the quarantine stops the real foreign run through E42's sequence with the hold durable before the fence; a restart keeps the hold; a replay of the signed entry after `quarantine-release` changes nothing; a configured source with the default `warn` effect is reported as stopping nothing. `cargo xtask check-failure-modes` passes with every E40 row. Planted reds: skip the yank check on import; let a remote lift release the hold; claim a cloud registry; omit the `wasm: not scanned` line from the report.

## Invariants & Boundaries

- Binding invariants: `INV-3`, `INV-6`, `INV-9`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, the registry's package signature (D3), E36's frozen bytes.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (claims_and_boundaries, kernel_ledger)

## Notes

- Decided by the operator, 2026-12-25: OD-1 D (no cloud registry; the outcome 'a cloud control plane can see the Host' is recorded NOT MET and this journey claims nothing about it), OD-4 A, OD-5 A. The journey waits on 42.7 (a foreign agent stopped by container kill) for the real run and on 38.10 for the real Docker Agent case. The kernel exit test is path-scoped because E38 is a kernel epic and its re-pin would turn a byte-equality test red.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
