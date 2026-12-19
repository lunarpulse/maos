---
id: 1
type: story
title: "Operators can record verifiable bounded vendor exchanges"
parent: epic-36-vendor-captures-and-system-prompt-evidence
covers: ["R1"]
after: []
refined: true
hitl: false
risk: high
review: review
done_checkpoint: true
---
# Operators can record verifiable bounded vendor exchanges

## Description
An operator can explicitly run a bounded recorder for all four vendor paths, verify evidence offline and separately promote reviewed evidence. High risk: an error can incur spend, leak credentials, or misrepresent synthetic material as a vendor observation (R1).

## Acceptance criteria
**Operator scope decision 2026-12-19:** Actual live vendor captures and replacement of production goldens are out of scope for this story and epic closure; vendor interoperability is unverified. The offline tooling, fake-transport tests, provenance and privacy safeguards below remain required. AC7–8's promotion tests and documentation exercise the offline review controls; they do not require producing a capture or replacing any production golden.
1. **Given** the opt-in `xtask capture-vendor` command, **when** a live capture is requested without an explicitly named key environment variable, a present nonempty value, an explicit positive finite USD cap, an explicit vendor and exact model ID for every planned call, or bounded priced inputs and outputs, **then** fail before any transport call; never discover credentials implicitly or put their value in arguments, diagnostics or persisted output. A missing, invalid or unknown price or charge likewise refuses. Offline tests exercise each refusal and an accepted fake-transport control (R1).
2. **Given** an explicitly supplied checked-in price profile with per-model input/output rates, applicable charges, USD currency, effective date, expiry date and source, **when** each call or retry is about to dispatch, **then** calculate a conservative worst-case liability for that attempt from actual bounded request size, declared maximum output and all applicable charges, add all previous attempted liabilities without assuming failed requests were free, and reject the attempt before dispatch if the total would exceed the cap. No unpriced or unbounded path is allowed; disable automatic retries or count and bound each attempt. Use exact money arithmetic and round upward. A profile outside its effective/expiry dates or lacking explicit operator confirmation of current rates and charges is refused. Tests cover equality, one unit over, unknown/stale/unconfirmed pricing, continuation, failures and retries, and prove no extra dispatch. Record reserved estimate and observed usage separately; the cap is only as reliable as the operator-confirmed price and vendor limits, not a guarantee about billing.
3. **Given** the same complete required inputs and price profile, **when** `--dry-run` is requested, **then** display the ordered vendor, endpoint, model, token bounds, per-call and cumulative worst-case USD estimates and whether the plan fits, without network calls, writes of captures or disclosure of the key. Test the plan and an over-cap refusal with a counting fake transport.
4. **Given** request/response legs from the recorder, **when** recording, **then** produce a checked-in versioned fixture schema for an ordered sequence containing scenario, vendor, endpoint, exact requested and response-echoed model (or explicit unavailable marker), API version header (or explicit unavailable marker), UTC timestamps, HTTP status, permitted headers, response request-ID header (or explicit unavailable marker), request and response bodies, tool version, per-leg estimates/usage and a digest chain binding all fields and ordering. Capture the request ID only after the scrub policy below; use explicit unavailable markers, never invented headers or models. The operator retains the final digest independently of the fixture, outside the recorder's output directory and repository. Tests exercise multiple legs, absent optional vendor headers and exact replay of unchanged signed artifacts.
5. **Given** request and response data, errors or logs, **when** sanitized before any persistence or display, **then** drop authorization, cookies, API keys and secret-bearing headers; replace the actual key wherever it appears, including nested strings and free text, and reject or redact strings matching documented vendor key patterns; remove account, organization and project identifiers in headers and bodies; retain only an allowlist of necessary response headers. Preserve a response request ID only when it passes documented safe-character/length checks and contains no key or account identifier; otherwise record an explicit redacted marker. Scrub URLs, query strings, diagnostics and errors too; never emit raw bodies on failures. Use harmless operator-provided prompt/tool inputs. Unknown opaque content that cannot be safely inspected is rejected rather than persisted. If redaction touches a signed or replay-required artifact, discard the candidate and refuse promotion. Tests plant the key and key-shaped strings in headers, nested bodies, URLs and error paths, assert absence from files and output, and include a planted-red control that fails if a leak reaches either.
6. **Given** a fixture and a separately retained trusted final anchor, **when** `xtask check-vendor-capture` verifies it, **then** validate schema, all provenance fields, complete request/response pairs, chain sequence and anchor. Report a matching but unreviewed candidate as unreviewed, never accepted evidence; reject missing, changed, reordered, hand-authored or synthetic-labelled material as *accepted capture evidence* unless it matches the trusted anchor and independent review requirements. Tests individually tamper vendor, endpoint, requested/echoed model, version header, timestamp, request ID, tool version, every leg's request/response, sequence order, digest and anchor; also test missing legs, hand-authored material and synthetic labels. A fixture plus recomputed chain without the original external anchor must fail. The verifier reports pre-existing synthetic fixtures as synthetic, never accepted live evidence, and leaves their bytes and uses unchanged.
7. **Given** a structurally verified but unreviewed capture candidate, **when** `xtask promote-vendor-capture` is invoked separately, **then** require the independently retained anchor plus a named approver distinct from the recorder, review date and explicit origin/privacy acceptance; record that attestation bound to the candidate digest and only then promote it to a golden. Missing, altered or self-approval and changed candidate fail; no capture command silently promotes. Test positive and negative promotion flows entirely offline. A digest and reviewer attestation provide tamper evidence and documented review, not cryptographic proof of vendor origin; an operator with a fabricated anchor and approval can forge them.
8. **Given** an injectable transport, **when** offline tests run the complete tool including all four vendor paths, **then** they use only deterministic fake transports, exercise real request/response recording, multi-leg continuations and replay without any network or credentials, and check the spend, privacy, provenance and promotion failure paths above. The command is not invoked by CI or prepush. Document operator invocation, price confirmation, anchor custody, privacy review, dry-run and promotion in the normal user-facing location; no vendor capture is produced by this story.

