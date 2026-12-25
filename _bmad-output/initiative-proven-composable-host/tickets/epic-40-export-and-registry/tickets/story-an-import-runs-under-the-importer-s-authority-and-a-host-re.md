---
id: 4
type: story
title: "An import runs under the importer's authority, and a Host refuses a version below its floor"
parent: epic-40-export-and-registry
covers: [E40-REQ-05]
okrs: ["OKR-3"]
invariants: ["INV-3", "INV-5"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml, crates/maos-registry/src/install.rs, crates/maos-registry/src/admission.rs, crates/maos-persistence/src/lib.rs, docs/controls/failure-modes.toml]
after: [2]
refined: false
hitl: false
risk: medium
---

# An import runs under the importer's authority, and a Host refuses a version below its floor

## Description

Add `maos-spirit import <layout> --trust <export-trust.json>`: verify the attestation (the Rust codec of 40.1), rebuild the `SignedPackage` from the layout's package material, and run the existing install gate unchanged (signature, tier floor, yank check, publisher pin) so admission and consent stay the importer's. Add the durable per-name version floor (a small JSON file by the `maos-persistence` pattern, semver compare) to the install path and an operator command that lowers a floor and writes a log row.

## Requirements

- **E40-REQ-05a — Authority:** The import shall read from the layout only the package bytes and the attestation; a layout carrying a pins file, a policy file, a token or a consent file shall have none of it read, and any member outside the fixed list shall be refused.
- **E40-REQ-05b — Declarations are requests:** A capability declared in the manifest shall be granted by the importer's own admission and by nothing in the layout.
- **E40-REQ-05c — Pin:** A package whose publisher key the importer has not pinned shall be refused by the existing pin code with its existing code.
- **E40-REQ-05d — Floor:** A package whose version is lower than the floor, or equal with another manifest digest, shall be refused `install_version_below_floor`; the floor shall survive a restart.
- **E40-REQ-05e — Stated limit:** The floor's anti-rollback limit shall be printed by the command that lowers it and written in the claim row.

## Acceptance from the design

- An exported then re-imported Spirit is admitted on a Host that pins the publisher and refused on a Host that does not.

## Invariants & Boundaries

- Binding invariants: `INV-3`, `INV-5`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-05a | A layout with a planted `pins.json` that pins the publisher | The pin is not read; the unpinned Host refuses | Rust test |
| E40-REQ-05d | The floor fixture pairs (lower, equal with another digest, equal, higher, pre-release) | Refused, refused, accepted, accepted, ordered by semver | Rust test |
| E40-REQ-05d | Restart between the two installs | Still refused | Persistence test |
| Planted red | Read a pin from the layout; compare versions as strings | The pin case and the `1.10` versus `1.9` case fail | Planted red |

Verify: Run the import and floor tests (pass). Apply the planted edits (read a pin from the layout; compare versions as strings); the two named cases fail; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#8-seam-s4-a-registry-that-serves-an-old-a-yanked-or-a-swapped-version
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (publisher_trust)

## Notes

- The floor is not a pin: a pin says who may publish and run; the floor says which version is the lowest this Host will take. Merge order with E41's version floor for skills (41.2) is independent: different files. The unpinned-publisher code is the existing E35 code; the slice adds none.
