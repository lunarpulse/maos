---
title: 'pch/36.7 A release carries an SBOM and SLSA provenance that verify offline'
type: feature
ticket: 7
created: '2026-12-24'
status: built
baseline_revision: '0bf128bb6f9a8f47e063072b529dec8c8bb6e256'
route: full
route_source: pinned
risk: medium
review: thorough
review_source: pinned
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/tickets/story-a-release-carries-an-sbom-and-slsa-provenance-that-verify-of.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - .github/workflows/release.yml
  - packaging/verify-release.py
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E36-REQ-47 to E36-REQ-53, E36-REQ-87, E36-REQ-88; INV-4, INV-5, INV-6; C-9, AD-33; OD-7 A (offline Build L1), OD-8 A (companions in the signed `SHA256SUMS`).

**Problem:** A release is verifiable as bytes (a signed sums file) but not as a build: no SBOM, no provenance, no inventory of what a release is made of.

**Approach:** A committed subject inventory classifies every release subject (binary, package, script, recipe). A generator writes a CycloneDX 1.5 SBOM per non-recipe subject and one in-toto Statement v1 / SLSA provenance v1 per signing step, lists them in the same signed sums file as their subjects, and `verify-release.py` checks signature, digests and bindings offline. `release-dry-run --evidence` rehearses the whole release; the tag workflow runs its two phases through xtask.

## Boundaries & Constraints

**Always:** the dry run publishes nothing; companions are never subjects; `SHA256SUMS` and `.sig` are envelope files; the claim is Build L1 only.
**Never:** hosted attestation, Build L2, signing keys in the repository, a stand-in for `tools/verify-evidence/verify.py`.

## I/O & Edge-Case Matrix

| ID | Scenario | Expected |
|----|----------|----------|
| E36-REQ-87/88 | empty inventory; unclassified subject; subject without SBOM or provenance | the dry run and the release job fail before publishing |
| E36-REQ-47/51 | a crate `cargo tree` lists and the SBOM lacks | fails; the SBOM may list more (stated in `RELEASE-HOLDS.md`) |
| E36-REQ-48 | provenance statement | names source revision, builder, build inputs; claims `SLSA_BUILD_LEVEL_1`; no finish time |
| E36-REQ-49/52 | `verify-release.py --require-evidence`, no network | signature, digests, companions, bindings verify for both manifests; a legacy release prints `evidence: none` and fails |
| E36-REQ-50 | SBOM or statement naming another digest, stale byproduct digest | fails |
| E36-REQ-53 | `release-dry-run --evidence` | all four classes, throw-away key embedded in the build, nothing published |

</frozen-after-approval>

## Code Map

- `packaging/release-subjects.json` -- the inventory (beside the scripts that read it, outside `crates/`).
- `packaging/release-evidence.py` -- `preflight`, `generate`, `check`, `rehearsal-key`; cargo derivations, `.deb`/`.rpm` payload inspection, provenance.
- `packaging/verify-release.py` -- offline checks; stdlib plus `cryptography` for Ed25519 only.
- `packaging/assemble-release-packaging.py` -- stages `maos-verify-evidence.py`, `--arch`.
- `xtask/src/release_dry_run.rs`, `main.rs` -- `--evidence`, `--evidence-phase binaries|packages`, `--release-name`.
- `.github/workflows/release.yml`, `discipline.yml` (`release-dry-run` job only), `RELEASE-HOLDS.md` rows 36-7.a to c.
- Tests: `packaging/test_release_evidence_36_7.py` (58), `packaging/test_release_20_2.py` (28), `xtask/tests/release_workflow_15_4.rs` (publish list).

## Tasks & Acceptance

- [x] Inventory, generator, verifier, assembler, xtask flags, workflows, holds rows, tests.
- [x] Real cargo metadata/tree agreement for all five packages on x86_64 Linux and aarch64 Darwin.
- [x] Real rehearsal through the binaries half (see Auto Run Result).
- [x] Packages half of the rehearsal: written; runs only in CI (needs debhelper, `python3-cryptography`, `rpm`/`rpmbuild`, `zstd`, absent on this machine).

## Implementation Notes

