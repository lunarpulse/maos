---
title: "Ship a pilot catalog bound to the qualified prompt and model"
ticket: 2
status: done
---

## Operator acceptance

Decision (2026-12-19): the operator asked to deliver the pilot catalog as part of the go decision in story 3.1, and the story is marked done on the evidence below.

- Landed change: [PR #77](https://github.com/lunarpulse/maos/pull/77), merge `817856278b0b3a00ab847715b346865b5558d65b`, merged at `2026-12-19T17:53:13Z`.
- Exact-head proof: [hosted discipline run 50508922354](https://github.com/lunarpulse/maos/actions/runs/50508922354) concluded `success` on `23ba4dd8af04fe2dd6e5348cc5f53e2abc59ec08`; `aggregate`, `workspace-test-suite`, `cargo-deny` and `release-ready` passed and `macos-check` was skipped.
- Local checks before the push: `workflow_pilot_catalog_cli` 4 passed; planted failures (one prompt character, the model pin, the provider pin) each turned the binding test red and were restored; `workflow_cli` 1, `workflow_evidence_cli` 4 and the scorer unit tests 30 passed; `cargo fmt --check`, `cargo metadata --locked` and twelve xtask gates exited 0. The zero-call assertions count `inference.call` audit rows, and the same query returned 1 row after one replayed inference run, so it is not vacuous.
- Review: one independent read-only reviewer reported two medium findings (zero-call assertions) and two README findings; all four were fixed before the push.
- Not claimed: the separate `multi-provider` workflow still fails on the base branch with the `TokenUsage.reasoning_tokens` compile error, so not every repository workflow is green. The README example was not executed against the Anthropic API in this story; the evaluation runs used the same catalog substitutions through the frozen runner.
