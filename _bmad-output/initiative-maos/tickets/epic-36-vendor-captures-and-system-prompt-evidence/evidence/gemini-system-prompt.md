# Gemini system-instruction continuation evidence

**Scope:** REST `POST /v1beta/models/{model}:generateContent`, function calls and thought signatures; not the separate Interactions API. Exact repository pin: `gemini-3.5-flash-lite` (`xtask/model-profiles.toml`); model identity is documented in G-14, not evidence of system-instruction mutation validity. All vendor pages were read 2026-12-19; no live call.

**Reading the table:** Each `generic` scope is API guidance, not an exact-pin acceptance guarantee. Evidence classifications are quote, inference, or not found; supported refers only to the row's precise claim. `N/A` is used only where no prompt transition applies. Reviewer finding for every row: self-check by Amelia362 on 2026-12-19, quote/scope checked or gap retained; independent review round 1 disposition is below.

| ID | Atomic question / claim | Slot; transition | API / model scope | Classification; evidence, retrieved 2026-12-19 | Status | Reviewer finding |
|---|---|---|---|---|---|---|
| G-01 | Where is the system instruction? | systemInstruction; initial | v1beta generateContent, generic | quote: “Optional. Developer set system instruction(s). Currently, text only.” [Request reference](https://aistudio.google.com/api-reference/generate-content/generate-content) | supported | Slot schema, not transition permission. |
| G-02 | What is sent in multi-turn contents? | contents; unchanged | v1beta generateContent, generic | quote: “this is a repeated field that contains the conversation history and the latest request.” [Request reference](https://aistudio.google.com/api-reference/generate-content/generate-content) | supported | Does not state systemInstruction is in contents. |
| G-03 | How should returned signatures be replayed? | N/A; continuation artifact | generateContent thinking models, generic | quote: “you should pass it back exactly as received when sending the conversation history in the next turn.” [Thought signatures](https://aistudio.google.com/docs/thought-signatures?generate-content=true) | supported | General rule, not success guarantee. |
| G-04 | What missing signature causes a 400? | N/A; continuation artifact | generateContent Gemini 3 and 4, current turn | quote: “If you omit a `thought_signature` for the first `functionCall` part in any step of the current turn, the request will fail with a 400 error.” [Thought signatures](https://aistudio.google.com/docs/thought-signatures?generate-content=true#function-calling) | supported | Only first call part per step within current turn; see G-15/G-16. |
| G-05 | Must unchanged systemInstruction be resent at every function continuation? | systemInstruction; resend | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | Separate field in G-01 does not establish inheritance or resend contract. |
| G-06 | Does unchanged systemInstruction preserve signed artifact validity? | systemInstruction; unchanged | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | G-03/G-04 do not establish this composite transition. |
| G-07 | Does changing systemInstruction preserve or invalidate signatures? | systemInstruction; changed | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | Maintain binding. |
| G-08 | Does removing systemInstruction preserve or invalidate signatures? | systemInstruction; removed | v1beta, pin `gemini-3.5-flash-lite` | not found: sources and queries below | unknown | Optional schema does not prove changed continuation. |
| G-09 | Does optional initial slot prove mutation is safe? | systemInstruction; changed | v1beta, pin `gemini-3.5-flash-lite` | inference: G-01 defines a field; G-03–G-04 concern signature replay, not signature validity after mutation. The former therefore cannot establish the latter. | unknown | Not vendor text or permission. |
| G-10 | Are implicit cache savings guaranteed? | systemInstruction; unchanged | generic caching guidance | quote: “Implicit caching is opportunistic and offers no guaranteed retention window or cost savings.” [Caching](https://aistudio.google.com/docs/caching?api=generateContent) | supported | No exact-pin hit inferred. |
| G-11 | What condition is described for cached-input billing? | N/A; cache/billing | generic Gemini 2.5 and newer | quote: “When a request matches a cached prefix above the model's token floor, the API bills those tokens at the cached input rate.” [Caching](https://aistudio.google.com/docs/caching?api=generateContent) | supported | Floor/price for this exact pin not established by this row. |
| G-12 | What is the Standard paid context-cache rate for the pin? | N/A; cache/billing | `gemini-3.5-flash-lite`, Standard paid, per 1M tokens USD | quote: `Context caching price` / `$0.03` [Pricing](https://aistudio.google.com/docs/pricing#gemini-3.5-flash-lite) | supported | Table cells; conditional on cached tokens, not a guaranteed hit or total bill; series floor guidance G-17. |
| G-13 | What implicit minimum is listed for a Gemini 3 model? | N/A; cache/billing | `gemini-3.1-pro-preview`, not the repository pin | quote: `Gemini 3.1 Pro Preview` / `4,096` [Caching](https://aistudio.google.com/docs/caching?generate-content=true#implicit-caching) | supported | Table cells: minimum input tokens for that model; G-17 separately records series guidance, not a pin-specific measurement. |
| G-14 | What exact model code does the card identify? | N/A; model identity | `gemini-3.5-flash-lite` | quote: `Model code` / `gemini-3.5-flash-lite` [Model card](https://aistudio.google.com/docs/models/gemini-3.5-flash-lite) | supported | Table cells; not a continuation guarantee. |
| G-15 | Are previous turns signature-validated? | N/A; continuation artifact | generateContent Gemini 3 and 4 | quote: “Only current turn is required; we don't validate on previous turns” [Thought signatures](https://aistudio.google.com/docs/thought-signatures?generate-content=true#function-calling) | supported | Negative vendor statement is scoped to signature validation here. |
| G-16 | Do subsequent parallel function-call parts carry signatures? | N/A; continuation artifact | generateContent Gemini 3 and 4, parallel calls in one response | quote: “Subsequent `functionCall` parts in the same response will **not** contain a signature.” [Thought signatures](https://aistudio.google.com/docs/thought-signatures?generate-content=true#function-calling) | supported | Do not reject valid later parallel parts for lacking one. |
| G-17 | What minimum input floor does Google give for Gemini 3 models? | N/A; implicit cache/billing | Gemini 3 series guidance; not a pin-specific measurement | quote: “Requests need at least 4,096 input tokens on Gemini 4 and Gemini 3 models, or 2,048 tokens on Gemini 2.5 models.” [Caching](https://aistudio.google.com/docs/caching?api=generateContent) | supported | Series-level guidance; no actual cache hit or exact-pin measurement established. |

## Not found

Not found is not proof of absence. Searched `site:ai.google.dev gemini systemInstruction thoughtSignature change system prompt function calling`, `site:ai.google.dev generateContent system instruction resend thought signature invalid`, and `site:ai.google.dev gemini caching system instruction prefix`; read [request reference](https://aistudio.google.com/api-reference/generate-content/generate-content), [signature guide](https://aistudio.google.com/docs/thought-signatures?generate-content=true), [function calling](https://aistudio.google.com/docs/function-calling?generate-content=true), [caching](https://aistudio.google.com/docs/caching?generate-content=true), [pricing](https://aistudio.google.com/docs/pricing#gemini-3.5-flash-lite), and the [pin card](https://aistudio.google.com/docs/models/gemini-3.5-flash-lite). G-05–G-08 remain gaps; neither signature replay nor the optional slot addresses changed-prompt validity. G-12 is the conditional Standard paid rate, not a hit or total bill; G-13 is another model's floor, and G-17 is series-level guidance rather than a pin-specific measurement.

## Decision boundary

For `gemini-3.5-flash-lite`, v1beta `generateContent` with function-call signatures:

| Slot | Initial | Unchanged and resend | Changed | Removed | Artifact validity |
|---|---|---|---|---|---|
| `systemInstruction` | Generic optional text field G-01; pin-specific composite unknown | resend obligation unknown G-05; replay signature as received G-03/G-04; overall validity unknown G-06 | refuse/unknown G-07 | refuse/unknown G-08 | unchanged, changed, removed unknown G-06–G-08 |

36.3 may consume only supported rows for their stated scope; these do not authorize lifting refusal or unchanged binding.
 
## Independent review
 
Independent review round 1 by agent Review362 (2026-12-19): REJECT, findings dispositioned below.
 
Independent review round 2 by agent Review362 (2026-12-19): ACCEPT-WITH-FIXES; remaining fix applied in 69c5893f0385ad248baa380465a7eee934bab5e1; final orchestrator acceptance recorded.
 
- High G-04: narrowed 400 to missing first call part in a current-turn step; G-15 and G-16 separately document previous-turn and parallel-call limits.
- High AC6: reviewer identity, date, reject verdict and author dispositions recorded; no reviewer sign-off asserted.
- Medium cache/billing: G-12 records the exact-pin Standard paid rate; G-13 records the documented 3.1 Pro floor without extrapolating it to 3.5 Flash-Lite. Neither implies a hit.
- Medium AC4: removed unsourced capability paraphrase and added dated model-identity row G-14.
