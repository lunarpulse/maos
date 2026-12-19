# Bounded vendor capture

Vendor capture is opt-in. It can incur vendor charges and is not part of CI or prepush. No live capture or spend is authorized by this runbook. Obtain a separate approval for the vendor, exact model, prompt/tool inputs and USD cap. Use harmless inputs, a dedicated account and an isolated output location. Never place a credential in a command argument, plan, profile, fixture or review record. Set the credential privately in an explicitly named environment variable before running the command; the recorder does not search for one. The live transport requires the system `/usr/bin/curl` executable.

## Prepare a price profile and plan

Create and commit a TOML price profile, then pass its path explicitly. The command rejects an uncommitted profile or one whose bytes differ from `HEAD`. The profile has `currency = "USD"`, `effective` and `expires` dates in `YYYY-MM-DD`, a nonempty `source`, and one `[[models]]` row for each exact vendor/model pair. Each row must have `vendor`, `model`, positive integer `input_nanos_per_million` and `output_nanos_per_million`, positive `max_input_tokens`, and an explicit `charges_nanos` table. Rates are **nanodollars per million tokens**; each table value is a **nanodollar worst-case charge per attempt**. An empty charge table is an explicit assertion that no additional charge applies. The recorder adds every listed charge to every attempt, whether or not it is incurred. Duplicate model rows, missing rates, unknown charges, stale dates and unconfirmed prices are refused. The synthetic profile under `xtask/tests/fixtures/` is test-only and cannot authorize live transport.

Before each run, independently verify and confirm current rates, every applicable surcharge and the vendor-enforced maximum input for each exact model and request mode. Set `max_input_tokens` to a conservative vendor-enforced input limit, and each call's `input_tokens_bound` at least that high and at least the serialized request size in bytes. Bound the output using the vendor's request field and the matching `output_tokens_bound`. The price calculation uses integer nanodollars and rounds upward. Every planned attempt is reserved, including a failed attempt; automatic retries are disabled. The cap is only as reliable as the operator-confirmed rates, charges and vendor-enforced limits; it is not an invoice or a guarantee of billing.

Create a JSON plan containing `scenario`, `recorder`, and a nonempty ordered `calls` array. Every call in a run must use the same vendor; separate vendors require separate runs and credentials. Each call provides `vendor` (`openai`, `anthropic`, `gemini`, or `kimi`), exact `model`, fixed `endpoint`, `input_tokens_bound`, `output_tokens_bound`, a `charges` array naming any applicable profile charges, and the vendor request `body`. Anthropic also requires `api_version`. The endpoint must be the standard endpoint for that vendor; Gemini includes the exact model in its path. Only text and user-defined function tools are supported; unknown options, media and vendor-hosted tools are refused. OpenAI uses `max_output_tokens`, Anthropic uses `max_tokens`, and Gemini uses `generationConfig.maxOutputTokens`.

For OpenAI Responses, explicitly set `"store": false`; the only supported `include` value is `"reasoning.encrypted_content"`. Each call's optional `approved_tool_arguments` is an array of exact JSON values the operator has approved; tool calls with arguments not in that array are refused. The complete request plan, including these values, is bound into the separately approved live-spend digest. For a continuation, an object of the form `{ "$previous": "/JSON/pointer" }` in a later request body inserts that subtree from the immediately preceding response using its original JSON bytes. The recorder keeps the complete original UTF-8 response bytes and their SHA-256 digest, and binds them and the exact sent request bytes into the chain. Nested request and response fields are restricted to the supported vendor-specific text/tool schemas; unclassified fields and artifacts are refused, including at promotion. This deliberately conservative subset may reject a valid vendor response; do not remove safeguards to force it through. Invalid UTF-8, ambiguous duplicate JSON fields, unsafe private material or a redaction that would alter an artifact causes refusal rather than a rewritten replay artifact.

Kimi accepts either `max_tokens` or `max_completion_tokens`, not both. Kimi's nullable `reasoning_content` is treated as bounded assistant prose under the assumption that the operator approved the prompt and its expected content; it is still subject to the privacy checks and requires human review.

## Plan and record

Review the plan and price profile, then perform a dry-run using the same key-variable name, cap and confirmation required for a real run:

```sh
cargo run --locked --offline -p xtask -- capture-vendor \
  --plan /secure/path/plan.json --price-profile xtask/operator-prices.toml \
  --key-env VENDOR_API_KEY --cap-usd 1.00 --confirm-prices --dry-run
```

The dry-run prints the ordered vendor, endpoint, model, token bounds, per-call and cumulative nanodollar estimates, and a plan digest binding the complete plan, profile bytes, estimates and cap. It makes no network calls and writes no candidate. An over-cap plan returns an error. After a separate live-spend approval for that exact digest, omit `--dry-run`, add `--authorize-live-spend PLAN_DIGEST` and add `--output /secure/path/candidate.json`. Any change to the plan, pricing or cap requires a new dry-run and approval. The output directory must be owned by the operator, mode `0700`, and have no symlinked parent components; created candidate and golden files use exclusive creation and mode `0600`. The command prints estimates before dispatch, uses one HTTPS attempt per leg with no automatic retries, and fails rather than persisting unsanitizable output. A new invocation is a new run: account for any liability from the prior attempt and obtain the required approval before trying again. It prints the final candidate digest; independently retain that digest **outside both the repository and the recorder output directory**. Do not rely on a digest stored alongside the fixture. No capture is silently promoted.

