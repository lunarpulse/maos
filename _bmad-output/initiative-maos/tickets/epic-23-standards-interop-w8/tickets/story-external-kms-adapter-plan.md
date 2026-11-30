---
title: "External KMS adapter"
type: feature
ticket: 8
status: done
risk: high
---

# External KMS adapter — migrated historical plan

## Intent

A generic external KMS wraps and unwraps keys and configured-down sealed writes fail closed.

## Boundaries & Constraints

The exact original acceptance criteria and decisions remain in _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms-adapter.md#acceptance-criteria; preserve all subcriteria and later rulings. This record does not represent a new plan approval.

## Implementation Notes

PR #62 merge 6534038f plus KMS-2 PR #63 merge ceb3cc88. GPT-family review is independent; /health bearer and zeroize remain explicitly deferred. No in-tree vendor backend.

## Verification

Review AC1–AC9 and merged PRs #62 and #63, including unwrap-before-commit.

Historical tracker: _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml.

- _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-8-external-kms.md