- The generator is Python driven by xtask (contract names xtask); both tag phases and the rehearsal go through xtask.
- `~` is allowed in names; a GitHub dot-name is accepted only when the tilde file is absent.
- `verify-release.py` reads each companion once and parses the hashed bytes; `--require-evidence` means both envelopes and no unlisted primary asset, `--binaries-only` is the explicit first-phase scope.
- Script SBOMs carry the script's own Python floor from the inventory (3.11 and 3.9).

## Plan Change Log

- Round 1 replaced the closure capture design; round 2 deleted it again (SBOM = metadata, checked by tree) and moved archive inspection to the producer.

## Review Triage Log

Independent review, 3 rounds (agent://ReviewRelease).

| Round | P1 | P2 | Outcome |
|---|---|---|---|
| 1 | 7 | 6 | all patched (names with `~`, step name restored, full dry run, single-read parsing, full-release mode, finish time dropped, floors, publish list, CycloneDX required keys, byproducts) |
| 2 | 5 | 2 | all patched; scope reduced per ruling (SBOM two derivations only, no offline archive decoding, rehearsal key before the build, fresh staging directory, native-only rehearsal) |
| 3 (FableRelease) | 1 | 5 + 4 deletions | merge after the P1 fix; all taken (below) |

Round 3: (1) P1 AUR `prepare()` opens `SHA256SUMS` without following links, makepkg symlinks it: `SHA256SUMS` joins the materialising loop in `PKGBUILD`, the unit test symlinks it. (2) no code: a `workflow_dispatch dry_run=true` run precedes any tag, said in `RELEASE-HOLDS.md` 36-7.a and `docs/release/tag-procedure.md`. (3) discipline positive and planted checks run under `sudo unshare -n`. (4) `MAOS_RELEASE_PUBKEY` and `--locked` on the packages-phase step. (5) `--require-evidence` prints `evidence: none` before hashing any listed file. (6) a plain dry run clears stale companions. Deleted: `--binaries-only` with its first-phase step and the binaries `check`, `--check-evidence`, the verifier's CycloneDX shape validation (kept as a generator-side test helper), and the `rehearsal-key` round trip (xtask makes the seed and uses `maos_audit::sealed_export::derive_pubkey`).

## Auto Run Result

Worktree `/mnt/build/wt/36.7`, `CARGO_TARGET_DIR=/mnt/build/wt-target/36.7`, contract v1.5.1.
- `cargo fmt -p xtask --check`: 0. `cargo clippy -p xtask --all-targets`: exit 0, no warning in `release_dry_run.rs`.
- xtask tests `release_workflow_15_4` (16), `release_gates_20_5r1` (27), `release_precondition_t3_20_5` (7), `release_dry_run_gate` (19), `package_workflows_20_2` (2): all pass.
- Python suites: 58 and 28 pass (after round 3: 55 and 28; the five xtask tests, clippy, fmt and `check-ticket-tree` green again).
- Real cargo agreement: `tools/verify-evidence/verify.py` present; for each of the five packages and both release triples (x86_64-unknown-linux-gnu, aarch64-apple-darwin) the SBOM closure contains every crate `cargo tree` lists (SBOM 131 to 521 crates, 11 to 14 more than the tree).
- `release-dry-run --targets x86_64-unknown-linux-gnu --evidence --dist-dir <new>`: preflight, release build with the throw-away key, real SBOMs and provenance, unsigned check, signing, the staged `maosctl install --verify-only` (11 files) and `render-packages` passed. It stopped at the deb build: `debhelper-compat` and `python3-cryptography` are not installed here; `rpm`, `rpmbuild` and `zstd` are also absent. Only CI can show the packages half.
- Planted reds on the real output (binaries scope, pubkey from the staged `maosctl`): a replaced SBOM and a changed provenance digest are refused with `SHA256 mismatch`; the untouched copy verifies (`evidence: verified, 5 subject(s), 6 companion(s)`). `release-evidence.py check` passes.

## Verification

Commands: the five xtask tests above, both Python suites, `release-dry-run --evidence` on a Linux host with dpkg, debhelper, rpm and zstd. Open: the packages half of the rehearsal and the discipline job's planted-mismatch step run only in CI.
