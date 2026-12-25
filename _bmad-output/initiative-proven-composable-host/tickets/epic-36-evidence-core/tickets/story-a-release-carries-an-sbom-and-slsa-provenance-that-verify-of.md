---
id: 7
type: story
title: "A release carries an SBOM and SLSA provenance that verify offline"
parent: epic-36-evidence-core
covers: [E36-REQ-47, E36-REQ-48, E36-REQ-49, E36-REQ-50, E36-REQ-51, E36-REQ-52, E36-REQ-53, E36-REQ-87, E36-REQ-88]
invariants: [INV-4, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md, .github/workflows/release.yml, packaging/verify-release.py]
after: ['35.1']
refined: true
hitl: false
risk: medium
---

# A release carries an SBOM and SLSA provenance that verify offline

## Description

Adds a committed subject inventory, an SBOM and SLSA provenance for each primary subject, and an offline check, so an auditor can verify the build as well as the log. The release dry run proves it without publishing anything.

## Requirements

- **E36-REQ-47 — SBOM per subject:** The release process shall publish one SBOM in one named format for each primary subject, including the standalone verifier.
- **E36-REQ-48 — Provenance per subject (OD-7):** The release process shall publish SLSA provenance naming source revision, builder and build inputs for each primary subject, claimed as Build L1.
- **E36-REQ-49 — Signed (OD-8):** The release process shall list each SBOM and provenance file in the sums file of its subject (`SHA256SUMS` for binaries, `SHA256SUMS-packages` for packages, scripts and recipes) and sign each sums file with the release key.
- **E36-REQ-50 — Mismatch stops the release:** IF an SBOM or provenance statement names a digest other than its subject's, THEN the release job shall fail before publishing.
- **E36-REQ-51 — SBOM matches the build inventory:** IF a dependency in a subject's locked build inventory is missing from its SBOM, THEN the release job shall fail.
- **E36-REQ-52 — Offline verification:** The release verification script shall check the signature, digests and bindings of SBOM and provenance files with no network.
- **E36-REQ-53 — Rehearsal without publishing:** WHEN the release dry run executes, the release process shall generate and verify evidence for every primary subject and publish nothing.
- **E36-REQ-87 — Subject inventory:** The release process shall commit a subject inventory that names each primary subject and each evidence companion.
- **E36-REQ-88 — Empty inventory fails:** IF the dry run finds an empty inventory or a primary subject without SBOM and provenance, THEN the release job shall fail.

## Acceptance from the design

- The inventory shall classify every release subject as a binary, package, script or recipe, and an unclassified subject shall fail the dry run.
- A binary shall carry an SBOM and provenance, a package an SBOM of its payload binaries by digest plus provenance, a script an SBOM with no bundled component, its Python floor and its runtime requirements (none for the evidence verifier; `cryptography` for `verify-release.py`) plus provenance, and a recipe provenance only.
- Each SBOM shall be CycloneDX 1.5 JSON generated from `Cargo.lock` and `cargo metadata --locked`, with a second derivation through `cargo tree` that fails on a missing crate.
- Each provenance file shall be an in-toto Statement v1 with the SLSA provenance v1 predicate, claimed as Build L1 for the offline layer (OD-7).
- `packaging/verify-release.py` shall check the sums signature, subject digests, that each companion is listed, the statement subject digests, and that every subject has its companions.
- `packaging/verify-release.py` shall print `evidence: none` for a release without evidence and fail under `--require-evidence`.
- The container image shall carry no offline evidence, and `RELEASE-HOLDS.md` records that as a claim boundary.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (fail closed), `INV-6` (no gaps in implementation)
- Must not change: Publishing: the dry run publishes nothing; hosted CI, signing secrets and the release itself stay operator approvals.
- Must not change: The offline layer claims Build L1 (OD-7); hosted attestation and Build L2 remain a separate later decision.
- Must not change: Companions are not subjects: SBOM and provenance companions are listed in the sums file of their subject (`SHA256SUMS` or `SHA256SUMS-packages`); each sums file and its detached signature are envelope files, not subjects and not entries in their own sums file. None carries evidence of its own.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-87, E36-REQ-88 | Dry run with an empty inventory, an unclassified subject, a primary subject with no SBOM or provenance | The release job fails before publishing for each | `release-dry-run --evidence` negative runs |
| E36-REQ-47, E36-REQ-51 | Remove one crate from a subject's SBOM | The release job fails; the SBOM of `maos-verify-evidence.py` lists no component and no runtime requirement | SBOM check against the locked inventory |
| E36-REQ-48 | Read each provenance statement | Names source revision, builder and build inputs; claims Build L1 for the offline layer | Statement inspection in the dry run |
| E36-REQ-49, E36-REQ-52 | Offline run of `packaging/verify-release.py` with no network | Sums signature, digests and companion bindings verify; SBOM and provenance are listed in `SHA256SUMS` and `SHA256SUMS-packages`, each signed by the release key | Offline run in a `--network=none` container |
| E36-REQ-50 | Plant an SBOM or provenance naming another digest | The release job fails before publishing | Planted-mismatch run |
| E36-REQ-53 | Run the release dry run | Evidence generated and verified for every primary subject; nothing published | `release-dry-run --evidence` |

Verify: Run `release-dry-run --evidence` and see an SBOM and provenance generated and verified for every primary subject, the standalone verifier included, with nothing published; then run `python3 packaging/verify-release.py` offline on the result and see it pass, change one companion digest and see the release job and the script fail.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-9--release-evidence-ad-33 (C-9, AD-33)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (release_evidence)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)

## Notes

- Name in the PRD and the design: story 36.7.
- Decision (operator, 2026-12-23): OD-7 A: claim the offline layer as SLSA Build L1; hosted attestation and Build L2 remain a separate later decision. OD-8 A: list SBOM and provenance in `SHA256SUMS` signed by the release key.
- Dependency for acceptance: the standalone verifier script (`maos-verify-evidence.py`) is a primary subject, so its SBOM and provenance step needs the artifact from story 36.1. Per the design this story needs only 35.1 to start and closes after 36.1 has landed.
- Assumption: the committed subject inventory derives from the `files:` publish list in `release.yml` (E36-REQ-87); the design does not fix its location, so the builder picks it and names it in the plan.
- Decision (Winston, architect, 2026-12-24; design v1.4.2): the contract now describes the release evidence as built. The generator is `packaging/release-evidence.py`, run by `cargo xtask release-dry-run --evidence` and by the release workflow. Binaries are listed in `SHA256SUMS`; packages, scripts and recipes in `SHA256SUMS-packages`; both are signed by the release key (OD-8 holds for each). `packaging/verify-release.py` needs `cryptography` for the Ed25519 check only, as before this epic; only the evidence verifier is standard library only. One change is owed in this story: a script's SBOM must state that script's own Python floor (3.9 for `maos-verify-evidence.py`), not the generator's 3.11.
