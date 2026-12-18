---
id: 1
type: story
title: "The first tool turn keeps its continuation state"
parent: epic-34-continuations
covers: ["R1"]
after: ["32.1", "32.3", "33.3"]
refined: true
hitl: true
risk: high
---

# The first tool turn keeps its continuation state

## Description

A native tracer completes an Anthropic client-tool turn through the inference request and response path while keeping opaque state outside the logged prompt. Human acceptance is required for this high-risk confidentiality and isolation boundary.

## Acceptance criteria

1. **First: zero-kernel stop and evidence inventory (R1).** Given the reviewed evidence note below and the selected 2026-10-21 Messages contract, when work begins, then stop before production edits if the design requires any kernel source growth: a kernel exception is not delegated. Otherwise inventory note rows 1–6 and each “Details for a reviewed fixture” item against the implemented profile and request/response projection, citing each note row or detail in the verification record; stop for evidence only if the note contradicts the story. Any new vendor fact in `xtask/model-profiles.toml` carries the corresponding note source URL and `verified = "2026-12-18"`. Commit byte goldens of all currently admitted affected request bodies before changing the wire; after cutover, prove unrelated bodies byte-identical. For every declared model ID, compare the scoped projection against the full resolver; no unknown model is admitted.

2. **Native tool-turn tracer (R1).** Given a native tracer in `maos-bin` (`src/continuation_tracer.rs`) and an injected counting transport, when the real Anthropic driver receives a request through `InferencePort::complete` and asks for a read-only `list_events`-shaped operation, then the tracer actually executes that operation, submits the matched result through the same port, and receives the final answer. Assert both requests and the real operation, not merely a driver call or a fabricated continuation. Select the profile default `claude-haiku-5-5` and the omitted-thinking shape admitted by 33.3, with `auto` tool choice; do not add explicit adaptive thinking, which 33.3 does not admit, or force a call and assume thinking exists. Use `anthropic-version: 2026-10-21` and omit `temperature`, `top_p` and `top_k`. The synthetic thinking/tool content follows the reviewed note's worked 2026-10-21 round-trip example, adapted to this model and operation; it does not prove the model actually emitted it. Preserve the complete assistant content unchanged in order, including signed thinking, redacted thinking, text and tool-use blocks; immediately follow it with one matching result per tool-use ID, results before any user text, and the same tools. Missing, duplicated, unmatched, reordered or unsupported blocks/results are malformed and refuse. A response without thinking is valid; an output-cap stop is not a completed tool turn. Test tool failure via `is_error` as well as success.

3. **Binding mismatch fails closed (R1).** Given an artifact bound to the exact canonical conversation prefix, system prompt, ordered tool definitions, provider, endpoint, model ID, resolved thinking setting, `anthropic-version`, credential generation, authenticated principal/Spirit and task/session owner, when any component changes or is absent, then discard the artifact, record a sanitized drop in `Applied`, and return a typed dependent-turn refusal; never silently start a fresh turn. Independently change each component and assert refusal through `check_intent` before any reservation or transport, for direct, fallback and recording entry points as applicable. Diagnostics never echo model IDs, credentials, artifact bytes or other untrusted strings. This is a stricter local policy: vendor documentation does not claim every model or setting change invalidates a signature.

4. **Isolation and secrecy (R1).** Given credential generations, authenticated owners and tasks, when state is reused, then only the original fully bound context can use it. Mint an unpredictable process-local generation when each actual driver credential is loaded; bind it to that driver instance, not to the 64-bit rate-bucket fingerprint. Replacement, rotation, missing authenticated ownership and restart invalidate handles. The ownership must come from a host-controlled authenticated context, never a caller-asserted PID or a cost-attribution fallback. Prove changed credential and cross-principal/task reuse are refused even with a deliberately colliding rate fingerprint. Artifact bytes and reusable handles never enter the kernel-logged prompt, errors, journals, attribution frame or logs; only cryptographic digest, kind and byte length may be recorded.

5. **Digest-only hermetic replay (R1).** Given tracer replay, when it consumes a continuation, then the replay evidence contains only kind, digest and byte length, not bytes, credentials or a live handle; changed digest or bound plan fails strict replay without advancing the cursor, and a replay-only synthetic handle is refused before live reservation or transport. Keep `continuation_replay_s8` offline and deterministic. This slice does not change cassette recording or schema, and does not rewrite committed v1/v2 cassettes: use an isolated in-memory metadata replay harness following 32.3's v2 digest conventions, and refuse continuation-bearing cassette recording rather than silently losing its binding. Any report fields are additive and scoped; check every new enum/outcome variant against all consumers and exhaustive matches.

6. **Fixtures and review (R1).** Given the note's documented shapes, when tests exercise the turn, then checked-in synthetic fixtures have opaque placeholder signatures and a header comment or README identifying them as documented-shape synthetics, not vendor captures; no live-vendor validation is claimed. Show planted failures for changed artifact order and binding, secret canary in the kernel prompt, synthetic live handle, and cross-principal/credential reuse. Every named verification filter executes at least one test. An independent reviewer traces authenticated ownership, artifact flow, refusal and persisted/logged outputs; human acceptance at the high-risk `done_checkpoint` is required. Comments and diagnostics contain no ticket references or chronology.

## Boundaries

- Butler adoption is a separate later ticket and is out of scope; the tracer itself must execute its read-only operation end to end. No Spirit, manifest, archive or cassette-schema change, live provider request, spend, streaming, new dependency, WIT or CI change.
- Forecast kernel source delta: **0 lines** against the 29,349-line baseline. No kernel exception is delegated. Preserve existing capability enforcement, accounting and unrelated wire bytes.
- The reviewed evidence is public documentation, not a signed live capture. Synthetic shape tests do not establish vendor acceptance of a signature or a real round trip.
- No claim that credential generations are vendor accounts, or that rotated credentials represent the same or different accounts.

