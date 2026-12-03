---
title: "Document the first live model reference"
type: feature
ticket: 1
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-evidence-quality/epic-evidence-quality.md","examples/workflows/README.md"]
---

## Intent

The README provides a runnable local Ollama example with a strict JSON prompt and a clearly bounded first measurement.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

The public 12-case reference runs on Llama 3.1 8B and is labeled as a development measurement rather than an operating floor.

## Verification

PR #38 merged as `7735fe0b`. The original prompt produced malformed evidence JSON; the stricter prompt let every scheduled run finish in the recorded reference. The modified catalog was isolated from replay hashes. This is not an independent private holdout.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
