# OpenAI Luna evidence — story 31.7

**Retrieved:** 2026-12-18 for every OpenAI source linked below. **Scope:** OpenAI public API v1, exact ID `gpt-6-luna`, text-token prices and foreground requests unless otherwise stated. The model card and reference do not state publication dates. This is documentary review, not a live request, account-access check, invoice, approval, or runtime capture. The operator selected Luna; the currently filed story still names a different target and needs re-refinement. Repository settings frame questions, not vendor evidence.

**Disposition:** Luna is a reasoning model supporting both endpoints; Responses supports its tools and has a documented generic minimum output cap of 16, so an eight-token Responses judge request is outside that contract. The card lists no dated snapshot. A single repository pricing row cannot represent the published long-context, cached, cache-write and service-tier rates. This evidence does not itself approve a price policy, currency disposition, profile change, judge migration, or the named-human steward decision.

## Gate item inventory

| Gate item | Documented? | Quote/source | Model/version scope |
|---|---|---|---|
| ID, alias and snapshots | Yes; dated snapshot not listed | [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna): “Model ID: `gpt-6-luna`”; “Default snapshot: `gpt-6-luna`”; its list of “all available snapshots and aliases” contains only `gpt-6-luna`. | OpenAI API, exact `gpt-6-luna`; no separate dated ID or additional alias is listed on this card. |
| Returned model identity | Partial | [Responses create reference](https://developers.openai.com/api/reference/resources/responses/methods/create): response `model` is “Model ID used to generate the response”. It does not promise literal request-ID echo. | Generic v1 Responses; no Luna-specific echo guarantee found. |
| Standard short price | Yes | [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna): “Standard rates for `gpt-6-luna` (short context)”; “Input … $0.1 … 1M tokens”; “Cached input … $0.01 … 1M tokens”; “Output … $0.5 … 1M tokens”. | Exact ID, standard short-context text, uncached input / cached input / output; dollar sign as published. |
| Standard long price and threshold | Yes | [Pricing table](https://developers.openai.com/api/docs/pricing): “up to 272,000 input tokens, including cached input”; “Above 272,000 input tokens, Long rates apply to all input and output tokens in that request.” Luna row lists long input `$0.20`, output `$0.75`, cached input `$0.02` per 1M tokens. | Exact ID, standard text; threshold is input tokens including cached, not total context. |
| Cache writes and other rates | Yes | [Pricing table](https://developers.openai.com/api/docs/pricing) Luna row: short 30m/12h write `$0.125 / $0.25`; long `$0.25 / $0.50`, per 1M tokens. [Card](https://developers.openai.com/api/docs/models/gpt-6-luna): “Batch and Flex are priced at 50% of Standard rates. Fast mode is priced at 2x the applicable rates”; “Regional processing adds a 10% premium where available.” The pricing page lists eligible discounted background windows at “30% below Standard” for 2h and “40% below Standard” for 8h. | Exact ID; published service and cache-write tiers, eligible configurations only. Do not assume the short standard rate applies to every request. |
| Reasoning billing | Yes | [Reasoning guide](https://developers.openai.com/api/docs/guides/reasoning): “reasoning tokens are not visible via the API, they still occupy space in the model's context window and are billed as output tokens.” | OpenAI reasoning models; Luna card says “Reasoning token support”. The guide's usage example places reasoning tokens inside `output_tokens_details`, not a second output charge. |
| Context and caps | Yes | [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna): “1,050,000 context window”; “Maximum input tokens: 922,000”; “128,000 max output tokens”. | Exact ID; maximum input, output, and combined context are distinct limits. |
| Endpoints and tools | Yes | [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna): “Chat Completions … `v1/chat/completions` … Supported”; “Responses … `v1/responses` … Supported”; “Use the Responses API for built-in tools and function calling. Chat Completions supports function calling only with `reasoning_effort` set to `none`.” | Exact ID, both v1 endpoints. Responses tool list includes web search, file search, image generation, code interpreter, hosted shell, apply patch, skills, computer use, MCP, and tool search. Account eligibility is not established. |
| Reasoning and effort | Yes | [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna): “Reasoning token support”; “`reasoning.effort` supports `none`, `low`, `medium` (default), `high`, `xhigh`, and `max`.” [Guide](https://developers.openai.com/api/docs/guides/reasoning) names Luna among reasoning models. | Exact ID; Responses uses `reasoning.effort`; [GPT-6 migration guide](https://developers.openai.com/api/docs/guides/latest-model/gpt-6-astra) specifies Chat `reasoning_effort`. `minimal` is not in the card's list. |
| Sampling and logprobs | Partial | [GPT-6 migration guide](https://developers.openai.com/api/docs/guides/latest-model/gpt-6-astra) includes Luna among migration targets and says: “When reasoning effort is not `none`, remove `temperature`, `top_p`, and `top_logprobs`. For Chat Completions, also remove `logprobs`. For Responses, remove `message.output_text.logprobs` from `include`.” | GPT-6 migration targets including Luna, both v1 endpoints; removal guidance does not establish an HTTP status or positive acceptance of every parameter at `none`. |
| Minimum output and eight-token judge | Responses yes; Chat unknown | [Responses create reference](https://developers.openai.com/api/reference/resources/responses/methods/create): `max_output_tokens` is “An upper bound … including visible output tokens and reasoning tokens” and specifies “`minimum: 16`”. [Chat create reference](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) calls `max_completion_tokens` an “upper bound” including visible and reasoning tokens but no minimum was located. | Generic v1 Responses request: 8 is below the documented minimum, including for Luna. No Luna-specific additional floor or Chat eight-token acceptance is established. |
| Stateless storage and encrypted reasoning | Yes, generic Responses | [Create reference](https://developers.openai.com/api/reference/resources/responses/methods/create): `reasoning.encrypted_content` “enables reasoning items to be used in multi-turn conversations … statelessly (like when the `store` parameter is set to `false`)”. [Migration guide](https://developers.openai.com/api/docs/guides/migrate-to-responses) says “Encrypted reasoning: Use advanced reasoning without storing state.” | v1 Responses reasoning items; Luna supports reasoning and Responses. [Data controls](https://developers.openai.com/api/docs/guides/your-data) says logs are “retained for up to 30 days” by default; prompt caching and background mode have separate retention. `store:false` is not a universal zero-retention guarantee. |
| Structured outputs / JSON mode | Structured outputs yes; Luna-specific JSON mode not found | [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna) lists “structured_outputs”. [Structured outputs guide](https://developers.openai.com/api/docs/guides/structured-outputs): “Structured Outputs constrains completed, non-refusal model output to your supplied JSON Schema”; applications must handle “refusals, incomplete responses, and API errors”. | Luna feature list; generic schema behavior. The card does not separately name legacy JSON mode or explicitly promise endpoint/effort parity; do not assume a judge's precise wire shape without checking it. |
| Knowledge cutoff | Yes | [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna): “May 18, 2026 knowledge cutoff”. | Exact default snapshot `gpt-6-luna`. |
| Luna retirement | No affected-model row found | [Deprecations page](https://developers.openai.com/api/docs/deprecations) instructs: “look for the exact model ID from your request in the **Affected model** column”. Luna appears as a recommended replacement, including for `gpt-4o-mini`, not as an affected model in the reviewed upcoming and past tables. | `gpt-6-luna` itself; absence of a row on this page is not account-specific service proof or a guarantee against future retirement. No model-retrieve API call was made. |

## Price conversion

[INFERENCE] The card and table print `$`, rather than spelling out USD in these rows; treating it as USD and converting to the repository's `micro-USD per 1k tokens` multiplies the per-1M dollar number by 1,000. Standard short **input / cached input / output = 100 / 10 / 500**, long **200 / 20 / 750**, micro-USD per 1k. Short 30m / 12h cache writes = **125 / 250**, long = **250 / 500** in the same unit. These are arithmetic conversions of the quoted Luna table, not unconditional rates. The repository price book contains only an input and output rate per exact model; a `100 / 500` row would represent standard short uncached text only and cannot separately account for tiers, cache categories, cache writes, regional premiums or tools. Long input/output would be understated by that row. A steward must decide an honest accounting and currency policy; do not silently declare this row complete.

## Synthetic minimal Responses example

The request and response excerpt below are **synthetic**, not a capture, live validation, a promise of successful completion or literal model echo. Their shapes derive from [the migration guide](https://developers.openai.com/api/docs/guides/migrate-to-responses) (“Pass a string or a list of messages in `input`”; “array of Items labeled `output`”), [the create reference](https://developers.openai.com/api/reference/resources/responses/methods/create), and the Luna card's supported ID and effort. Item order and content vary; response `model` means model used, not a guaranteed echo. The response excerpt intentionally omits other fields.

```http
POST /v1/responses
Content-Type: application/json

{"model":"gpt-6-luna","input":"Say hello.","reasoning":{"effort":"none"},"max_output_tokens":16,"store":false}
```

```json
{
  "object": "response",
  "model": "gpt-6-luna",
  "status": "completed",
  "output": [{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hello!","annotations":[]}]}]
}
```

## What the repo profile needs

These are proposed repository mappings, **not vendor-prescribed configuration or authorization**. The existing `families.gpt-luna` already has baseline 5.6 and a 6.0 version; do not create a duplicate family or assume an unlisted dated ID. Each source quotation below is from the gate table above, retrieved 2026-12-18.

| Repo key | Proposed value / disposition | Quoted source row |
|---|---|---|
| `provider`, `grammar`, `baseline_version` | Retain `openai`, `gpt-{major}[.{minor}]-luna`, `5.6`; Luna 6 matches existing grammar. Baseline is repository policy, not a vendor fact. | ID: “Model ID: `gpt-6-luna`”; existing baseline is repository configuration. |
| `versions.at`, `declares` | Retain existing `at = "6.0"`, `declares = ["gpt-6-luna"]`; do not add a dated snapshot without evidence. | ID: “Default snapshot: `gpt-6-luna`”; sole card-listed snapshot/alias. |
| `dialect` | For the 6.0 version, propose `dialect = { name = "responses", ids = ["gpt-6-luna"] }` if the project adopts Responses; endpoint support alone does not mandate it. | Endpoints: “Responses … `v1/responses` … Supported”; use Responses for tools. |
| `max_output_tokens` and request minimum | Effective 128000; separately enforce Responses request minimum 16 in the appropriate preflight, not by pretending the profile's max encodes a minimum. | Context: “128,000 max output tokens”; minimum: “`minimum: 16`”. |
| `thinking`, `effort` | Effective `thinking = { default_on = true, off = { kind = "guaranteed", value = "none" } }`; `effort = { levels = ["none", "low", "medium", "high", "xhigh", "max"], default = "medium" }`, inherited from existing Luna baseline only if those effective values are maintained. [INFERENCE] Repo maps `none` to its guaranteed-off capability; the cited card lists the control but does not define the repo's semantics. | Reasoning: “`none`, `low`, `medium` (default), `high`, `xhigh`, and `max`”; “Reasoning token support”. |
| `sampling` | Existing 6.0 value is `rejected-unless-effort-none`. Reconcile that stronger wording with evidence: guide instructs removal at non-`none`, but neither rejection status nor acceptance at `none` is established here. If the profile expresses sent behavior, `omitted` is a conservative proposed policy; otherwise use an accurately modeled unknown rather than claiming a proven rejection. | Sampling: “When reasoning effort is not `none`, remove `temperature`, `top_p`, and `top_logprobs`.” |
| `usage_reasoning_key`, `continuation` | If Responses selected, propose `output_tokens_details.reasoning_tokens` and `opaque-items` consistent with existing Responses convention; preservation and encryption must follow documented stateless item handling, not assume Chat shapes. | Billing: reasoning billed as output; stateless row: “reasoning items … multi-turn conversations … statelessly”. [Conversation-state guide](https://developers.openai.com/api/docs/guides/conversation-state): “For stateless reasoning-model requests, preserve every item in the response's `output` array”. |
| `docs`, `verified` | Attach Luna card, GPT-6 migration guide, Responses create, reasoning, data-controls and conversation-state links; `verified = "2026-12-18"` reflects this review only. | Corresponding quoted gate rows and continuation quote immediately above. |
| Price book `provider`, `model`, `input_price_micro_per_1k`, `output_price_micro_per_1k` | Candidate row `openai`, `gpt-6-luna`, `100`, `500` only for standard short uncached input/output, subject to explicit accounting and steward disposition; no row encodes all published rates. Preserve historic prices. | Short price: “Input … $0.1 … 1M tokens”; “Output … $0.5 … 1M tokens”; long threshold and cache rows above. |

## Capture-ready sources

Proposed capture in the existing `provider` / `captured` / `[[source]]` shape; not an edit to the capture file or a steward decision. Quotes and scope are in the gate rows above.

```toml
provider = "openai"
captured = "2026-12-18"

[[source]]
url = "https://developers.openai.com/api/docs/models/gpt-6-luna"
note = "GPT-6 Luna card: exact ID and default snapshot gpt-6-luna; no dated snapshot listed; both v1 endpoints; Chat function calling only at none; 128000 maximum output, 922000 maximum input, 1050000 context; effort none through max, default medium; structured outputs; short standard text input/cached/output $0.10/$0.01/$0.50 per 1M tokens."

[[source]]
url = "https://developers.openai.com/api/docs/pricing"
note = "GPT-6 Luna standard text long input/cached/output $0.20/$0.02/$0.75 per 1M tokens above 272000 input tokens including cached; cache writes and service tiers separately listed."

[[source]]
url = "https://developers.openai.com/api/docs/guides/latest-model/gpt-6-astra"
note = "GPT-6 migration guide includes Luna: remove temperature, top_p and top_logprobs when effort is not none; use Responses for reasoning with tools."

[[source]]
url = "https://developers.openai.com/api/reference/resources/responses/methods/create"
note = "Generic Responses create reference: max_output_tokens minimum 16; store and reasoning.encrypted_content; response model describes model used, without literal echo guarantee."

[[source]]
url = "https://developers.openai.com/api/docs/guides/reasoning"
note = "Luna is a reasoning model; reasoning tokens are billed as output; output may be incomplete without visible text at the cap."

[[source]]
url = "https://developers.openai.com/api/docs/guides/structured-outputs"
note = "Structured Outputs constrains completed non-refusal output to supplied JSON Schema; handle refusals, incomplete output and errors."

[[source]]
url = "https://developers.openai.com/api/docs/guides/your-data"
note = "store false is not a universal zero-retention guarantee; abuse logs, prompt cache and background mode have separate retention."

[[source]]
url = "https://developers.openai.com/api/docs/guides/conversation-state"
note = "For stateless reasoning-model requests preserve every item in response output; see guide for continuation requirements."

[[source]]
url = "https://developers.openai.com/api/docs/deprecations"
note = "Reviewed upcoming and past affected-model rows; gpt-6-luna appears as replacement, not as affected model; absence is not an account serviceability guarantee."
```

## Not found

Absence means not located in the cited sources or searches, not proof of universal absence.

- **A dated Luna snapshot, additional alias, or literal requested-ID echo guarantee.** Read [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna) and [Responses create](https://developers.openai.com/api/reference/resources/responses/methods/create); searched `site:developers.openai.com "gpt-6-luna" snapshot pricing context`. The card's only listed snapshot/alias is `gpt-6-luna`; the response field describes the model used.
- **Luna-specific Chat output floor or proof that Chat accepts an eight-token `max_completion_tokens`.** Read the [Chat create reference](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) and Luna card; searched `site:developers.openai.com "max_completion_tokens" "minimum" chat completions`. The 16 minimum is specifically documented for Responses, not established for Chat.
- **Positive Luna-specific `temperature`, `top_p`, or `top_logprobs` acceptance at `none`, exact HTTP error at non-`none`, or complete semantics for other sampling knobs.** Read [GPT-6 migration guide](https://developers.openai.com/api/docs/guides/latest-model/gpt-6-astra), Luna card and both create references. The removal instruction does not establish those stronger claims.
- **Explicit Luna-specific legacy JSON mode availability or exact endpoint/effort combinations for structured outputs.** Read [Luna card](https://developers.openai.com/api/docs/models/gpt-6-luna), [structured outputs guide](https://developers.openai.com/api/docs/guides/structured-outputs), both create references; searched `site:developers.openai.com "gpt-6-luna" "json" mode structured outputs`. The card does explicitly list structured outputs.
- **An affected-model Luna shutdown date, account-specific availability, invoice, or complete repository accounting policy.** Read [deprecations](https://developers.openai.com/api/docs/deprecations), [pricing](https://developers.openai.com/api/docs/pricing), Luna card and the repository price book. Luna as replacement is not an affected-model retirement entry; no model retrieval or invoice was consulted.

**Confidence:** high in quoted public card and generic API contracts; medium in profile mapping because repository semantics and adopted dialect need steward review; low for the explicitly unestablished items. No live request or spend was made.
