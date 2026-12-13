---
title: "Measure 14B and 32B after TTL fix on private set v2"
type: feature
ticket: 4
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-evidence-quality/epic-evidence-quality.md","_bmad-output/initiative-dsa/migration-record.md"]
---

## Intent

Run both sizes on fresh synthetic excerpts and locate the common wrong decision and the causes of 32B exact-match misses.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

Both reports have the same frozen case hash and 48 live calls; validate each reconstructed quote against the receipt and distinguish context loss from a shorter valid quote.

## Verification

Both models decided 23/24 with no candidate abstentions and shared one decision mistake. Exact evidence was 16/24 for 32B and 3/24 for 14B. Five shorter 32B quotes were judged adequate retrospectively; this was not a pre-registered v2 sufficiency score. Case-level analysis stays in local custody.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
