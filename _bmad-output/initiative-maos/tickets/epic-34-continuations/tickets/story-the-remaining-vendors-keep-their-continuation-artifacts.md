---
id: 2
type: story
title: "The remaining vendors keep their continuation artifacts"
parent: epic-34-continuations
covers: ["R2"]
after: [1, "33.1", "33.2", "33.3"]
refined: true
hitl: false
risk: medium
---

# The remaining vendors keep their continuation artifacts

## Description

The native tool-turn tracer carries the remaining documented vendor artifacts through the inference port without exposing or reusing them across owners. This extends the accepted first-turn contract, not vendor account claims or a live signature validation.

## Acceptance criteria

1. **Evidence and zero-kernel gate (R2).** Given the measured baseline and the reviewed notes, when implementation starts, then inventory every numbered row, detail and `Not found` in each applicable note against each admitted wire shape and pin; quote its specific note row beside each new vendor fact in a profile or driver, with source URL and `verified = "2026-12-18"` for profile facts. Unknown version, shape, endpoint, unsupported setting or missing required evidence is refused locally with a fixed typed outcome before transport; do not invent vendor failure statuses or account guarantees. Stop before production edits if any kernel source change is necessary; state the precise reason. Capture and commit SHA-256-pinned before-goldens for all currently admitted affected default bodies before changing the wire.

2. **Anthropic regression (R2).** Given the accepted first tool turn, when its signed, redacted or absent thinking and parallel calls are exercised, then retain its original raw content bytes and order, match every result, and preserve all 34.1 binding, replay, limit and refusal behavior. A second tool round remains a typed `ToolLoop` refusal; no new multi-round behavior or thinking mode is admitted. Run the first story's relevant exits and verify the selected 2026-10-21 version; do not extrapolate between versions.

3. **OpenAI Responses (R2).** Given the three declared Sol pins on non-streaming REST Responses v1 and a documented-shape function turn, when the tracer calls and resumes, then use `store:false`, original input plus all original ordered output items (including encrypted reasoning when present) unchanged, followed by matched `function_call_output` items. Use `auto`, no ID chaining or WebSockets, and support bounded parallel calls with matched IDs in documented example order; missing, duplicate, mismatched, reordered, unsupported or malformed items are refused. Do not require a reasoning item where none was returned. Only documented schema forms are admitted; reject unsupported tool schemas before POST. Incomplete/capped replies are not completed turns. Preserve the exact raw output-item bytes, not a reconstructed summary. Generic documentation supports these pins but is not a live validation; no 6.2 prefix-removal behavior, HTTP error, cryptographic scope or universal ID-chain failure is claimed.

4. **Gemini Developer API (R2).** Given `gemini-3.5-flash-lite` on Developer v1beta `generateContent`, when the tracer resumes a documented function turn, then preserve the entire original model content and ordered parts as raw bytes, including every `thoughtSignature`, followed by user function responses matching each exact call ID and name. Require the current-step signature on the first function-call part, keep parallel calls before results, and never decode the opaque string. An absent required signature, interleaving, malformed call or missing/mismatched result is refused. Preserve any final signature when returned, without asserting one always exists. The Vertex project, model-tier and silent-omission statements are not Developer API guarantees; no Vertex endpoint or cross-model/key compatibility is admitted.

5. **Kimi (R2).** Given `kimi-k3.1-pro` on Moonshot non-streaming Chat Completions, when the tracer resumes a function turn, then send the complete original assistant message byte-for-byte, including nullable or absent `reasoning_content`, content and all tool calls, followed by one matched tool message per call. Use `auto`, bound parallel calls, reject bad IDs/counts and capped replies; never assume reasoning or empty content always occurs, nor claim omission causes a specific vendor status. Other Kimi pins and compatible endpoints are refused. Ollama has no admitted artifact kind: any continuation receives a typed unsupported refusal before transport; ordinary Ollama requests remain served.

