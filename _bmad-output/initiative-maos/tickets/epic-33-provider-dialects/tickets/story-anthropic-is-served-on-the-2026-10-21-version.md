---
id: 3
type: story
title: "Anthropic is served on the 2026-10-21 version"
parent: epic-33-provider-dialects
covers: ["R3"]
after: ["31.4", "32.1"]
refined: true
hitl: true
risk: medium
---

# Anthropic is served on the 2026-10-21 version

## Description

Change the first-party Anthropic Messages version independently, with reviewed before-and-after request goldens and truthful judge provenance. The operator has delegated the evidence rulings below; a person reviews the independently derived golden diff before cutover. The accepted 32.2 judge provenance is required.

## Acceptance criteria

1. **Evidence inventory first (R3).** Given the reviewed evidence note in References and decisions D1–D6, when the builder inventories each quoted fact and the note's `Not found` items before fixture, profile, header or production edits, then record the note row and where its applicable fact is reflected in the profile/projection or fail-closed behavior. Check the exact model/shape table below, cap limits, manual-budget constraints, sampling removal, response fields and platform scope. Vendor facts added to `xtask/model-profiles.toml` cite the relevant source URL from the note and `verified = "2026-12-18"`. The operator has ruled the note sufficient within D1's bounds, not that it proves universal version compatibility. Stop for a ruling if the note is found to contradict this story; do not stop merely because the note itself records that the former strict gate lacked an explicit universal guarantee.

2. **Before bytes first (R3).** Given the unchanged current tree, when work starts, then independently verify and retain the existing 31.4 byte fixture and capture through a counting fake transport any additional current header and body cases needed to cover admitted 4.x and 5.x models, temperature absent, zero and nonzero, default and explicit thinking intents, an existing thinking switch and no switch, and multiple valid caps. Record capture revision and cases, and commit those pre-cutover bytes before any production cutover. Preserve old fixtures byte-for-byte, including cases that the new version refuses; never overwrite or re-bless them. No live request is needed.

3. **Version, bounded coverage and reviewed delta (R3).** Given a tool-free, single-turn request whose exact model and resolved thinking/cap shape are covered below, when either completion path sends it, then the header is `anthropic-version: 2026-10-21`, none of `temperature`, `top_p` or `top_k` is present even at defaults, and resolved thinking, `max_tokens` and every other body byte remain identical to the corresponding before-golden. Derive and commit after-goldens from the committed before bytes by changing only the header and deleting sampling keys where present; review that diff independently, never regenerate expected bytes from new code. Assert exact bytes, structural delta and header independently, including a covered 4.x case that previously carried temperature and a 5.x case that did not. Preserve exact pin and returned-model/receipt validation. Given any profile-resolvable model or resolved thinking/cap shape not covered by the table and note, `check_intent` and the normal path refuse it before transport and budget reservation, rather than extending family grammar facts to the new version. Test dated and future ids, disallowed shapes and valid covered shapes with counting transport and budget spy. Represent this as a version-bounded profile fact; parity against the full resolver must cover every declared Anthropic id, including explicit refusals, as well as version boundaries and sampled future ids.

4. **Truthful applied plan and early refusal (R3).** Given a covered valid request with temperature `Some(0.0)` or `Some(0.25)`, when resolved, then `Applied` records `SamplingNotSent`, `greedy_applied` is false, and thinking and wire cap report what was sent; no temperature means no sampling degradation. With `DegradeAndRecord` it may proceed; with `Unsatisfiable::Refuse`, `check_intent` and the normal path return the same sanitized refusal before transport and budget reservation. `PreferGreedy` is the zero-temperature case, not permission to claim greedy was applied. Counting transport and budget spy both stay zero on refusal, with otherwise valid inputs. Test a credential equal to the model id and untrusted prompt text: refusal and diagnostics never echo model ids, credentials or untrusted strings. Check every consumer of any new enum/outcome variant; avoid one if existing representation suffices.

