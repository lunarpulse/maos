---
id: 1
type: story
title: "Ollama receipt cardinality"
parent: epic-29-residual-closure
covers: ["R1"]
after: []
refined: true
hitl: false
risk: high
---

# Ollama receipt cardinality

## Description

Make the transport selected by the standalone Ollama collector enforce the receipt rule before any result is admitted.

## Acceptance criteria

1. **Collector selection** (R1)
   **Given** a loopback fixture returning one valid request ID and a valid completion, **when** the collector constructs its ordinary Ollama driver and records the exchange, **then** the admitted receipt binds exactly the fixture’s ID to that exchange; no test-only transport selection is required.

2. **Ambiguous or unusable receipt** (R1)
   **Given** the same exchange with a missing, unreadable, blank, or repeated receipt field (including equal values and mixed-case names), **when** collection reads the response, **then** no success receipt or scored archive is admitted; a valid response on another exchange cannot supply the missing evidence.

3. **Integrated witness** (R1)
   **Given** the shared closure test with its local HTTP fixture, **when** the receipt case runs through the production driver factory, **then** it distinguishes one field from two; restoring the old first-value transport makes the duplicate case fail.

## Boundaries

Keep the explicit loopback restriction, air-gap refusal, one-shot grants, private archive and redaction intact. Do not alter kernel HTTP semantics, change unrelated drivers, run Ollama or send any provider request.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure.md`, R1 and Constraints.
- evidence contract — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation-retrospective.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md`.

## Notes

- Decision: 28.4 Round 3 (plan line 281) is partial. At `b428daae`, `crates/maos-bin/src/spirit_eval/collect.rs:101,129-134` passes the kernel adapter to Ollama; `crates/maos-kernel-core/src/io/mod.rs:228-242` selects one field. Route the collector’s Ollama arm through the existing non-kernel `TimedHttp` contract (`crates/maos-secrets/src/timed_http.rs:125-145,829-839`). Extra review check: trace from admitted collection to receipt consumption, not just the selector test.