6. **Isolation, staging and limits (R2).** Given each admitted kind and the 34.1 host-authenticated owner, token-derived PID and per-driver unpredictable credential generation, when principal, task, PID, credential generation, canonical prefix, system, ordered tools, provider, endpoint, model, resolved thinking or API version changes or cannot be resolved, then drop the held artifact, publish a sanitized drop and fail the dependent turn before reservation and POST, never silently start fresh. Independently vary each binding; prove cross-principal/task refusal for every kind and credential rotation with deliberately colliding rate fingerprints. Recheck authority before each operation and resumed request. Stage response outcomes until the returned model exactly matches the requested served pin; missing/mismatched model exposes no handle or untrusted model in a frame while retaining usage and fixed classification. Apply the existing per-turn bounds (64 blocks/items, 8 calls, 16 KiB arguments per call, 1 MiB artifact, 32 KiB per result, 256 KiB total results), refuse an over-limit reply before executing any operation, and test boundary and over-limit cases. These are local limits, not vendor limits.

7. **All guards and secrecy (R2).** Given any live driver, fallback, recording, fixture or cassette replay path, when an invalid or unsupported continuation is supplied, then `prepare -> check_intent -> reserve` applies, with typed refusal and zero transport POSTs. Test `complete`, `check_intent`, `check_recording`, and `complete_recorded` wherever implemented; cassette recording remains unsupported. Budget-spy cases must demonstrably reach the driver's refusal rather than a cap-liability pre-emption, and leave ledger, cursor and spend unchanged. Plant distinct secret markers in credentials, artifact, model, prompt, system, tools, arguments, results and vendor rejection text; scan prompt, errors, journal, attribution, logs, `Debug`, replay and reports, proving no marker leaks except intended request wire. Comments and diagnostics contain no ticket references, chronology, model IDs, credentials, untrusted strings, artifact bytes or result bytes; rejection retains only status and validated retry delay with fixed text.

8. **Digest-only replay and unchanged bytes (R2).** Given each artifact kind, when replay consumes a turn, then evidence contains only kind, digest and length for the artifact, never bytes, credential or live handle; owner, provider, PID and plan bind the bounded in-memory record. Changed digest, plan or owner refuses without advancing; an already-answered context does not advance; synthetic replay-only handles refuse before live reservation or transport. Preserve incomplete/refused billable outcomes and bounded retention. Existing cassette and Spirit archive bytes remain identical. Compare before-goldens and post-change default non-continuation bytes for every vendor including the 31.4/33.1/33.2/33.3 goldens. Derive each new after-golden from a named before-golden by an explicit documented delta, preserve and verify SHA-256 of both, and prove raw response slices with whitespace, escape, key-order and large-integer cases.

9. **Coverage and provenance (R2).** Given all declared profiles, when the complete runtime capability table is compared to the flattened profile declaration, then assert exhaustive equality including unsupported combinations, every shipped live pin remains served, and live evaluation reports observed provenance and refuses unservable configuration before paid steps. Search every consumer of each new enum/outcome variant, document exhaustive handling and prove zero kernel match arms. Documented-shape synthetic fixtures are explicitly labeled not vendor captures. Plant a red for each new test's consumer-visible fix, including raw byte alteration, wrong ordering, each binding class, model staging, replay synthetic handle, guard order, secrecy and limits; record red test and restoration. Every named verification filter runs at least one test.

10. **System prompt scope (R2, narrowed, operator ratification).** Given a tool turn on OpenAI Responses, Gemini or Kimi, when the request carries a system prompt, then the turn is refused `malformed` before any reservation or transport and the prompt reaches no wire: no reviewed note documents where a system prompt goes on these three tool turns (Responses `instructions`, Gemini `systemInstruction` and a Kimi leading `system` message are named by none), so the story does not deliver system prompts on them. Anthropic keeps carrying its system prompt as in 34.1. The system prompt remains a binding component wherever it is carried. Lifting the refusal needs a reviewed note row per wire, a byte test of the first and resumed request, and the system digest in the binding; this narrowing is a ratification item for the operator, not a delivered capability.

