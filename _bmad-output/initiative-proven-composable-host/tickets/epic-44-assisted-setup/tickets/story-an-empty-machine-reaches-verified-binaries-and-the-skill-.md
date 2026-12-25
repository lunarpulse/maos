---
id: 6
type: story
title: "An empty machine reaches verified binaries and the skill from a key the operator supplied, and the skill ships as a signed subject"
parent: epic-44-assisted-setup
covers: [E44-REQ-07]
okrs: [OKR-8]
invariants: [INV-4, INV-10]
context: [packaging/release-subjects.json, packaging/verify-release.py, packaging/deb, docs/maos.dev/install.md, kit/setup]
after: [5]
refined: false
hitl: true
risk: high
---

# An empty machine reaches verified binaries and the skill from a key the operator supplied, and the skill ships as a signed subject

## Description

Writes the bootstrap steps of the skill and the packaging that carries it. A route selector chooses the Debian or RPM package, the signed binary set or the container. For the binary set the skill asks for the release key's fingerprint, runs `verify-release.py` from a trusted checkout with the key, and compares the key's fingerprint with the typed one; a mismatch stops with `bootstrap_key_mismatch` before any copy. The kit files become release subjects of class `script` in `packaging/release-subjects.json`. No MAOS binary downloads anything.

## Requirements

- **E44-REQ-07a — Operator's key:** The verifier runs with the key the operator supplied, never one read from the download.
- **E44-REQ-07b — Mismatch stops:** A wrong typed fingerprint installs nothing.
- **E44-REQ-07c — Signed skill:** A one-byte change to the skill fails the signed manifest.
- **E44-REQ-07d — Route refusal:** A system older than glibc 2.39 on the binary route is refused, not attempted.
- **E44-REQ-07e — Package route:** The package route leaves the unit installed and not started.
- **E44-REQ-07f — No download in MAOS:** No MAOS binary opens a connection to fetch a release; the boundary is written.

## Acceptance from the design

- With the right fingerprint all five binaries verify and install.
- The release-subjects checker passes with the new rows and fails a row whose file is missing.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-10`.
- Not claimed: the first contact with the key's source (OD-4).
- Merge order with E36.7, which also edits `release-subjects.json`.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-07a | Key from the release directory | Lint and test fail | Test |
| E44-REQ-07b | Wrong typed fingerprint | `bootstrap_key_mismatch`, nothing installed | Clean-root container |
| E44-REQ-07c | One byte changed in the skill | `verify-release.py` fails | Test with a test key |
| E44-REQ-07d | glibc below 2.39 | Selector refuses | Test |
| Planted reds | Proceed on a mismatch; take the key from the download; a missing listed file | Each fails a named test | Planted red |

Verify: run the fixture release through each route, apply each planted red, revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S6, section 3 OD-4)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (skill)