## Boundaries
No paid run, vendor credentials, fixture replacement, provider policy change, new dependency, Cargo.toml, WIT or CI edits without a new operator decision. Existing synthetic fixtures stay in place. Preserve existing accounting, signed artifacts, continuation isolation and audit limitations. Forecast kernel delta 0; measure before and after and stop if growth is necessary. Extra high-risk check: an independent reviewer traces a planted secret through fake response, logs, candidate and promotion; no unsafe value may escape.

## Verification
The builder creates the named integration test target and its offline fake transport as part of this story; every test command must report a nonzero count. Demonstrate the planted-red leak and provenance mutations before the corresponding fixes, then rerun green.

```sh
cargo test --locked --offline -p xtask --test vendor_capture_36_1
cargo run --locked --offline -p xtask -- check-kernel-baseline
```

Record pre/post physical kernel source line counts, baseline equality at 29,349, focused test counts and the independent privacy review. The existing kernel gate additionally checks file set and hashes.

## References
- parent — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence.md`, R1, Constraints and D3–D4.

## Notes
| Decision | Ruling | Reason |
|---|---|---|
| D1 | Operator instruction 2026-12-19: use best judgment. Use opt-in xtask commands; no automatic or CI/prepush live execution. | Explicit and separately authorized spend. |
| D2 | Operator instruction 2026-12-19: use best judgment. Require operator confirmation that the checked-in price profile is current for the exact models and all applicable charges before dispatch; missing, stale, unknown or unconfirmed prices fail closed. | A static price file cannot establish present vendor rates. |
| D3 | Operator instruction 2026-12-19: use best judgment. Keep request IDs only after safety checks; otherwise mark redacted. Preserve required artifacts byte-for-byte or discard the candidate. | Balance traceability with privacy without corrupting replay. |
| D4 | Operator instruction 2026-12-19: use best judgment. Verify capture evidence against an independently retained digest and named independent review; synthetic classification is separate from acceptance. | A self-contained hash or label cannot prove origin. |
| D5 | Operator instruction 2026-12-19: use best judgment. No default models, caps, keys or real capture; live approvals belong to the later vendor stories. | No credentials or spend approval exist here. |

Current-tree orientation, measured 2026-12-19: `xtask/src/main.rs` 1,591 lines; `xtask/src/check_kernel_baseline.rs` 530; `crates/maos-providers/src/lib.rs` 79, `openai.rs` 1,560, `anthropic.rs` 1,665, `gemini.rs` 450 and `tool_turn.rs` 1,224; `crates/maos-domain/src/lib.rs` 276. Existing provider tests use injected `IoSubsystemPort` fakes; `xtask/Cargo.toml` already includes serde, SHA-256, chrono and clap. `xtask/kernel-core-baseline.toml` pins 29,349 lines. Re-measure touched locations at implementation; this forecast makes no kernel change.
