---
id: ADR-078
title: Kernel outbound sites are named in the control row, not scanned
status: Accepted
date: 2026-12-22
---

# ADR-078 — Kernel outbound sites are named in the control row, not scanned

## Decision

A failure-mode control row names each code site in `maos-kernel-core` in its `external_sites` field. The gate
`cargo xtask check-failure-modes` does not scan the kernel crate, and the kernel carries no `maos-control:` marker. For each
named file the gate requires that the file lies outside the scanned roots, is readable, and holds one of the row's codes as a
production string literal. The reason is that a marker comment would move the kernel's pinned physical-line count
(`xtask/kernel-core-baseline.toml`). The trade-off is completeness: the gate does not find a new kernel site that no row
names. Today `outbound_policy` names `crates/maos-kernel-core/src/io/mod.rs`.

## Source

Epic 35, story 35.10, operator ruling D-35.10-08 A, epic constraints C1 and C5. Plan:
`_bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-another-face-can-mount-on-the-shared-tls-listener-s-async-dr-plan.md`.
Commit `90aa80eb`.
