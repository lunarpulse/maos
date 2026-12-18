# Digest: OpenAI — round 2

## Findings

Undated live documentation and repository pages were accessed on 2026-12-18; that access date is the evidence for their current contents, not a publication or last-updated date. Their age cannot be independently established against the freshness bars.

### AgentKit and evaluation
- [axis 1] Agent Builder shut down on November 30, 2026; OpenAI directs users to migrate workflows and re-establish safeguards. | source: https://developers.openai.com/api/docs/guides/agent-builder-safety | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 9] The trace-grading workflow through the OpenAI Evals dashboard also shut down on November 30, 2026; OpenAI says Agents SDK traces can still be inspected and points to repeatable application-level workflow tests. | source: https://developers.openai.com/api/docs/guides/trace-grading | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Hosted Responses shell
- [axis 1] The Responses API offers OpenAI-managed shell containers and separately supports a shell runtime operated by the application; this shell tool is not available through Chat Completions. | source: https://developers.openai.com/api/docs/guides/tools-shell | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] The hosted shell is currently Debian 12, does not support interactive TTY or sudo, and permits container reuse across Responses API requests. | source: https://developers.openai.com/api/docs/guides/tools-shell | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] Hosted shell containers have outbound network access disabled by default; enabling it requires an organization-level admin allowlist and an explicit network policy on the request. | source: https://developers.openai.com/api/docs/guides/tools-shell | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 10] OpenAI lists hosted shell and Code Interpreter container prices per 20-minute session as $0.03 for 1 GB, $0.12 for 4 GB, $0.48 for 16 GB and $1.92 for 64 GB; eligible sessions are billed per minute with a five-minute minimum. | source: https://developers.openai.com/api/docs/pricing.md | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing

### Codex
- [axis 1] The public Codex repository identifies its principal language as Rust and its license as Apache-2.0; the CLI runs locally, while Codex Web is a separate cloud-based agent. | source: https://github.com/openai/codex | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 5] OpenAI's managed-configuration documentation describes read-only, workspace-write and full-access sandbox modes and centrally configurable approval and sandbox guardrails. | source: https://developers.openai.com/codex/enterprise/managed-configuration | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 11] An issue opened November 29 and still open when read reports that CLI 0.172.0 returned a usage-limit error after reset while displaying a full weekly allowance; this is a user report, not a confirmed accounting defect. | source: https://github.com/openai/codex/issues/64609 | publisher: GitHub user, openai/codex issue tracker | pub: 2026-11-29 | accessed: 2026-12-18 | confidence: high | class: sentiment
- [axis 11] A separate open November 18 issue reports a missing five-hour quota display and unexpectedly rapid weekly quota depletion on CLI 0.163.0; the reporter explicitly could not determine whether accounting or reporting was wrong. | source: https://github.com/openai/codex/issues/62365 | publisher: GitHub user, openai/codex issue tracker | pub: 2026-11-18 | accessed: 2026-12-18 | confidence: high | class: sentiment

### Agents SDK
- [axis 7] The Python SDK provides agents-as-tools and handoffs, MCP tool calling, guardrails and human-in-the-loop mechanisms; it uses Responses by default for OpenAI models. | source: https://openai.github.io/openai-agents-python/ | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] The SDK supports non-OpenAI models, including LiteLLM and Any-LLM adapters, but describes both third-party adapters as best-effort beta integrations. | source: https://openai.github.io/openai-agents-python/models/ | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 8] SDK sessions provide persistent working conversation context, while sandbox agents offer resumable sandbox sessions; this does not establish arbitrary durable workflow replay. | source: https://openai.github.io/openai-agents-python/ | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 4] SDK tracing is enabled by default and records model generations, tools, handoffs and guardrails; custom processors can export traces elsewhere or replace the default destination. | source: https://openai.github.io/openai-agents-python/tracing/ | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 4] OpenAI states tracing is unavailable for organizations using its APIs under a Zero Data Retention policy. | source: https://openai.github.io/openai-agents-python/tracing/ | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

## Contradictions
- OpenAI's live tracing documentation describes a traces dashboard and recording (https://openai.github.io/openai-agents-python/tracing/), while its trace-grading page says the Evals dashboard grading workflow shut down November 30, 2026 (https://developers.openai.com/api/docs/guides/trace-grading). These refer to distinct capabilities: trace inspection is not evidence the old dashboard grading workflow still operates.
- An SDK can use third-party model adapters (https://openai.github.io/openai-agents-python/models/), yet the same vendor's hosted shell specifically uses the OpenAI Responses API (https://developers.openai.com/api/docs/guides/tools-shell); SDK provider portability should not be conflated with portability of hosted tools.

## Leads
- The OpenAI documentation navigation identifies an Agents API with hosted and self-hosted sandbox, lifecycle, security, MCP, multi-agent, and observability pages: https://learn.chatgpt.com/api/docs/guides/agents-api/overview and https://learn.chatgpt.com/api/docs/guides/agents-api/environments/openai-hosted. These pages were discovered but not read; their existence in navigation alone is not evidence of availability, isolation guarantees, pricing, or status.
- Agent Builder migration guide: https://developers.openai.com/api/docs/guides/agent-builder/migrate-from-agent-builder. Check replacement, exportability and connector behavior directly.
- Investigate Codex app-server, multi-agent, skills distribution, detailed OS sandbox implementations, cloud network and enterprise audit controls from their dedicated documentation.
- Investigate independently whether usage-limit reports persist in newer versions; the sampled issue set cannot establish which complaint is most common.

## Looked for, not found
- A search for AgentKit connector registry and current Guardrails found no directly read, current evidence of Connector Registry or ChatKit status; absence here is not evidence that either product is absent.
- A search for Codex 2026 complaints yielded several rate-limit reports, but the two independently read reports do not establish prevalence or a confirmed root cause.
- A search for SDK LiteLLM and Temporal surfaced LiteLLM, sessions and tracing, but no directly verified Temporal integration in the sources read.
- Searches for hosted container security and pricing did not establish the underlying kernel or hypervisor isolation technology, a general session maximum, agent identity, tamper-evident audit, signing/attestation, or an organization-wide kill switch.
- The sandbox and enterprise documentation URLs redirected to large pages whose navigation dominated the returned extract; precise platform-specific sandbox implementation and managed-policy precedence were not verified from the visible extracts.

## Sources read
1. https://developers.openai.com/api/docs/guides/agent-builder-safety — OpenAI, undated.
2. https://developers.openai.com/api/docs/guides/tools-shell — OpenAI, undated.
3. https://developers.openai.com/api/docs/pricing.md — OpenAI, undated.
4. https://developers.openai.com/codex/enterprise/managed-configuration — OpenAI, undated; redirected to https://learn.chatgpt.com/docs/enterprise/managed-configuration.
5. https://developers.openai.com/codex/concepts/sandboxing/ — OpenAI, undated; redirected to https://learn.chatgpt.com/docs/sandboxing.
6. https://github.com/openai/codex — OpenAI, undated.
7. https://openai.github.io/openai-agents-python/models/ — OpenAI, undated.
8. https://openai.github.io/openai-agents-python/ — OpenAI, undated.
9. https://openai.github.io/openai-agents-python/tracing/ — OpenAI, undated.
10. https://developers.openai.com/api/docs/guides/trace-grading — OpenAI, undated.
11. https://github.com/openai/codex/issues/64609 — GitHub user, 2026-11-29; updated 2026-12-05.
12. https://github.com/openai/codex/issues/62365 — GitHub user, 2026-11-18.
