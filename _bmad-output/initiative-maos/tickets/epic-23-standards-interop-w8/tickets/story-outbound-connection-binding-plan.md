---
title: "Bind outbound connections to vetted addresses"
type: feature
ticket: "0b"
status: done
risk: high
---

# Bind outbound connections to vetted addresses — migrated historical plan

## Intent

Host-name connections use only addresses vetted by the outbound policy.

## Boundaries & Constraints

The exact original acceptance criteria and decisions remain in _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-0b-outbound-connection-binding.md#acceptance-criteria; preserve all subcriteria and later rulings. This record does not represent a new plan approval.

## Implementation Notes

PR #64, merge 7628b3b9; D-23-0b-01–07 confirmed, no-follow transport and 3fff::/20 refusal ruled; RELEASE-HOLDS 23-0.a narrowed with residual 23-0b.a.

## Verification

Review AC1–AC11 and PR #64 connection-binding evidence.

Historical tracker: _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml.