## Boundaries

- One tool round per vendor, including bounded parallel calls; repeated tool requests after results are refused. No streaming, live vendor call or spend, Butler adoption, cassette schema/recording change, WIT, dependency, feature or CI change. No cross-vendor conversion or general model-family compatibility inference.
- Kernel forecast **0 lines**: existing request sidecar and tracer carry the feature; a required kernel edit is a hard stop, not an exception. Kernel baseline is 29,349 lines / 89 files at 34.1 acceptance; remeasure at build start.
- Tools and results reach the provider outside the journaled prompt, as in 34.1, and so does the system prompt on Anthropic only (acceptance criterion 10); digest-only replay is not a full audit transcript, and for OpenAI, Gemini and Kimi the widened gap is the tool definitions and results, for which no effective-request digest or operation label is recorded (accepted limit, see the plan's review round). Synthetic signatures/ciphertexts cannot prove vendor acceptance.
- Size **L**, medium risk: four provider surfaces plus cross-cutting confidentiality. Build in ordered, independently green boundaries: evidence/goldens and Anthropic regression; OpenAI; Gemini; Kimi/Ollama; cross-vendor isolation/replay/parity. If a safe run cannot finish, stop at a clean boundary with the story not built; do not narrow acceptance or split without a separate store decision. Medium-risk checkpoint is `built`, not done.
- Hard stops: required kernel change (give exact reason); contradiction between reviewed evidence and required projection; inability to preserve actual returned bytes unambiguously without a new dependency/feature; inability to authenticate host owner or preserve all shipped pins. Do not spend or silently relax a stop.

## Verification exits

Each proposed new filter is a required test to be implemented and registered below; every command must report at least one executed test. Existing unfiltered test targets also must execute at least one test. Capture counts and planted-red evidence in the build plan; cargo's zero-match success is failure.

```sh
cargo test --locked --offline -p maos-providers --test continuation_s8 vendor_artifacts
cargo test --locked --offline -p maos-providers --test continuation_s8 tool_turn_round_trip
cargo test --locked --offline -p maos-providers --test continuation_s8 binding_mismatch_is_recorded
cargo test --locked --offline -p maos-bin --test continuation_replay_s8
cargo test --locked --offline -p maos-bin --test continuation_isolation_s8
cargo test --locked --offline -p maos-providers --lib fixture_replay
cargo test --locked --offline -p maos-domain --lib continuation
cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4
cargo test --locked --offline -p maos-bin --test operator_plane_24 a_continuation_the_driver_refuses
cargo test --locked --offline -p maos-bin --test operator_plane_24 a_cassette_provider_refuses
cargo test --locked --offline -p maos-bin --features fixture_replay --test operator_plane_24 a_fixture_replay_provider_refuses_a_continuation_before_a_reservation
cargo test --locked --offline -p maos-bin --test cohort_daemon_smoke_13_5c composition_root_does_not_seed_manifest_scopes
cargo test --locked --offline -p maos-providers --lib tool_turn
cargo test --locked --offline -p maos-providers --test model_profiles_s3a an_exact_overlay_cannot_change_the_continuation
cargo test --locked --offline -p xtask --test model_profile_steward_s9
cargo test --locked --offline -p xtask --test model_profile_diff_s3c
cargo run --locked --offline -p xtask -- check-kernel-baseline
```

`vendor_artifacts` is the new grouped filter: it must include at least one independently failing test for each OpenAI, Gemini, Kimi and Ollama case and all criteria not covered by the existing targets. Existing replay, isolation, parity and guard targets must gain per-kind cases; test counts are observed at build, not guessed. Kernel baseline command is a measurement, not a test filter.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations.md`, R2 and Constraints.
- accepted contract — `_bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-first-tool-turn-keeps-its-continuation-state.md` and its `-plan.md`, especially Review fix round and deferred audit limitation.
- evidence — `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/openai-responses-continuation-2026-12-18.md`, rows 1–7, Details, Not found; `gemini-signed-parts-2026-12-18.md`, rows 1–7, Protocol details, Not found; `kimi-assistant-message-continuation-2026-12-18.md`, rows 1–6, Details, Ollama profile note, Not found; `anthropic-tool-turn-wire-2026-12-18.md`, rows 1–6, Details, Not found.
- evidence — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/openai-responses-wire-2026-12-18.md`, inventory and Not found.

## Notes

All D-rows are operator-delegated rulings on 2026-12-18; any steward decision row uses approver `operator-delegated (orchestrator ruling, operator instruction 2026-12-18)` and is subject to operator ratification.

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | Admit exact documented pins and API surfaces in ACs 2–5; otherwise refuse. | Version-specific prefix and error behavior is incomplete; generic protocol is not a cross-version guarantee. |
| D2 | Anthropic stays one round; include parallel calls, not a second round. | 34.1 already carries its thinking artifacts; its binding does not carry earlier round history. |
| D3 | OpenAI uses full output history on stateless HTTP, not response IDs; encrypted content is opaque and optional when not returned. | Note rows 2–4 establish the documented route, not universal ID failure. |
| D4 | Gemini Developer only, first-call signature required; never apply Vertex rules to Developer. | Documentation scopes these claims differently. |
| D5 | Kimi preserves the whole message; Ollama refuses. | The former is documented for the exact pin; the latter's declared pin has no documented artifact requirement. |
| D6 | Bind host identity and generation, not vendor account identity; exact local match drops and refuses. | Neither fingerprint nor public vendor docs establish account/key relationships. |
| D7 | Apply the 34.1 bounds and one-round tracer to each kind. | Bounded processing prevents amplification without claiming vendor limits. |
| D8 | Retain L-sized story, ordered at clean vendor boundaries and built checkpoint. | Shared contract must be verified across all kinds; no unattended partial completion. |
| D9 | Use synthetic fixtures, strict raw bytes, digest-only owner-bound replay, no live spend. | No signed vendor capture or paid evaluation is authorized. |
| D10 | Exact returned-model matching is conservative local policy. | Vendor sources do not guarantee literal echo; a mismatch must not mint a handle. |
| D11 | A system prompt on an OpenAI, Gemini or Kimi tool turn is refused, not projected (acceptance criterion 10). | None of the four evidence notes quotes a wire slot for it; guessing one would send an unreviewed request. Operator ratification item. |

**Measured baseline at d676611f:** `crates/maos-domain/src/ports/continuation.rs:25-39,94-110,125-169,252-295,364-374` has one Anthropic kind, limits, generation, host owner, held/replay-only handles and outcome; `ports/inference.rs:57,339-345` holds the sidecar. `crates/maos-providers/src/anthropic.rs:195-283` and `anthropic_tool_turn.rs:31-36,326-416,472-519,559-606` implement vetting, raw projection and staged outcome. `openai.rs:157-165,222-274,296-307,329-332,477-515` has Responses for Sol and shared Kimi Chat but only single prompt bodies; no function wire or `reasoning_content` handling exists. `gemini.rs:87,123-160,174-179,202-231` has Developer single-text parts but no function/signature wire. `ollama.rs:106-144,167-178` has single-message chat and refuses continuations. `fixture_replay.rs:43-53` and `crates/maos-bin/src/cassette_replay.rs:36-41,468-469,588-592,789-790,821-842` refuse them. `continuation_replay.rs:30-32,216-224,268-301` has bounded digest replay; `continuation_tracer.rs:61-62,219-284` is the native consumer; `budget_control.rs:255-258,619-635` places preflight before reservation. Profiles: `xtask/model-profiles.toml:27-28,250-260`. The accepted plan's Review fix round supersedes its earlier reserialization deferral.

## Operator ratification (2026-12-18)

D11 and acceptance criterion 10 (the system-prompt refusal on the OpenAI, Gemini and Kimi tool turns) are ratified by the operator, Myoungki Jung. See the plan's `## Operator ratification`.