The sanitizer drops secret-bearing headers and account, organization and project fields; replaces the supplied key; detects bearer tokens, `sk-` keys, Google `AIza` keys and common `org-`, `proj-` and `acct-` identifiers; and redacts URL query strings. Request IDs are kept only if they start with `req_` or `req-`, are at most 128 ASCII letters, digits, dots, underscores or hyphens, contain neither the key nor a known account identifier, and contain no account, organization, project, customer or user marker. Otherwise the value is `redacted`; absent headers use `unavailable`. Only an allowlisted content type is retained from response headers. Transport and vendor failures produce generic errors, not raw bodies. Unknown opaque or ambiguous data must be discarded, not presumed safe. Privacy review must still inspect the complete candidate: no automated pattern list can identify every possible account identifier or secret.

## Verify and promote

Use the independently retained anchor, not a value copied from the candidate:

```sh
cargo run --locked --offline -p xtask -- check-vendor-capture \
  --fixture /secure/path/candidate.json --anchor "$TRUSTED_DIGEST"
```

A structurally intact candidate reports `unreviewed`, not accepted evidence. A previously labelled synthetic reports `synthetic`. A different named person must independently inspect origin and privacy, compare the candidate with the independently retained digest, and explicitly accept both. They create a **separate JSON approval record** with `candidate_digest`, `recorder` (matching the capture), `approver`, `review_date` (`YYYY-MM-DD`), `origin_accepted: true` and `privacy_accepted: true`. Commit and independently review that record, retaining the full reviewed Git commit ID as an approval trust anchor. The record must remain tracked and clean and must match that commit and the current checkout. The tool cannot authenticate a person; a name is not proof of identity.

```sh
cargo run --locked --offline -p xtask -- promote-vendor-capture \
  --fixture /secure/path/candidate.json --anchor "$TRUSTED_DIGEST" \
  --approval-record path/to/approval.json --approval-commit "$REVIEWED_COMMIT" \
  --output /secure/path/reviewed.json
```

Checking the reviewed output with the same anchor and `--approval-commit "$REVIEWED_COMMIT"` reports `reviewed`; without the independently supplied reviewed commit it refuses. The approver must differ from the recorder; altered candidates or approval records and missing or unbound approvals fail. The digest chain and approval record provide tamper evidence relative to the independently retained anchors and document review; they do **not** cryptographically prove vendor origin or authenticate a reviewer. A person who fabricates both anchors and an approval can forge them. Preserve existing synthetic fixtures until reviewed live evidence is separately authorized and accepted.

## Privacy gate and schemas

Every approved tool argument, request body, response body and retained string passes one gate before the plan digest is printed, again before each dispatch (against every header seen so far), before sealing and again at verification: key and identifier scrubbing, the opacity check, a denylist of bearer, vendor-key, account, cookie and JWT shapes applied to every decoded form, and a full-value comparison of the credential and of every response header value **not** on the safe list (`content-type`, `content-length`, `content-encoding`, `date`, `connection`, `cache-control`, `server`, `transfer-encoding`, `vary`, `keep-alive`, the two version headers and request IDs) against every retained field, including base64, base64url, hex, percent and JSON-escaped forms. Short purely numeric header values (under eight digits) are ignored unless the header name is identity-shaped. Decoding that does not settle within four rounds or 256 forms refuses the run.

Request and response bodies are checked against typed, variant-discriminated schemas covering exactly the fields in the checked-in synthetic continuation fixtures and the Epic 33/34 evidence notes. Refusals name the direction and a schema-known parent path only, never a key or value. Kimi `reasoning_content` is bounded nullable prose, accepted on the assumption that the operator approved the prompt; it is still compared against the key, identifiers and headers.

## Residual limitations

- Approval authenticates the record contents relative to a trusted commit, not a person or the vendor origin.
- The schemas are conservative: a valid vendor field not listed in the fixtures or evidence notes is refused after the spend, and must be added by a reviewed change.
- Only base64, base64url, hex, percent and JSON-escape encodings are examined; other encodings of a secret are not detected.
- Vendor interoperability is **unverified**: the shapes come from documentation and synthetic fixtures, not live observation. Live captures are out of scope by operator decision.
- Operational numeric headers are exempt from comparison only by known counter name, and never when the name is identity-bearing (named `x-ratelimit-limit/remaining/reset-*` counters, `retry-after`, `age`, processing times); every other unlisted header value of four or more bytes is compared.
- Checked-in synthetic fixtures are always refused for promotion; the tests exercise them in memory only.
