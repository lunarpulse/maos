---
id: 4
type: "story"
title: "Measure 14B and 32B after TTL fix on private set v2"
parent: "epic-evidence-quality"
covers: ["R3"]
sources: ["_bmad-output/initiative-dsa/migration-record.md"]
after: [3,"1.4"]
refined: true
hitl: false
risk: "low"
---

# Measure 14B and 32B after TTL fix on private set v2

## Description

Run both sizes on fresh synthetic excerpts and locate the common wrong decision and the causes of 32B exact-match misses.

## Requirements

- R3 (parent epic): Both reports have the same frozen case hash and 48 live calls; validate each reconstructed quote against the receipt and distinguish context loss from a shorter valid quote.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-evidence-quality.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

Both models decided 23/24 with no candidate abstentions and shared one decision mistake. Exact evidence was 16/24 for 32B and 3/24 for 14B. Five shorter 32B quotes were judged adequate retrospectively; this was not a pre-registered v2 sufficiency score. Case-level analysis stays in local custody.
