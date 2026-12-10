---
id: 2
type: story
title: "Frozen packet hygiene"
parent: epic-29-residual-closure
covers: ["R2"]
after: []
refined: true
hitl: false
risk: medium
---

# Frozen packet hygiene

## Description

Re-freeze the affected 28.4 evaluation inputs with portable source descriptions. Preserve the distinction between a change in packet bytes and a change in what was measured.

## Acceptance criteria

1. **Deliberate re-freeze** (R2)
   **Given** the six tracked packet versions and their old digests, **when** session-only basis entries are replaced with portable, truthful provenance, **then** an old-to-new digest ledger identifies every changed packet; only the intended basis metadata changes, with rows, labels, exposure history, and unrelated packet versions preserved.

2. **Bindings move together** (R2)
   **Given** the re-frozen bytes, **when** all affected fixture, test, manifest and plan bindings are checked against independently recomputed digests, **then** strict consumers accept only the new matching packet; stale pins and a one-byte mutation fail. Distinguish historical run digests from current pins; retain the old run identity rather than attributing old results to new bytes.

3. **Portable floor evidence** (R2)
   **Given** all three Butler floor result records, **when** the reader parses portable record identifiers instead of machine paths, **then** the same report, results and log digests and measured floors survive; halt_live_baseline_28_2 passes without needing the private archive.

4. **Tracked-file sweep and exit** (R2)
   **Given** tracked docs and fixtures, including the changed packet, **when** a scan for machine paths and session references is classified, **then** each hit is removed or documented by repository-relative location, owner and reason, without reproducing private paths. The shared exit checks the new binding and rejects tampering.

## Boundaries

Do not relabel examples, expose private evidence, lower floors or claim a new measurement. No blanket replacements inside signed/frozen records. Do not rename a historical hash as if it were a current pin.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure.md`, R2 and Constraints.
- evidence contract — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation-retrospective.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md`.

## Notes

- Decision (operator, 2026-12-10): the deliberate re-freeze covers five affected versions; Hello v2 is unchanged. At `b428daae` the six packets have no binding in `tests/corpora/MANIFEST.toml` or xtask. Update the actual bindings and preserve both historical Orchestrator run identities. The [implementation plan](story-frozen-packet-hygiene-plan.md) records the digest ledger, floor readers and tracked-file inventory.
