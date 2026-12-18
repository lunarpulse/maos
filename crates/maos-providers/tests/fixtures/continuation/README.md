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

## Shape and byte rules

- `first_reply.json` is the primary reply of the selected model, `claude-haiku-5-5`:
  its documented default display omits thinking text, so the `thinking` block has an
  empty `thinking` string and a placeholder signature. `second_request_body*.json`
  are its byte goldens.
- `first_reply_visible_thinking.json` and `second_request_body_visible_thinking.json`
  are a separately labeled parser stress pair: a `thinking` block with visible prose, a
  shape the selected model does not produce by default. They are pinned by SHA-256 in
  `continuation_s8.rs`, and the primary pair is that pair with the visible string
  replaced by an empty one (the test derives it by that replacement and compares).
- `first_reply_noncanonical.json` carries its `content` array with extra whitespace, a
  newline, a different member order, `\u` escapes and an integer beyond `u64`
  (`18446744073709551617`). `second_request_body_noncanonical.json` is the request that
  must contain that array byte for byte; it is the primary second request with the array
  text substituted by an independent script.

## Vendor fixtures: `openai/`, `gemini/`, `kimi/`

Documented-shape synthetics, NOT vendor captures, built from
`_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/` (the OpenAI Responses,
Gemini Developer API and Kimi Chat Completions notes, retrieved 2026-12-18). No live validation
of any kind is claimed.

- Every signature, ciphertext, id and text is a placeholder (`SYNTHETIC-PLACEHOLDER-...-NOT-A-VENDOR-VALUE`,
  `*_synthetic_*`): no model produced them and no vendor would accept them. A reply here does not prove
  that the model emits reasoning, a signature or this call; replies without them have their own files.
- `first_reply.json` and `final_reply.json` are what a driver is fed; compact JSON with sorted keys.
  `*_request_body*.json` are byte goldens of what the driver must send, written by an independent
  script, not by the driver, and compared as bytes.
- `first_reply_noncanonical.json` carries the artifact with extra whitespace, a newline, a different
  member order, `\u` escapes, an exponent and an integer beyond `u64` (`18446744073709551617`) in a
  member the driver never reads. The artifact's exact text is `output_noncanonical.txt`,
  `content_noncanonical.txt` or `message_noncanonical.txt`; `second_request_body_noncanonical.json` is the
  request that must contain it byte for byte (OpenAI: the items between the array brackets).
- The model, output cap, tool and question match what the native tracer sends. None of these wires has a
  documented place for a system prompt in the reviewed notes, so none of the requests carries one.
- OpenAI: `gpt-6-sol` through `POST /v1/responses`, `store:false`, no response id, `tool_choice:"auto"`,
  `include:["reasoning.encrypted_content"]`; `first_reply_no_reasoning.json` shows that no reasoning item is required.
- Gemini: `gemini-3.5-flash-lite` through the Developer `v1beta` `generateContent`; the first function-call part
  carries a placeholder `thoughtSignature`; `final_reply.json` carries a final signature and
  `final_reply_no_signature.json` shows none is required.
- Kimi: `kimi-k3.1-pro` through `POST /v1/chat/completions`; `first_reply_no_reasoning.json` has a null
  `content` and no `reasoning_content`.

`vendor_default_wire_before_34_2.txt` is not a fixture of these replies: it is the capture of the default
(no continuation) request body of every vendor, taken on the unchanged drivers, pinned by SHA-256 in
`continuation_s8/vendor_artifacts.rs`, and never edited.
