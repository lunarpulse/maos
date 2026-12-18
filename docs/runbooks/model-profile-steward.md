# Runbook — the model-profile steward procedure

What this covers: moving the reviewed model facts forward (`xtask/model-profiles.toml`, the allow-list and
retirements in `xtask/model-currency.toml`, prices in `xtask/provider-pricing.toml`) without an undeclared
change reaching the goldens. Code: `xtask/src/model_profile_steward.rs` over `xtask/src/model_profile_diff.rs`.
Tests: `xtask/tests/model_profile_steward_s9.rs`, `xtask/tests/model_profile_diff_s3c.rs`.

## What is and is not automated

- Every step below is manual and done by a person. Collection is by hand: the tooling reads repo-local files
  only, opens no socket and reads no clock.
- Runtime model discovery is excluded. The runtime never asks a vendor which models exist.
- The repository contains no scheduled job, CI wiring, network collection or spend for this procedure, and no
  `xtask` subcommand runs it. An operator who later wants it on a schedule configures that job themselves and
  runs the same steps, including the human approval in step 4; that is an operator decision outside this
  runbook.

## The `served` fact

A family layer may carry `served = { api_version = "<version>", ids = [...] }`: the exact ids of that layer's
`declares` whose reviewed facts were checked against the provider API version the driver sends. It is not merged
or inherited, so a dated snapshot, a later undeclared version and any id the evidence does not name are not
served on that version, whatever family grammar matches them. The loader refuses a `served` whose
`api_version` differs from `[providers.<p>].api_version` or that lists an id the layer does not declare, and a
resolved id it names carries `served_api_version` in its facts. The Anthropic driver refuses an id that is not
served, and a `max_tokens` outside `1..=max_output_tokens`, before any transport call; its compact table
(`crates/maos-providers/src/request_plan.rs`) is pinned to this fact by
`crates/maos-bin/tests/request_plan_parity_31_4.rs`. Changing the version means new evidence, new `served`
lists with their own `docs` and `verified`, and the same declaration and approval steps below.

## The `dialect` fact

An OpenAI family layer may carry `dialect = { name = "responses", ids = [...] }`: the exact ids of that layer's
`declares` the driver sends through the Responses API (`POST /v1/responses`, one stateless request with a string
`input`, `max_output_tokens` of at least 16 and `store:false`) instead of Chat Completions. Like `served`, it is
not merged or inherited, so a later undeclared version and any spelling the list omits are not selected, and an
exact `[[models]]` entry for a listed id is refused at load. A resolved id it names carries `dialect =
"responses"` in its facts. The driver refuses a `gpt-sol` id the list omits before any transport call, never
sending it through Chat; every other OpenAI id keeps its Chat request byte for byte, a Luna version
the layer does not list included. The compact table
(`crates/maos-providers/src/request_plan.rs`) is pinned to this fact by `responses_plan_matches_reviewed_profile` in
`crates/maos-bin/tests/request_plan_parity_31_4.rs`, which compares it with the flattened declaration entry for
entry. The Luna 6.0 layer lists `gpt-6-luna` (the OpenAI default); later Luna versions inherit its facts but are not
listed, so they stay on Chat. Selecting another version means new evidence, a new `dialect` list with its own `docs` and `verified`, and
the declaration and approval steps below.

For those ids `sampling` is `omitted`: the driver sends no `temperature` or `top_p`, whatever the vendor accepts.
It is a reviewed request policy (the vendor's own statement, kept in the profile comment, covers GPT-6 and says
nothing about GPT-5.6), so a requested value is recorded as not sent, or refused before the request under
`Refuse`. Their `usage_reasoning_key` is the Responses path `output_tokens_details.reasoning_tokens`.

`store:false` disables API response storage. It is not a zero-retention claim: OpenAI's data-controls guide
(retrieved 2026-12-18) says abuse-monitoring logs may contain prompts and responses and are by default retained for
up to 30 days, and that Responses prompt caching may keep encrypted key/value state for up to 24 hours. The Responses
vendor facts above are those of `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/openai-responses-wire-2026-12-18.md`;
the fail-closed choices around the facts it could not find (exact echo of the served model, no `resp_` prefix rule,
usage required on a cut-off reply, a fixed body for every 400) are application policy, not vendor guarantees.

## The `continuation` fact

`continuation` says how reasoning or tool state must be carried between turns of one conversation:
`opaque-blocks` (Anthropic), `opaque-items` (OpenAI Sol through Responses), `part-signatures` (Gemini),
`full-assistant-message` (Kimi) or `none`. It is a fact about the family, not a promise that the driver
sends a tool turn for every id that carries it. The driver's own table
(`maos_providers::request_plan::continuation_kind` and `continuation_table`) names the ids a tool turn is
sent for (the Anthropic ids served on the sent version, the three Sol ids selected for Responses, and one
pin each for Gemini and Kimi), and `the_continuation_capability_table_equals_the_flattened_profile_declaration`
in `crates/maos-bin/tests/request_plan_parity_31_4.rs` compares that table with the flattened declaration
for every declared id and a grid of undeclared spellings, so changing either side alone is red. An exact
`[[models]]` entry on a family id cannot state a different `continuation` than its family declares; the load
refuses it. Changing the fact means new evidence, a declared change per resolved id and the steps below; the
evidence is the reviewed note of epic 34 (`openai-responses-continuation-2026-12-18.md` rows 2 and 3 for
Sol), retrieved 2026-12-18. These are vendor documentation facts, not live validations.