5. **Judge provenance and comparability (R3).** Given the 32.2 `judge_applied` path and a covered Anthropic judge that requested zero temperature, when evaluation uses a fake recorded provider, then per-evaluation output and sidecar report actual recorded sampling (`greedy_applied: false` and `sampling_not_sent`), not the requested value. Preserve recorded, unrecorded, mixed and replay semantics; never invent applied data for old cassettes. Add a user-facing evaluation note that pre- and post-flip evaluations may not be sampling-comparable: requested zero is no longer sent and documented default temperature is 1.0. Do not assert undocumented numeric universal `top_p` or `top_k` defaults. No live re-record or spend; any necessary new report/archive/cassette fields are additive and scoped, and frozen evidence retains its bytes.

6. **Response and regression (R3).** Given fake transport fixtures, when both completion paths receive responses, then the parser remains strict on the documented fields it already reads, treats malformed required fields as malformed, and retains existing unknown-block behavior; add no parsing and do not assume exhaustive cross-version response equivalence. Existing usage, stop reason and model/receipt validation and other providers' request bytes remain unchanged. Planted reds demonstrate that reintroducing sampling, changing thinking or cap, claiming greedy applied, changing the header, and skipping early refusal each fail its specific test, after confirming the plant changed the observed outcome. Every test filter in `verify` executes at least one test; zero matches is failure. Check all consumers of every new enum/outcome variant and honor the kernel stop below.

## Version-bounded model and thinking inventory

This inventory lists every exact Anthropic id in `declares` at refinement HEAD. `O` means omitted `thinking`; `D` means `{type: disabled}`; `B` means `{type: between_tools}`. Covered means only those existing resolved wire shapes, not every shape the vendor table describes. Manual `enabled` and `adaptive` are documented for some models but the current driver does not emit them; adding them is out of scope. Existing projection behavior still controls which covered switch is actually emitted. Caps must be within the note's named-model per-call ceiling (64,000 for 4.5; 128,000 otherwise) and the documented constraints; unsupported shapes/caps refuse rather than silently changing the before bytes. `B` has no extra fields and applies only tool-free, with effort no higher than `high`; the equivalent restriction applies to `D` on Opus 5 and Haiku 5.5. The note describes model families by model name but does not establish dated snapshot IDs as equivalent: those are refused, including ones in old goldens.

| Declared exact model id(s) | Covered resolved shapes under 2026-10-21 | Refused |
|---|---|---|
| `claude-opus-4-5-20251101` | None | All: dated snapshot not established by note |
| `claude-opus-4-6`, `claude-opus-4-7`, `claude-opus-4-8` | O, D | Other shapes or invalid caps |
| `claude-opus-5` | O, D (high or below) | Other shapes, D above high, invalid caps |
| `claude-opus-5-5` | O | All other shapes or invalid caps |
| `claude-sonnet-4-6` | O, D | Other shapes or invalid caps |
| `claude-sonnet-5` | O, D | Other shapes or invalid caps |
| `claude-sonnet-5-5` | O, B (high or below, no extra fields) | Other shapes, B above high, invalid caps |
| `claude-haiku-4-5` | O, D | Other shapes or invalid caps |
| `claude-haiku-4-5-20251001` | None | All: dated snapshot not established by note |
| `claude-haiku-5-5` | O, D (high or below) | Other shapes, D above high, invalid caps |
| `claude-fable-5`, `claude-fable-5-1` | O | All other shapes or invalid caps |

For non-declared ids, admit only an exact undated model expressly named in the note's matrix and only a covered existing driver shape with documented cap; a family grammar match alone, dated alias, unlisted future model or unlisted shape is not evidence. The note also names Fable 5.2, but this ruling does not add a new model or expand pin policy. `max_tokens: 0` is documented for cache population, not normal generation; refuse it for this single-turn generation story rather than infer generation behavior. Do not use a server-tool aggregate cap or batch/SDK limit for this tool-free single call.

## Boundaries and stop conditions

