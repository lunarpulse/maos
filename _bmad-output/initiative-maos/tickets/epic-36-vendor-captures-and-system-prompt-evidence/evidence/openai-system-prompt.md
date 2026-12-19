# OpenAI Responses system-prompt continuation evidence

**Scope:** REST `POST /v1/responses`, `store:false`, full client history and function-tool results. Repository Responses pins are `gpt-5.6-sol`, `gpt-6-sol`, `gpt-6.1-sol`, `gpt-6-luna` (`xtask/model-profiles.toml`); model-card endpoint claims are O-21–O-24 and do not establish prompt-mutation validity. All sources in this note were read 2026-12-19. Generic API rows apply only as generic documentation, not as proved acceptance of every exact pin. No live observation.

**Reading the table:** Evidence is quote, inference, or not found; support is for the exact claim in that row, not for a composite transition. Reviewer finding for each row: self-check by Amelia362, 2026-12-19; independent review round 1 disposition is below. `N/A` means no particular prompt transition is involved. API/model column `generic` means Responses v1 generic model scope, including no exact-pin guarantee; `6.2+` explicitly excludes all four pins. Sources are direct vendor pages and were retrieved 2026-12-19.

| ID | Atomic question / claim | Slot; transition | API / model scope | Classification; evidence | Status | Reviewer finding |
|---|---|---|---|---|---|---|
| O-01 | What is `instructions`? | instructions; initial | generic | quote: “A system (or developer) message inserted into the model's context.” [Create](https://developers.openai.com/api/reference/resources/responses/methods/create) | supported | Wording specifies slot only. |
| O-02 | How are developer and system roles prioritized? | input developer/system; initial | generic | quote: “Instructions given with the `developer` or `system` role take precedence over instructions given with the `user` role.” [Create](https://developers.openai.com/api/reference/resources/responses/methods/create) | supported | Role semantics, not transition permission. |
| O-03 | What is replay guidance? | input developer/system; unchanged | generic reasoning models | quote: “Keep those items in their original order and append new items.” [Reasoning](https://developers.openai.com/api/docs/guides/reasoning#keeping-reasoning-items-in-context) | supported | Guidance about history; not proof artifact validates with a prompt. |
| O-04 | Does chaining carry earlier instructions? | instructions; resend | generic `previous_response_id` only, not stateless full history | quote: “the instructions from a previous response will not be carried over to the next response.” [Create](https://developers.openai.com/api/reference/resources/responses/methods/create) | supported | Explicitly different stateful scope. |
| O-05 | Can encrypted reasoning be used statelessly? | N/A; continuation artifacts | generic | quote: “This enables reasoning items to be used in multi-turn conversations when using the Responses API statelessly” [Create](https://developers.openai.com/api/reference/resources/responses/methods/create) | supported | No prompt-change guarantee. |
| O-06 | Does unchanged top-level instructions preserve opaque validity in full-history tool continuation? | instructions; unchanged/resend | generic and four pins | not found: sources and queries below | unknown | Refuse composite transition. |
| O-07 | Does changing instructions preserve or remove reasoning? | instructions; changed | generic and four pins | not found: sources and queries below | unknown | Stateful swapping in O-04 does not prove artifact behavior. |
| O-08 | Does omitting instructions preserve or remove reasoning? | instructions; removed | generic and four pins | not found: sources and queries below | unknown | O-04 is not a stateless replay guarantee. |
| O-09 | Does unchanged developer input preserve opaque validity? | developer input; unchanged/resend | generic and four pins | not found: sources and queries below | unknown | O-03 is replay guidance, not success proof. |
| O-10 | Does changing developer input preserve or remove reasoning? | developer input; changed | four pins | not found: sources and queries below | unknown | 6.2+ rule cannot be extrapolated. |
| O-11 | Does removing developer input preserve or remove reasoning? | developer input; removed | four pins | not found: sources and queries below | unknown | Retain binding. |
| O-12 | Does unchanged system input preserve opaque validity? | system input; unchanged/resend | generic and four pins | not found: sources and queries below | unknown | O-03 is replay guidance, not success proof. |
| O-13 | Does changing system input preserve or remove reasoning? | system input; changed | four pins | not found: sources and queries below | unknown | 6.2+ rule cannot be extrapolated. |
| O-14 | Does removing system input preserve or remove reasoning? | system input; removed | four pins | not found: sources and queries below | unknown | Retain binding. |
| O-15 | When can altered prefix remove reasoning? | input; changed/removed | 6.2+ only, not four pins | quote: “Starting with 6.2, reasoning items with a `safety_identifier` change or a modified conversation history (the prefix) will also be removed.” [Reasoning](https://developers.openai.com/api/docs/guides/reasoning#reasoning-item-removal-across-requests) | supported | Do not assign this result to 5.6/6/6.1. |
| O-16 | What must match for cache reuse? | all; unchanged | Responses prompt caching, generic | quote: “Cache reuse requires the entire rendered prefix to match.” [Caching](https://developers.openai.com/api/docs/guides/prompt-caching) | supported | Necessary condition, not a hit guarantee or artifact validity. |
| O-17 | Can top-level instructions hold an explicit cache breakpoint? | instructions; initial | GPT-5.6 and later | quote: “Top-level `instructions` cannot contain an explicit breakpoint.” [Caching](https://developers.openai.com/api/docs/guides/prompt-caching) | supported | No inference about a particular hit or charge. |
| O-18 | Must stateless full-history clients resend the same top-level instructions? | instructions; resend | generic and four pins | inference: O-01 describes current request slot; O-04 only addresses ID chaining, so neither alone establishes a mandatory resend in stateless full history. | unknown | Not a vendor rule. |
| O-19 | Is changing instructions a prefix change? | instructions; changed | Responses, pre-GPT-6.2 models | quote: “changing `instructions` on pre-GPT-6.2 models” [Prefix guide](https://developers.openai.com/api/docs/guides/keep-prefix-unchanged.md) | supported | Prefix change, not proof of reasoning removal on these pins; O-15 is 6.2+. |
| O-20 | What is the default conditional cache-write rate? | N/A; cache/billing | GPT-5.6 and later | quote: “cache writes cost 1.25× the standard, uncached input-token rate for the default 30-minute lifetime.” [Caching](https://developers.openai.com/api/docs/guides/prompt-caching) | supported | Rate applies to cache writes, not a guaranteed cache hit or total cost. |
| O-21 | Does the 5.6 Sol card list Responses? | N/A; endpoint | `gpt-5.6-sol` | quote: `Responses` / `v1/responses` / `Supported` [5.6 Sol card](https://developers.openai.com/api/docs/models/gpt-5.6-sol) | supported | Endpoint table cells; not artifact validity. |
| O-22 | Does the 6 Sol card list Responses? | N/A; endpoint | `gpt-6-sol` | quote: `Responses` / `v1/responses` / `Supported` [6 Sol card](https://developers.openai.com/api/docs/models/gpt-6-sol) | supported | Endpoint table cells; not artifact validity. |
| O-23 | Does the 6.1 Sol card list Responses? | N/A; endpoint | `gpt-6.1-sol` | quote: `Responses` / `v1/responses` / `Supported` [6.1 Sol card](https://developers.openai.com/api/docs/models/gpt-6.1-sol) | supported | Endpoint table cells; not artifact validity. |
| O-24 | Does the 6 Luna card list Responses? | N/A; endpoint | `gpt-6-luna` | quote: `Responses` / `v1/responses` / `Supported` [6 Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna) | supported | Endpoint table cells; not artifact validity. |
| O-25 | What is the optional 12-hour cache-write rate? | N/A; cache/billing | Responses, GPT-5.6 and later | quote: “In the Responses API, you can choose a 12-hour minimum lifetime at a write rate of 2.5× ordinary input.” [Caching](https://developers.openai.com/api/docs/guides/prompt-caching) | supported | Applies to writes, not a guaranteed hit or total bill. |

## Not found

Not found is not proof of absence. For O-06–O-14 and O-18, searched `site:developers.openai.com responses instructions developer messages reasoning items changed prompt stateless function call`, `site:developers.openai.com reasoning encrypted_content instructions change prefix removal`, and read [create](https://developers.openai.com/api/reference/resources/responses/methods/create), [reasoning](https://developers.openai.com/api/docs/guides/reasoning), [caching](https://developers.openai.com/api/docs/guides/prompt-caching), and the four model cards. No exact-pin statement establishing unchanged/changed/removed system or developer slot and artifact validity was located. O-04 is ID-chain behavior, not evidence of stateless changed-prompt validity; O-15 is later-model scope, not a contradiction. Exact per-request cache hit and cost under a specific prompt are not established by O-16–O-17; pricing is conditional and separate from validity.

## Decision boundary

Per each of `gpt-5.6-sol`, `gpt-6-sol`, `gpt-6.1-sol`, `gpt-6-luna` in REST stateless full-history function-tool turns:

| Slot | Initial | Unchanged and resend | Changed | Removed | Artifact validity |
|---|---|---|---|---|---|
| `instructions` | Generic slot documented O-01; exact pin composite unknown | unknown O-06, O-18 | refuse/unknown O-07 | refuse/unknown O-08 | unknown for all transitions O-05–O-08 |
| `developer` input | Generic role O-02; pin composite unknown | replay guidance O-03, validity unknown O-09 | refuse/unknown O-10 | refuse/unknown O-11 | unknown O-09–O-11 |
| `system` input | Generic role O-02; pin composite unknown | replay guidance O-03, validity unknown O-12 | refuse/unknown O-13 | refuse/unknown O-14 | unknown O-12–O-14 |

36.3 may cite supported rows only for precisely their stated scope. O-19 identifies the pre-6.2 prefix change, not a reasoning-removal guarantee; O-20 is conditional billing, not a cache hit. No row authorizes relaxing the existing refusal or unchanged-prompt binding for these pins; slot existence is not continuation permission.
 
## Independent review
 
Independent review round 1 by agent Review362 (2026-12-19): REJECT, findings dispositioned below.
 
Independent review round 2 by agent Review362 (2026-12-19): ACCEPT-WITH-FIXES; remaining fix applied in 69c5893f0385ad248baa380465a7eee934bab5e1; final orchestrator acceptance recorded.
 
- High O-16: replaced Agents session quotation with direct rendered-prefix cache condition; no cache hit inferred.
- High AC6: reviewer identity, date, reject verdict and author dispositions recorded here; no reviewer sign-off asserted.
- Medium prefix/billing: O-19, O-20 and O-25 added; prefix changes are distinct from later-model removal, and rates are conditional.
- Medium AC4: linked model-card scope paraphrase replaced by atomic endpoint rows O-21–O-24.