## Procedure

1. **Collect evidence by hand.** Fetch the vendor documentation or pricing pages and save the snapshot, or at
   least the URL list, as `xtask/model-profile-evidence/<YYYY-MM-DD>-<provider>.toml`. The date is the day
   you captured it and must match `captured`; the provider must be one `[providers.*]` in the profile.
   The first evidence file creates the directory.

   ```toml
   provider = "anthropic"
   captured = "2026-12-16"

   [[source]]
   url = "https://platform.claude.com/docs/en/about-claude/pricing"   # https only
   snapshot = "docs/vendor-snapshots/anthropic-pricing-2026-12-16.html"  # optional; must exist in the repo
   note = "price table"
   ```

2. **Edit the data.** Change `xtask/model-profiles.toml`, `xtask/model-currency.toml` and/or
   `xtask/provider-pricing.toml`. If a profile step's `verified` date moves, set it to an evidence `captured`
   date for that provider.

3. **Declare each difference.** Differences the resolved-facts golden shows (a resolved id's facts, source or
   `verified`; an id appearing, disappearing, or flipping between resolved and refused) go in
   `xtask/model-profile-expected-changes.toml` (provider, id, kind, reason, reviewed) with an added
   `evidence = "<evidence file stem>"`. Differences it cannot show go in
   `xtask/model-profile-steward-changes.toml`: a provider `default_model` (`id = "default_model"`, category
   `default`), a price row (`price`), an id added to `retired` or dropped from `allowed` (`retired`). Each
   declares `from` and `to`, a `reason`, a `reviewed` date and the `evidence` stem. Evidence must belong to
   the same provider and be captured on or before `reviewed`.

4. **Audit, then get a named human for each escalation.** Run the read-only audit on the real tree; it
   prints every finding and every classified item before anything else is judged, and writes nothing:

   ```sh
   cargo test --locked --offline -p xtask --test model_profile_steward_s9 -- steward_audit_real_tree --nocapture
   ```

   Each `escalate` finding states the provider, id, category, and the `from` and `to` text a decision must
   carry: a changed provider default, a changed, added or removed price row, a changed `sampling` or
   `thinking` fact (the pinned behavior and the Anthropic off switch), an id newly retired or dropped from
   `allowed`, an id that flips from resolved to refused. Obtain the approval from a named person and have them
   append it to `xtask/model-profile-steward-decisions.toml` (provider, id, category, `from`, `to`,
   `approver`, `approved`, `ref`). A decision approves exactly one transition: its `from` must equal the
   change's starting value, so a decision for A to B never approves C to B. `approved` must not precede the
   evidence date. An Anthropic `sampling` fact states the effective behavior on the provider's `api_version`
   (`removed` while that version removes the request parameters), so moving the version means reviewing every
   Anthropic `sampling` fact; the parity test in `maos-bin` fails until they agree, and each changed fact
   needs the decision above per pinned id. The tooling refuses an empty approver, the labels `auto`, `bot`, `ci`, `steward`, `tool`,
   `agent`, `claude` and `omp`, the example text `Full Name`, and any name containing `bot`, `agent`, `ai`,
   `claude`, `gpt` or `assistant` as a whole word. That is a floor only: the tooling never writes the file
   and cannot prove the approver is a person, so human identity remains a reviewer check. Everything else it
   classifies is `routine`, needing no approver but still a declaration and evidence.

5. **Regenerate.** Run the write helper explicitly (it is `#[ignore]`d, so no default run executes it):

   ```sh
   cargo test --locked --offline -p xtask --test model_profile_steward_s9 -- --ignored steward_regenerate_real_tree --nocapture
   ```

   It refuses, listing every finding and writing nothing, unless every difference is declared, every
   declaration occurred, every evidence reference validates and every escalation is approved. Otherwise it
   rewrites `xtask/model-profile-resolved.golden.json` and `xtask/model-profile-steward-baseline.json` together,
   empties both declaration files down to their leading comment header, prints each file it rewrote and passes.
   The four files are replaced as one unit: a lock file next to them excludes a second run, the inputs are
   re-read just before installing and any change refuses the run, and a failure while replacing restores the
   files already replaced. The decision file and git history are the record.

6. **Run the exits and open a review.**

   ```sh
   cargo test --locked --offline -p xtask --test model_profile_steward_s9
   cargo test --locked --offline -p xtask --test model_profile_diff_s3c
   cargo test --locked --offline -p xtask --test model_currency_gate
   ```

   The reviewer reads the diff of the data, the evidence files and the decision entries, and confirms each
   approver is a real person.