- Boundary A: inventory the reviewed note and operator rulings. Boundary B: commit before bytes, then independently derive and review after bytes before header and sampling cutover. Boundary C: provenance and regression evidence.
- First-party Claude `POST /v1/messages` only; Bedrock and Vertex are excluded. No changes to other provider dialects, pin policy, price, continuation, frozen packets, existing Spirit archives or cassette bytes. No new WIT, dependency or CI. No live vendor calls or spend. Comments and diagnostics contain no ticket references or chronology.
- Forecast kernel delta: **0 lines** (`crates/maos-kernel-core/src` baseline 29,349). If a kernel source change, baseline change, new error requiring a kernel arm, or new dependency is unavoidable, stop for an explicit operator ruling; no kernel exception is delegated. Medium risk: the vendor protocol and evaluation sampling change. `hitl` remains true for independent golden-diff review.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/epic-33-provider-dialects.md`, R3 and Constraints.
- reviewed vendor evidence — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/anthropic-version-2026-10-21-2026-12-18.md`, all sections, retrieved and reviewed 2026-12-18; source URLs and verbatim quotations are in the note.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §2.1 version, thinking and cap rows; §5.2 sampling; §7 S7 and Q2; §9 comparability.
- profile — `xtask/model-profiles.toml`, `[providers.anthropic]` and Claude families; existing facts alone are not a 2026 version contract.
- current fixtures — `crates/maos-providers/tests/fixtures/anthropic_wire_goldens_31_4.txt`.

## Notes

- Decision (2026-12-18, operator-delegated), D1: the reviewed note's explicit new-version examples plus its exact published matrix and cap rules suffice for tool-free single-turn Messages only, subject to this inventory; retain resolved thinking and cap bytes while flipping the header and dropping all three sampling keys. Rationale: this is a bounded operator judgment, not a claim that the vendor published exhaustive version-qualified equivalence.
- Decision (2026-12-18, operator-delegated), D2: uncovered model ids, thinking shapes and caps fail closed before transport through `check_intent`, using a version-bounded profile fact. Rationale: the note's missing universal compatibility matrix cannot authorize family-wide extrapolation or dated aliases.
- Decision (2026-12-18, operator-delegated), D3: refuse unsatisfiable sampling intents; otherwise omit and record sampling and expose actual judge provenance. Rationale: `PreferGreedy` requests zero, but omitted sampling is not greedy and the documented temperature default is 1.0. No universal numeric `top_p`/`top_k` default is assumed; a path requiring one must refuse rather than invent it.
- Decision (2026-12-18, operator-delegated), D4: byte-pin before-goldens first and independently derive and review the after-goldens by the exact header/sampling delta. Rationale: new code must not approve its own output.
- Decision (2026-12-18, operator-delegated), D5: do not infer exhaustive response equivalence; retain strict existing parsing, existing unknown-block behavior and malformed-field rejection, with no new parser. Rationale: the note's response comparison was not found.
- Decision (2026-12-18, operator-delegated), D6: Bedrock and Vertex are excluded. Rationale: the reviewed contract is first-party Messages and partner-platform version behavior differs.
- HEAD code inventory: `crates/maos-providers/src/anthropic.rs:118` sends the old header, `:155` preflights, `:276-286` resolves sampling, `:302-324` records it; the 31.4 projection replaced `NO_SAMPLING` rather than retaining that list. `crates/maos-domain/src/ports/inference.rs:340-353` maps zero to `PreferGreedy`; `crates/maos-bin/src/budget_control.rs:567` checks intent before reservation; `crates/maos-bench/src/distill_eval.rs:1427-1486` aggregates actual `Applied` into `judge_applied`. The existing fixture includes 4.x temperature and 5.x no-temperature bodies.
- Verify: `cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction anthropic_version_2026_10_21 && cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction anthropic_2026_goldens && cargo test --locked --offline -p maos-providers --test recorded_completion_28_4 && cargo test --locked --offline -p maos-bin --test eval_distill_18_3 judge_applied && cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4 && cargo test --locked --offline -p maos-bin --test operator_plane_24 a_request_the_sent_api_version && cargo test --locked --offline -p maos-bin --test eval_distill_18_3 a_judge_the_sent_version && cargo test --locked --offline -p maos-providers --test model_profiles_s3a an_exact_overlay && cargo run --locked --offline -p xtask -- check-kernel-baseline`. Each proposed filter must match at least one test; include early-refusal/budget and planted-red coverage in the named filters or add explicit nonzero filters to the entry and this line.
