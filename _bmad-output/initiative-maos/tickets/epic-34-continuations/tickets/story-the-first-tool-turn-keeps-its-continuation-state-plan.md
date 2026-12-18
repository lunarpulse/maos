---
title: "The first tool turn keeps its continuation state"
ticket: 1
status: blocked
blocked_at: "2026-12-17"
blocked_reason: "waiting on 33.3 to be built, reviewed and accepted done; then mark ready-for-dev"
---

## Auto Run Result

Status: blocked
Blocking condition: blocked on approved native tool-turn consumer and reviewed Anthropic tool wire

No production code, test, or evidence file was changed.

### Evidence inventory at HEAD 9ea92719

- `xtask/model-profiles.toml`: records only the Anthropic API version and `continuation = "opaque-blocks"`; no tool request, tool-result, identifier-matching or response-ordering specification.
- `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`: identifies ordered thinking and redacted-thinking blocks; contains no `tool_result` wire description.
- `crates/maos-providers/src/anthropic.rs`: the only `tool_use` mention is an inline response-parsing test body, not a reviewed fixture of a tool round trip.
- `crates/maos-domain/src/ports/inference.rs` takes a single prompt; no assistant/tool history type exists.
- `spirits/butler/src/lib.rs`: Butler performs its `list_events` MCP read before one text-only completion, so it is not an assistant-requested tool turn. No approved consumer that passes assistant/tool history through the port exists.

### What clears the block

1. An operator names and approves an existing MAOS-native consumer that carries an assistant/tool history through the inference port (with provider and actual tool operation), or changes the epic trigger/scope to authorize adding that behavior to Butler's `list_events`.
2. Checked-in, reviewed, version-specific Anthropic wire evidence and fixtures for the selected model/API: the continuation, tool call and result, matching identifiers and ordering.
3. This story's tracer and prerequisites are updated to match; 32.1 and 32.3 must also be built.
4. If no compliant design exists with zero kernel growth, a kernel/spec ruling is needed instead.
