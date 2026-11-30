---
title: "OIDC discovery and key rotation"
type: feature
ticket: 2
status: done
risk: high
---

# OIDC discovery and key rotation — migrated historical plan

## Intent

OIDC discovery refreshes rotated keys and fails closed while preserving static-key posture.

## Boundaries & Constraints

The exact original acceptance criteria and decisions remain in _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md#acceptance-criteria; preserve all subcriteria and later rulings. This record does not represent a new plan approval.

## Implementation Notes

PR #68 merge 41e9cd61; independent GPT reviews are the basis. Operator accepted items A–I as documented limitations on 2026-11-26; see tracker and RELEASE-HOLDS 23-2.a–g.

## Verification

Review original AC1–AC5, acceptance limits, and merged PR #68.

Historical tracker: _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml.

- _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery.md
