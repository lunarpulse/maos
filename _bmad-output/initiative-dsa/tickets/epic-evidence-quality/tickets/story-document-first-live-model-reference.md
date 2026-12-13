---
id: 1
type: "story"
title: "Document the first live model reference"
parent: "epic-evidence-quality"
covers: ["R1"]
sources: ["examples/workflows/README.md","https://github.com/lunarpulse/maos/pull/38"]
after: ["1.3"]
refined: true
hitl: false
risk: "low"
---

# Document the first live model reference

## Description

The README provides a runnable local Ollama example with a strict JSON prompt and a clearly bounded first measurement.

## Requirements

- R1 (parent epic): The public 12-case reference runs on Llama 3.1 8B and is labeled as a development measurement rather than an operating floor.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-evidence-quality.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

PR #38 merged as `7735fe0b`. The original prompt produced malformed evidence JSON; the stricter prompt let every scheduled run finish in the recorded reference. The modified catalog was isolated from replay hashes. This is not an independent private holdout.
