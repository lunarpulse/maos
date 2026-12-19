# Kimi Chat system-message continuation evidence

**Scope:** `POST /v1/chat/completions`, function-tool loop, preserved complete assistant messages including `reasoning_content`; exact repository pin `kimi-k3.1-pro` (`xtask/model-profiles.toml`). The pin's schema identity and initial system role are documented in K-13. All vendor pages were read 2026-12-19. No credentials, paid call or live observation.

**Reading the table:** Generic means vendor Chat API guidance without an exact model-specific guarantee. Classification is quote, inference, or not found; supported is confined to the exact row. `N/A` applies only when no prompt transition is involved. Reviewer finding for every row: self-check by Amelia362, 2026-12-19, quote/scope checked or gap retained; independent review round 1 disposition is below.

| ID | Atomic question / claim | Slot; transition | API / model scope | Classification; evidence, retrieved 2026-12-19 | Status | Reviewer finding |
|---|---|---|---|---|---|---|
| K-01 | Does vendor show a system-role message? | system message; initial | Chat example, generic | quote: `"role": "system"` [Thinking models](https://platform.kimi.ai/docs/guide/use-thinking-models.md) | unknown | Example establishes a displayed example, not a universal rule or exact-pin continuation permission. |
| K-02 | Is Chat history server-retained? | messages; resend | Chat, generic | quote: “The Kimi API is stateless and does not retain conversation history.” [Chat](https://platform.kimi.ai/docs/api/chat.md) | supported | No claim that each system-message transition validates. |
| K-03 | What must be sent back for K3.1 multi-turn/tool calls? | assistant message; unchanged | Chat, `kimi-k3.1-pro` | quote: “pass the complete assistant message returned by the API back to `messages` as-is (including `reasoning_content`)” [Thinking models](https://platform.kimi.ai/docs/guide/use-thinking-models.md) | supported | Preserving assistant is distinct from system change. |
| K-04 | What does K3.1 always enable? | N/A; reasoning | Chat, `kimi-k3.1-pro` | quote: “reasoning and Preserved Thinking are always on” [Thinking models](https://platform.kimi.ai/docs/guide/use-thinking-models.md) | supported | Does not promise every response has reasoning_content. |
| K-05 | How does the vendor direct clients to build a tool continuation? | original messages, including any system message; unchanged/resend | Chat, generic | quote: “first append the complete assistant message from the response (including `reasoning_content` and `tool_calls`) unchanged to the original request's `messages`” [Chat](https://platform.kimi.ai/docs/api/chat.md) | supported | Prescribes the original messages as the base, not artifact validity with every system prompt or a model-specific guarantee. |
| K-06 | Does unchanged system message preserve assistant reasoning validity? | system message; unchanged | Chat, `kimi-k3.1-pro` | not found: sources and queries below | unknown | K-03 is assistant replay guidance, not composite acceptance. |
| K-07 | Does a changed system message preserve or invalidate reasoning_content? | system message; changed | Chat, `kimi-k3.1-pro` | not found: sources and queries below | unknown | No permission to change. |
| K-08 | Does removing system message preserve or invalidate reasoning_content? | system message; removed | Chat, `kimi-k3.1-pro` | not found: sources and queries below | unknown | No permission to remove. |
| K-09 | Is a fixed system prompt useful cache content? | system message; unchanged | Chat caching, generic | quote: “Put stable system prompts, tool definitions, reference material, and codebases at the front of the request.” [Caching](https://platform.kimi.ai/docs/guide/context-caching.md) | supported | Recommendation, not a guaranteed hit. |
| K-10 | What happens to reuse when a prefix changes? | system message; changed | Chat caching, generic | quote: “When any part of a prefix changes, the content after that position cannot be reused.” [Caching](https://platform.kimi.ai/docs/guide/context-caching.md) | supported | Cache reuse is separate from reasoning validity. |
| K-11 | How does the vendor compare cache-hit and cache-miss rates? | N/A; cache/billing | `kimi-k3.1-pro`, cache-hit portion | quote: “the cache-hit price is only **one-tenth** of the cache-miss price” [Caching](https://platform.kimi.ai/docs/guide/context-caching.md) | supported | Conditional rate comparison, no actual hit or total bill inferred. |
| K-12 | What TTL applies if cache options are omitted? | N/A; cache/billing | Chat cache-write-capable models, including `kimi-k3.1-pro` | quote: “When `prompt_cache_options` is omitted, the system uses the `5m` TTL by default” [Caching](https://platform.kimi.ai/docs/guide/context-caching.md); “Cache Write is supported by `kimi-k3.1-pro`” [Chat](https://platform.kimi.ai/docs/api/chat.md) | supported | No assertion that every prefix is cached. |
| K-13 | Does the exact pin's request schema include a system role? | system message; initial | Chat, `kimi-k3.1-pro` | quote: schema mapping `kimi-k3.1-pro: '#/components/schemas/KimiK31ProChatRequest'`; its `allOf` includes `- $ref: '#/components/schemas/KimiK3ChatRequestBase'`; base `messages` items include `$ref: '#/components/schemas/KimiK3Message'`; that schema's `oneOf` includes `- $ref: '#/components/schemas/Message'`; `Message` has `role` enum `- system`. [Chat schema](https://platform.kimi.ai/docs/api/chat.md) | supported | Schema placement only, not acceptance of any opaque-state transition. |

## Not found

Not found is not proof of absence. Searched `site:platform.moonshot.ai system message change reasoning_content tool calls preserved thinking`, `site:platform.kimi.ai system prompt remove change reasoning_content preserved thinking`, and `site:platform.kimi.ai system prompt context caching tool continuation`; read [Chat reference](https://platform.kimi.ai/docs/api/chat.md), [thinking models](https://platform.kimi.ai/docs/guide/use-thinking-models.md), [K3.1 quickstart](https://platform.kimi.ai/docs/guide/kimi-k3-1-pro-quickstart.md), and [cache guide](https://platform.kimi.ai/docs/guide/context-caching.md). K-06–K-08 lack a direct prompt-transition and reasoning-content validity statement. The system example K-01 is not a general normative promise. Cache invalidation K-10 is not reasoning invalidation, and K-11 is a conditional rate rather than evidence of a hit or total charge; no contradictory artifact-validity passage was located.

## Decision boundary

For `kimi-k3.1-pro`, Chat Completions tool continuations:

| Slot | Initial | Unchanged and resend | Changed | Removed | Artifact validity |
|---|---|---|---|---|---|
| `system` message | Exact-pin system role schema K-13; example K-01; composite unknown | generic original-messages replay K-05; complete assistant replay required K-03; combined validity unknown K-06 | refuse/unknown K-07 | refuse/unknown K-08 | unchanged, changed, removed unknown K-06–K-08 |

36.3 may consume only supported rows in their precise scope. The system slot schema and assistant replay obligation do not justify relaxing refusal or unchanged binding.
 
## Independent review
 
Independent review round 1 by agent Review362 (2026-12-19): REJECT, findings dispositioned below.
 
Independent review round 2 by agent Review362 (2026-12-19): ACCEPT-WITH-FIXES; remaining fix applied in 69c5893f0385ad248baa380465a7eee934bab5e1; final orchestrator acceptance recorded.
 
- High AC6: reviewer identity, date, reject verdict and author dispositions recorded; no reviewer sign-off asserted.
- Medium K-01: retained the example as an example and added exact-pin schema placement K-13; K-06–K-08 remain unknown.
- Medium K-12: restricted the default TTL to cache-write-capable models and the documented pin; no cache hit inferred.
- Medium AC4: replaced linked scope paraphrase with model-schema source row K-13.
