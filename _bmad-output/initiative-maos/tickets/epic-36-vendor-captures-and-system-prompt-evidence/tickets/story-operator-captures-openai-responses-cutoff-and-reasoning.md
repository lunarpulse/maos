---
id: 4
type: story
title: "Operator captures OpenAI Responses cutoff and reasoning"
parent: epic-36-vendor-captures-and-system-prompt-evidence
covers: ["R4"]
after: [1]
refined: true
hitl: true
risk: high
review: deep
done_checkpoint: true
---
# Operator captures OpenAI Responses cutoff and reasoning

**Cancelled by operator decision 2026-12-19.** Live vendor capture is removed from Epic 36 and initiative closure; interoperability remains unverified. Historical content below is superseded, including any D2 capture sequence.

## Description
An authorized operator performs the OpenAI live capture and an independent named reviewer approves its provenance and privacy. High risk: paid requests, secret leakage and unsupported interoperability claims.

## Acceptance criteria
1. **Given** no explicit operator authorization, key-variable name, positive USD cap, current prices and exact model IDs for this vendor, **when** this story is considered for execution, **then** it remains blocked with no network call; the operator supplies all four inputs and cap approval before the run. Credentials are supplied only in the named variable, never written to tickets or fixtures (R4).
2. **Given** the 36.1 recorder, **when** the operator authorizes and performs this bounded run, **then** it produces sanitized complete request/response pairs with status, safe headers/request IDs, timestamps, exact model/version, usage, chain and independently retained trusted anchor. The recorder must stop before exceeding the cap; preserve signed payload bytes and matching tool-result continuation. No manually authored response can be substituted.
3. **Given** the actual vendor responses, **when** the run is evaluated, **then** capture both a genuinely cut-off Responses reply with its actual usage presence or absence and a tool round trip containing the actual encrypted reasoning item, original output items and vendor-accepted follow-up. Compare `resp_` prefix, ID alphabet, returned model echo and cutoff usage against the prior note and observed bytes; do not infer universal validity from samples. If any required shape is not returned, record the failed observation, stop within the cap, and leave this story unaccepted; do not hand-author or relabel a synthetic substitute.
4. **Given** a candidate, **when** promoting it to a golden, **then** the offline verifier passes against the retained anchor, a named reviewer independent of the recorder inspects provenance, sanitized bodies and repository diff, records date and explicit acceptance, and targeted fixture replay proves preserved artifacts and current provider behavior. Record operator/run, model, scenario, evidence references and known gaps without keys or account IDs. Only then replace each corresponding synthetic golden; retain unrelated synthetic tests clearly labeled. If redaction changes a required signed artifact, reject the candidate.
5. **Given** a capture or documentation finding about identifier format, model echo, usage or signature acceptance, **when** classifying guarantees, **then** distinguish vendor promise from observation for this exact model/run, counterexample and unknown. Keep protective receipt, accounting and binding policies if unsupported; changes to these protections require a separately recorded explicit operator decision and focused negative tests.

## Boundaries and verification
No live run is authorized by filing this story. Run only under the operator-approved model, key-variable and USD cap; no CI or unattended live calls. Record verification command, nonzero targeted test counts and named approval; kernel delta forecast 0, re-measure before and after, baseline remains 29,349. No Cargo.toml/WIT/CI changes without a new operator decision. Extra high-risk check: independent reviewer traces sanitization and unchanged signed artifact from captured response to resumed request.

## References
- Epic — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence.md`, R4, Constraints and D3–D6.
- Existing notes — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/` and `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/`.

## Notes
- Operator input outstanding: explicit OpenAI run authorization, environment variable name, approved cap in USD, exact model IDs and applicable prices. Do not put the key value in this record.
- Re-measure touched source/fixture citations at execution; forecast kernel delta 0. A capture is an observation, not a general vendor guarantee.

Unknown: Operator authorization, key-variable name, approved USD cap, exact model IDs and applicable prices are required before a live run.