## Verification exits

Each filter must run at least one test:

```sh
cargo test --locked --offline -p maos-providers --test continuation_s8 tool_turn_round_trip
cargo test --locked --offline -p maos-providers --test continuation_s8 binding_mismatch_is_recorded
cargo test --locked --offline -p maos-bin --test continuation_replay_s8
cargo test --locked --offline -p maos-bin --test continuation_isolation_s8
cargo test --locked --offline -p maos-providers --lib anthropic_tool_turn
cargo test --locked --offline -p maos-providers --lib fixture_replay
cargo test --locked --offline -p maos-domain --lib continuation
cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4
cargo test --locked --offline -p maos-bin --test operator_plane_24 a_continuation_the_driver_refuses
cargo test --locked --offline -p maos-bin --test operator_plane_24 a_cassette_provider_refuses
cargo test --locked --offline -p maos-bin --test cohort_daemon_smoke_13_5c composition_root_does_not_seed_manifest_scopes
cargo run --locked --offline -p xtask -- check-kernel-baseline
```

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations.md`, R1, Constraints and Preflight.
- reviewed vendor evidence — `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/anthropic-tool-turn-wire-2026-12-18.md`, retrieved 2026-12-18, rows 1–6, Details and Not found; citations there link the official vendor sources.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §5.6–5.7; the 64-bit fingerprint proposal and cassette rewrite are superseded here and by 32.3.
- HEAD code — `crates/maos-domain/src/ports/inference.rs:20-51,127-149,252-273,405-459`; `crates/maos-kernel-core/src/inference/mod.rs:263-275,304-314,336-345,370-389`; `crates/maos-providers/src/provider.rs:48-74`; `crates/maos-providers/src/anthropic.rs:18-77,136-165`; `crates/maos-bin/src/budget_control.rs:548-568`; `xtask/model-profiles.toml:6-10`.

## Notes

| Decision | Operator-delegated ruling, 2026-12-18 | Rationale |
|---|---|---|
| D1 | A native `maos-bin` tracer, Anthropic profile-default model, read-only `list_events`-shaped tool and counting transport are the first consumer. | Smallest authorized native path; Butler currently calls its calendar before inference, and its adoption is outside this slice. |
| D2 | Use documented-shape synthetic fixtures with placeholder signatures, not captures. | No live capture or spend is authorized; retain this validation limitation. |
| D3 | Drop and record the artifact and fail the dependent turn on any exact binding mismatch. | Model switching may silently drop unreadable thinking; changing thinking can silently degrade it. Neither is a universal signature-invalidity claim. |
| D4 | Bind a process-local random credential-generation identity and host-authenticated owner; restart invalidates it. | The driver's existing credential fingerprint is only a 64-bit rate-bucket key, and no stronger driver credential-generation identity was found at HEAD. |
| D5 | Keep artifacts outside prompt and durable records; cassette recording changes are out of scope and continuation recording refuses. | The kernel logs the prompt; in-memory digest-only replay proves the boundary without changing frozen cassettes. |
| D6 | Retain `hitl: true`, `done_checkpoint = true`, and the zero-kernel hard stop. | Independent human acceptance is necessary; no kernel exception is delegated. |

**Fail-closed inventory of the note's Not found items:** (1) No selected-model signed round-trip capture: accept only explicitly labeled synthetics in hermetic tests, never claim a live or signature-valid round trip; malformed or unverifiable live state must not be assumed valid. (2) No proof that basic tool wire is identical across API versions: use the reviewed 2026-10-21 worked example and note's documented client-tool rules only for this scoped tracer; refuse unknown versions or shapes rather than extrapolating from the 2023 reference. (3) No universal signature invalidation rule for model/thinking changes: compare the complete binding exactly, drop and refuse on change, and never infer that a vendor would necessarily reject it.

**Zero-kernel feasibility design:** `InferenceRequest` currently has one prompt and the kernel forwards the request while journaling only `req.prompt`; `InferenceResponse` returns text, stop reason, usage and attribution. Add an optional host-installed, opaque in-memory continuation context/response capture alongside the prompt in the domain request, shared across clones and redacted in `Debug`; it carries ordered original bytes and host-issued ownership, and supplies a separate capture for a sanitized `Applied` drop/refusal. The driver alone projects the original bytes into the provider wire; the tracer reads the response capture and drives the next port call. Avoid fabricating a model observation on a refused call. A fieldless typed refusal is exposed by the trusted tracer/host boundary via that capture; the existing provider/kernel error envelope may carry only a fixed sanitized failure, without adding an exhaustive `ProviderError`/`InferenceError` kernel match arm. All continuation-capable entry points must consume the capture and fail closed, never interpret that envelope as success. If authenticated ownership cannot be installed and verified by the host without adding a kernel arm/field, or if this typed contract requires an exhaustive kernel mapping, criterion 1 stops the build instead of weakening isolation or adding kernel lines.

- Prerequisites: 32.1 and 32.3 are accepted; 33.3 must be built, reviewed and accepted done first. This is the only remaining readiness gate: leave this story blocked until then, when the operator will mark it ready-for-dev. The zero-kernel condition remains a non-delegated implementation stop, not an outstanding evidence gate.
- Risk is high because continuation leakage or cross-owner reuse exposes opaque vendor state. Extra check: independent human traces both pre-reservation refusal and the kernel prompt/log boundary.
