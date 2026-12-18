# Tool-turn fixtures: documented-shape synthetics, not vendor captures

Every JSON file here is hand-built from the shapes documented in
`_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/anthropic-tool-turn-wire-2026-12-18.md`
(Anthropic Messages client tools, `anthropic-version: 2026-10-21`). They were
NOT captured from the vendor, and no live validation of any kind is claimed.

- `thinking.signature` and `redacted_thinking.data` are opaque placeholders
  (`SYNTHETIC-PLACEHOLDER-...-NOT-A-VENDOR-VALUE`), not signatures any model
  produced, and the vendor would not accept them.
- Replies (`first_reply*.json`, `final_reply.json`) are what the driver is fed.
  They do not prove that `claude-haiku-5-5` emits thinking blocks, redacted
  thinking or this tool call; a reply without thinking is equally valid and has
  its own fixture.
- Request bodies (`*_request_body*.json`) are byte goldens of what the driver
  must send: compact JSON with sorted keys, no trailing newline, written by an
  independent script, not by the driver. Files are compared as bytes.
- The model, `max_tokens`, `auto` tool choice, the system prompt, the question
  and the single `list_events` tool match what the native tracer sends through
  `InferencePort::complete`. The body has no `thinking` field: on a tool turn the
  model keeps its own thinking, and the `disabled` switch a single-turn request
  sends by default is not sent.
