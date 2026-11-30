---
id: 8
type: story
title: "External KMS adapter"
parent: epic-23-standards-interop-w8
covers: [R6]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms.md"]
companions: []
after: [0]
refined: true
hitl: false
risk: high
---

# External KMS adapter

## Description

A generic external KMS wraps and unwraps keys and configured-down sealed writes fail closed.

## Requirements

Verify: Review AC1–AC9 and merged PRs #62 and #63, including unwrap-before-commit.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.
6. **AC6** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC6 and all its subcriteria and proof obligations.
7. **AC7** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC7 and all its subcriteria and proof obligations.
8. **AC8** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC8 and all its subcriteria and proof obligations.
9. **AC9** (R6): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria — original AC9 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R6
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-8
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms.md

## Notes

- Historical evidence: PR #62 merge 6534038f plus KMS-2 PR #63 merge ceb3cc88. GPT-family review is independent; /health bearer and zeroize remain explicitly deferred. No in-tree vendor backend.
- Source conflict: the short-name original is a moved-file pointer, not a second story; the tracker and long-name original name the one landed story.
