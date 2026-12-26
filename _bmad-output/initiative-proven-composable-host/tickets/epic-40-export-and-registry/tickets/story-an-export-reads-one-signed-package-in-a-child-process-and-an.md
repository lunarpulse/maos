---
id: 1
type: story
title: "An export reads one signed package in a child process, and an import admits it at the strict tier with a yank check or a plain statement that there was none"
parent: epic-40-export-and-registry
covers: [E40-REQ-02, R6]
okrs: []
invariants: [INV-2, INV-3, INV-5, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-spirit-cli/src/publish.rs, crates/maos-spirit-cli/src/signing.rs, crates/maos-registry/src/install.rs, crates/maos-registry/src/admission.rs, crates/maos-manifest/src/manifest.rs, docs/errors/error-catalog.json]
after: [0, '35.6']
refined: false
hitl: false
risk: high
---

# An export reads one signed package in a child process, and an import admits it at the strict tier with a yank check or a plain statement that there was none

## Description

Add `maos-spirit export <spirit>@<version> --out <layout.tar> --signing-key <path> --runner <path>`: the Host process runs the gate (eligibility as an allow-list of the manifest tables the runner honours, the package signature, admission against the pins file); the child builder gets only the gated package bytes, the export key and the runner blob on inherited descriptors, with an empty environment, no home and an empty working directory; the layout carries `package.json` (the SignedPackage as published), the card template, the in-image statement and, beside it, the sidecar; there is no production canary scan. Add `maos-spirit import <layout.tar> --trust <file> [--release-evidence <dir>] [--registry <uri>]`: verify as `verify.py` does, rebuild the package, admit it through the existing gate with `registry_origin_tier` fixed at `PublicUntrusted` (never the `Local` default of `install.rs:88`), run the yank check when a feed is bound and otherwise report `import_no_yank_check` in the result and one log row; read nothing but the package and the attestation from the layout. Read the OCI image-layout specification at a pinned tag and record it.

## Requirements

- **E40-REQ-02a — Child builder:** The builder shall run in a child process with an empty environment, no home, an empty working directory and only the gated package bytes, the export key and the runner blob on inherited descriptors; the gate shall run in the Host process.
- **E40-REQ-02b — Allow-list:** Only the manifest tables the runner honours shall be allowed; every other table, known or unknown, shall be refused and named before any output file exists.
- **E40-REQ-02c — No production scan:** The builder shall not read any key to scan for it; canaries shall live in the fixture only; the output shall be checked structurally.
- **E40-REQ-02d — Import tier:** An import shall admit at origin tier `PublicUntrusted`, never at the `Local` default.
- **E40-REQ-02e — Yank check:** An import shall run the yank check when a feed is bound and otherwise report `import_no_yank_check` in its result and one log row.
- **E40-REQ-02f — Authority:** An import shall read from the layout only the package and the attestation and shall refuse any other member.

## Verification

An eligible package yields a layout whose digests verify in `verify.py`; each ineligible fixture manifest (including one with a `[providers]` endpoint_url and one with a `[gateways]` auth_secret_ref) gets its code before any output file exists; a layout built in a process with an empty environment and no home equals one built normally; the canary tree's output holds no canary byte. An import of a package whose manifest declares `local` while the registry reported `public_untrusted` is admitted at `PublicUntrusted`; a yanked version with a feed bound is refused `Yanked`; with none bound it is admitted and the result and one row say `no yank check`; a layout with a pin, policy or consent member or any member outside the list is refused. Planted reds: accept a table not on the allow-list; give the child the environment, a home directory or the pins file; read a pin from the layout; treat a declared capability as granted; admit at the `Local` default; import a yanked version cleanly with a feed bound; stay silent when none is bound. Kernel ledger: 0.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-5`, `INV-11`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, the registry's package signature (D3), E36's frozen bytes.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#4-what-leaves-the-host-in-an-exported-spirit-and-what-must-not
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#6-seam-s2-the-exported-image-and-why-an-import-runs-under-the-importers-authority
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (export, import)

## Notes

- Merges v1.0.0's 40.2 and the import half of 40.4; the version floor is dropped (install names a version). The allow-list of tables is a starting set checked here against what the runner reads and against the exemplar. The sandbox floor of a wasm component is T2 at every tier (admission.rs:10, :122-129); what the strict tier restores is the tier obligations. Open: none of its own.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
