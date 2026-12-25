---
id: 6
type: story
title: "An empty machine reaches a verified package, the cast manifests and the skill from a key the operator typed, and the skill ships as a signed subject"
parent: epic-44-assisted-setup
covers: [E44-REQ-07]
okrs: [OKR-8]
invariants: [INV-4, INV-10]
context: [packaging/release-subjects.json, packaging/verify-release.py, packaging/deb, packaging/rpm, docs/maos.dev/install.md, kit/setup]
after: [5, "36.7"]
refined: true
hitl: true
risk: high
---

# An empty machine reaches a verified package, the cast manifests and the skill from a key the operator typed, and the skill ships as a signed subject

Design 1.1.0. The refined entry is in `tickets.toml` (id 6).

## Description

The route selector chooses the Debian or RPM package and refuses any other system. The operator types the raw 64-hex release key; the skill runs the verifier from a trusted checkout with it and installs only a verified package. The deb and rpm recipes ship the two default cast manifests. The kit files are release subjects of class `script`. The pre-baked tooling and the verifier's TLS root are stated.

## Requirements

- **E44-REQ-07a — Typed key:** A wrong typed key stops before the install; a key read from the download is a lint and test failure.
- **E44-REQ-07b — Manifests:** The package installs the two cast manifests; the plan no longer reports `cast_manifests_missing`.
- **E44-REQ-07c — Signed skill:** A one-byte change to the skill fails the signed manifest.
- **E44-REQ-07d — Route:** A system with no apt or dnf, or glibc older than 2.39, is `route_unsupported`.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-07a | Wrong typed key | Stops, nothing installed | Test on a virtual machine |
| E44-REQ-07b | Installed package | Manifests present | Test |
| E44-REQ-07c | Skill edited one byte | verify-release.py fails | Test |
| E44-REQ-07d | glibc 2.36 | route_unsupported | Test |
| Planted reds | Key from the release; unverified install; missing subject row | Each fails a named test | Planted red |

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (section 6 S6)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (bootstrap)
