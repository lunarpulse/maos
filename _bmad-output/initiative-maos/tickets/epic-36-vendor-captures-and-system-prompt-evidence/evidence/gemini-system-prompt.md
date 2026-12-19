# Gemini system-instruction continuation evidence

**Scope:** REST `POST /v1beta/models/{model}:generateContent`, function calls and thought signatures; not the separate Interactions API. Exact repository pin: `gemini-3.5-flash-lite` (`xtask/model-profiles.toml`). Its [model card](https://aistudio.google.com/docs/models/gemini-3.5-flash-lite) lists function calling, thinking and context caching as supported; it does not settle system-instruction mutation and signature validity. All vendor pages were read 2026-12-19; no live call.

**Reading the table:** Each `generic` scope is API guidance, not an exact-pin acceptance guarantee. Evidence classifications are quote, inference, or not found; supported refers only to the row's precise claim. `N/A` is used only where no prompt transition applies. Reviewer finding for every row: self-check by Amelia362 on 2026-12-19, quote/scope checked or gap retained; independent review pending orchestrator.

| ID | Atomic question / claim | Slot; transition | API / model scope | Classification; evidence, retrieved 2026-12-19 | Status | Reviewer finding |
|---|---|---|---|---|---|---|
| G-01 | Where is the system instruction? | systemInstruction; initial | v1beta generateContent, generic | quote: “Optional. Developer set system instruction(s). Currently, text only.” [Request reference](https://aistudio.google.com/api-reference/generate-content/generate-content) | supported | Slot schema, not transition permission. |
| G-02 | What is sent in multi-turn contents? | contents; unchanged | v1beta generateContent, generic | quote: “this is a repeated field that contains the conversation history and the latest request.” [Request reference](https://aistudio.google.com/api-reference/generate-content/generate-content) | supported | Does not state systemInstruction is in contents. |
| G-03 | How should returned signatures be replayed? | N/A; continuation artifact | generateContent thinking models, generic | quote: “you should pass it back exactly as received when sending the conversation history in the next turn.” [Thought signatures](https://aistudio.google.com/docs/thought-signatures?generate-content=true) | supported | General rule, not success guarantee. |
| G-04 | What happens if signatures are omitted in function calling? | N/A; continuation artifact | generateContent Gemini 3 and 4 models | quote: “you must pass back thought signatures during function calling, otherwise you will get a validation error” [Thought signatures](https://aistudio.google.com/docs/thought-signatures?generate-content=true) | supported | Series-level statement; not proof a prompt change is valid. |
| G-05 | Must unchanged systemInstruction be resent at every function continuation? | systemInstruction; resend | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | Separate field in G-01 does not establish inheritance or resend contract. |
| G-06 | Does unchanged systemInstruction preserve signed artifact validity? | systemInstruction; unchanged | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | G-03/G-04 do not establish this composite transition. |
| G-07 | Does changing systemInstruction preserve or invalidate signatures? | systemInstruction; changed | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | Maintain binding. |
| G-08 | Does removing systemInstruction preserve or invalidate signatures? | systemInstruction; removed | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | Optional schema does not prove changed continuation. |
| G-09 | Does optional initial slot prove mutation is safe? | systemInstruction; changed | v1beta, pin `gemini-3.5-flash-lite` | inference: G-01 defines a field; G-03–G-04 concern signature replay, not signature validity after mutation. The former therefore cannot establish the latter. | unknown | Not vendor text or permission. |
| G-10 | Are implicit cache savings guaranteed? | systemInstruction; unchanged | generic caching guidance | quote: “Implicit caching is opportunistic and offers no guaranteed retention window or cost savings.” [Caching](https://aistudio.google.com/docs/caching?api=generateContent) | supported | No exact-pin hit inferred. |
| G-11 | What condition is described for cached-input billing? | N/A; cache/billing | generic Gemini 2.5 and newer | quote: “When a request matches a cached prefix above the model's token floor, the API bills those tokens at the cached input rate.” [Caching](https://aistudio.google.com/docs/caching?api=generateContent) | supported | Floor/price for this exact pin not established by this row. |

## Not found

Not found is not proof of absence. Searched `site:ai.google.dev gemini systemInstruction thoughtSignature change system prompt function calling`, `site:ai.google.dev generateContent system instruction resend thought signature invalid`, and `site:ai.google.dev gemini caching system instruction prefix`; read [request reference](https://aistudio.google.com/api-reference/generate-content/generate-content), [signature guide](https://aistudio.google.com/docs/thought-signatures?generate-content=true), [function calling](https://aistudio.google.com/docs/function-calling?generate-content=true), [caching](https://aistudio.google.com/docs/caching?api=generateContent), and the [pin card](https://aistudio.google.com/docs/models/gemini-3.5-flash-lite). G-05–G-08 remain gaps; no contradiction between signature replay rules and optional slot was found, because neither addresses changed-prompt validity. The cited cache text gives no particular hit or request bill; the exact pin's applicable cache floor and pricing under these conditions were not established here.

## Decision boundary

For `gemini-3.5-flash-lite`, v1beta `generateContent` with function-call signatures:

| Slot | Initial | Unchanged and resend | Changed | Removed | Artifact validity |
|---|---|---|---|---|---|
| `systemInstruction` | Generic optional text field G-01; pin-specific composite unknown | resend obligation unknown G-05; replay signature as received G-03/G-04; overall validity unknown G-06 | refuse/unknown G-07 | refuse/unknown G-08 | unchanged, changed, removed unknown G-06–G-08 |

36.3 may consume only supported rows for their stated scope; these do not authorize lifting refusal or unchanged binding. Independent reviewer identity/date/findings/disposition: **pending orchestrator**; self-review is not independent review.
