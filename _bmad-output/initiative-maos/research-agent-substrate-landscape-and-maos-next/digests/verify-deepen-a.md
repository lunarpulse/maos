claim: A1 — A2A v1.0.x treats input-required and auth-required as resumable interruptions, and completed, failed, canceled and rejected as terminal.
verdict: verified
independent source: https://emissar.ai/learn/a2a-task-lifecycle — Emissar, 2026-09-25.
note: Emissar independently explains the v1.0 lifecycle and confirms all six classifications; actual v1.0 JSON enum names are `TASK_STATE_INPUT_REQUIRED`, etc., not the lowercase v0.3 spellings in the claim.

claim: A2 — A2A extensions can annotate core structures with metadata but cannot add enum values such as task states.
verdict: verified
independent source: https://emissar.ai/learn/a2a-extensions — Emissar, 2026-09-26, updated 2026-10-05.
note: Emissar's technical analysis says new state semantics use metadata on an existing core enum value and extensions must not add enum values; extensions can also add methods and state-machine behavior.

claim: A3 — MCP 2026-07-28 uses an `input_required` response containing requests and client retries with responses, replacing server-initiated requests.
verdict: verified
independent source: https://www.scalekit.com/blog/mcp-elicitation-explained — Scalekit, 2026-11-04.
note: Its technical account identifies `resultType: input_required`, `inputRequests`, and a same-method retry with `inputResponses` and echoed `requestState`, replacing server-initiated calls.

claim: A4 — ACP announced a non-frozen v2 Preview on 2026-11-20 with a `requires_action` session state.
verdict: verified
independent source: https://github.com/Palm1r/llmqore/issues/61 — LLMQore project, 2026-12-07.
note: An independent client project's migration analysis gives the preview date, describes the design as not frozen, and lists `requires_action` among v2 `state_update` states.

claim: A5 — OpenShell v0.1.13 advertises formally verified policy changes using an SMT prover to check agent-proposed changes.
verdict: unverified
independent source: https://nirmata.com/2026/11/12/openshell-policy-ceilings-and-least-privilege-delegation/ — Nirmata, 2026-11-12 (page metadata also says 2026-11-13).
note: Independent technical reporting distinguishes an offline candidate/boundary prover from proposal risk checks, but predates v0.1.13 and explicitly did not check a tagged release; it does not independently establish the release-specific claim or SMT linkage.

claim: A6 — Cedar authorization semantics, validator soundness and symbolic compiler are proved in Lean; Rust is connected by differential random testing, not a proof.
verdict: unverified
independent source: none found within search budget; https://dl.acm.org/doi/10.1145/3663529.3663854 — ACM, publication date not independently retrievable.
note: The ACM publication was inaccessible (HTTP 403); search snippets alone and AWS/project-authored sources do not establish all claimed proof and implementation-linkage details independently.

claim: A7 — AgentAbstain has 263 paired act/abstain tasks and the best model achieved 59.5% paired accuracy.
verdict: unverified
independent source: https://incarceron12-cyber.github.io/skill-bench/papers/2026-07-16-agentabstain-act-abstain-validity/ — Skill Bench, undated.
note: An independent release audit counted 526 records in 263 pairs and reports Gemini 3.1 Pro's 59.5% from the paper, but explicitly could not reproduce the score because original trajectories/results were unavailable; scoring-validity limitations are also identified.
