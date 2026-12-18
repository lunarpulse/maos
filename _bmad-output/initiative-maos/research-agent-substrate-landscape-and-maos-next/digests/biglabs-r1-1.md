# Digest: Microsoft, OpenAI, Anthropic — round 1

## Findings

Undated pages were accessed on 2026-12-18; the access date establishes what the live page displayed, not when a feature or price was last changed. Freshness of undated content cannot be independently verified.

### Microsoft Foundry Agent Service
- [1, 6, 7] Foundry is a Microsoft-managed service for prompt, voice, and code-based hosted agents; hosted code can be packaged as a container image or source zip and can use Microsoft Agent Framework, LangGraph, OpenAI Agents SDK, Claude Agent SDK, or custom code. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/overview | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [1, 7] Voice agents are generally available, while specified voice delegation and handoff features require preview opt-in; A2A 1.0 is generally available while A2A 0.3 is preview. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/overview | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [2, 3] Hosted agents support bring-your-own Azure VNet, with each session running in a VM-isolated sandbox; agent identity, Azure RBAC, and content filters are provided. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/overview | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [3, 6, 7] Toolboxes expose curated tools through a shared managed MCP endpoint with centralized authentication, governance, and versioning; connections support keys, managed identity, and configured OAuth on-behalf-of. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/overview | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [4, 8, 9] Hosted agents have session-level state persistence and tracing, metrics, evaluations, and Application Insights integration; agent versions are snapshotted for comparison and rollback. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/overview | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [7, 10] Foundry supports multiple catalog models but the hosted path uses Foundry endpoints; prompt agents incur inference and tool charges, hosted agents additionally incur container compute charges, and no numeric rates are specified on this page. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/overview | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: pricing

### Microsoft Agent Framework
- [1, 6, 7] Agent Framework is an open-source SDK for agents using tools and interacting with users and other agents; the FAQ lists Python and C#/.NET and support for multiple AI providers. | source: https://learn.microsoft.com/en-us/agent-framework/support/faq | publisher: Microsoft | pub: 2026-10-26 | accessed: 2026-12-18 | confidence: high | class: features

### Microsoft Entra Agent ID and Agent 365
- [3, 4, 7] Entra Agent ID provides agent identities and parent-child identity blueprints, OAuth 2.0, MCP and A2A integration, authentication and activity logs, and third-party integration via sidecar or workload identity federation. | source: https://learn.microsoft.com/en-us/entra/agent-id/what-is-microsoft-entra-agent-id?branch=main | publisher: Microsoft | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: features
- [3, 5, 6] Agent 365 provides an agent inventory including discovered shadow agents, RBAC and ABAC, conditional access, owner attestation and lifecycle governance; published Foundry agents synchronize to its registry. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/concepts/agent-365-integration?bc=/microsoft-agent-365/breadcrumb/agent365/toc.json&toc=/microsoft-agent-365/toc.json | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [4, 5, 10] Foundry activity does not flow to Agent 365 until the tenant has a license and an administrator enables it and accepts terms; hosted-agent telemetry additionally needs SDK configuration and Entra permissions. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/concepts/agent-365-integration?bc=/microsoft-agent-365/breadcrumb/agent365/toc.json&toc=/microsoft-agent-365/toc.json | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [2, 4] Agent 365 telemetry from Foundry reaches a public Agent 365 endpoint because Private Link is not supported for that flow; tenant geography rather than Foundry resource region governs Agent 365 storage. | source: https://learn.microsoft.com/en-us/azure/foundry/agents/concepts/agent-365-integration?bc=/microsoft-agent-365/breadcrumb/agent365/toc.json&toc=/microsoft-agent-365/toc.json | publisher: Microsoft | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [10] Entra Agent ID is available to Entra customers; Agent 365 requires a per-user license, and extending Microsoft security features to agents requires Microsoft 365 E7 according to the identity overview. | source: https://learn.microsoft.com/en-us/entra/agent-id/what-is-microsoft-entra-agent-id?branch=main | publisher: Microsoft | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: pricing

### OpenAI Agents SDK and sandbox agents
- [1, 2, 7] Sandbox agents are available in the Python and TypeScript Agents SDKs and separate an application-operated agent harness from sandbox compute; clients include Unix-local, Docker, and hosted-provider environments. | source: https://platform.openai.com/docs/guides/agents/sandboxes | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [2, 3, 5] The documented harness owns tool routing, handoffs, approvals, tracing, recovery and run state, and can retain sensitive auth and billing outside the sandbox; provider-specific integrations manage mounts and credential handling. | source: https://platform.openai.com/docs/guides/agents/sandboxes | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [6, 7, 8] SandboxAgent supports tools, handoffs, MCP, guardrails and hooks; capabilities include shell, filesystem, skills from local directories or Git, compaction, and memory; sessions can be reconnected through saved state or snapshots. | source: https://platform.openai.com/docs/guides/agents/sandboxes | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [1, 7] OpenAI distinguishes SDK sandbox agents, where the application runs the harness, from an OpenAI-managed harness available via its Agents API. | source: https://platform.openai.com/docs/guides/agents/sandboxes | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [10] OpenAI's undated live pricing page lists standard GPT-6.1 Terra short-context input at $1 and output at $5 per million tokens, excluding other charges; short context applies through 272,000 input tokens. | source: https://platform.openai.com/docs/pricing?latest-pricing=standard&legacy-pricing=standard | publisher: OpenAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing

### Anthropic Claude Agent SDK and Managed Agents
- [1, 6, 7] The Python and TypeScript Agent SDK operates a Claude Code binary and supports built-in tools, hooks, subagents, MCP, permissions, sessions, skills and local-path plugins; Anthropic's Commercial Terms govern use except for separately licensed components. | source: https://platform.claude.com/docs/en/agent-sdk/overview | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [1, 2] Anthropic describes Managed Agents as an Anthropic-hosted harness with either Anthropic-managed cloud sandbox or self-hosted sandbox execution; separate self-hosted SDK hosting runs a subprocess for each session. | source: https://platform.claude.com/docs/en/agent-sdk/hosting | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [2, 3] The SDK hosting guide describes container isolation and names Docker, gVisor and Firecracker as self-hosted options; it directs production users to an egress proxy for domain allowlists, credential injection and request logging. | source: https://platform.claude.com/docs/en/agent-sdk/hosting | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [2, 8] SDK transcripts, memory and artifacts are local by default; SessionStore mirrors only transcripts, and failed mirror batches are dropped with a mirror_error while execution continues. | source: https://platform.claude.com/docs/en/agent-sdk/hosting | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [3, 5, 7] SDK permissions control automatic versus approval-required tool use; SDK subagents can handle focused subtasks, and MCP connects external tools and data. | source: https://platform.claude.com/docs/en/agent-sdk/overview | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [4, 9] The SDK inherits OpenTelemetry environment configuration for spans, metrics and logs; the hosting guide says traces require an enhanced-telemetry beta flag, and prompt text and tool inputs are not exported by default. | source: https://platform.claude.com/docs/en/agent-sdk/hosting | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [6] Plugins can package skills, agents, hooks, and MCP servers, and marketplaces or remote repositories can distribute them; SDK loading accepts local paths only, so remote plugins must first be downloaded. | source: https://platform.claude.com/docs/en/agent-sdk/plugins | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [7, 10] The hosting guide requires outbound HTTPS to Anthropic or supported Bedrock/Google endpoints, so self-hosting the SDK is not evidence of air-gapped inference. | source: https://platform.claude.com/docs/en/agent-sdk/hosting | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [10] Anthropic's undated live pricing page lists Claude Sonnet 5.5 base input at $2 and output at $10 per million tokens; server-side tools can incur additional usage charges. | source: https://platform.claude.com/docs/en/about-claude/pricing | publisher: Anthropic | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing

## Contradictions

- No direct contradiction established. The Foundry overview describes VNet isolation, while its Agent 365 integration documentation separately says Agent 365 telemetry reaches a public endpoint without Private Link; those statements concern different traffic paths, not necessarily incompatible claims: https://learn.microsoft.com/en-us/azure/foundry/agents/overview and https://learn.microsoft.com/en-us/azure/foundry/agents/concepts/agent-365-integration?bc=/microsoft-agent-365/breadcrumb/agent365/toc.json&toc=/microsoft-agent-365/toc.json.

## Leads

- OpenAI Agent Builder migration, Agents API managed sandbox and Codex cloud architecture, approvals, egress and data-retention details need direct primary-source investigation; the agent overview returned HTTP 404 after redirect and Codex security read returned navigation rather than the relevant article body.
- Check Anthropic Managed Agents availability, execution isolation technology, sandbox runtime specifics and marketplace governance against their dedicated documentation.
- Check Microsoft framework license and version status in the repository or release history, and quantify per-service and Agent 365 licensing.
- Investigate audit-log integrity, signing and attestation, spend caps and kill switches separately for each offering; current sources do not substantiate those guarantees.
- Seek dated changelogs and unresolved issue histories before describing trajectory, adoption, or recurring complaints.

## Looked for, not found

- Microsoft: numeric Foundry and Agent 365 prices; framework exact license; comprehensive preview/GA states; agent signing, tamper-evident audit, precise egress policies, budget caps and kill switches; offline/air-gapped deployment; measured migration cost.
- OpenAI: direct AgentKit builder, connector registry and eval details; Codex cloud runtime details; independent agent identities, signing and tamper-evident provenance; exact egress guarantees, agent budget and kill switch; SDK license, compatibility, model neutrality, self-hosted air-gapped inference, current container charges and migration costs.
- Anthropic: Managed Agents GA/preview state, its actual sandbox isolation implementation and pricing; stand-alone sandbox runtime specifics; agent-specific identity, tamper evidence and signing, spend caps and kill switch; general model agnosticism, air-gapped inference and migration cost.
- All vendors: representative recurring user complaints, adoption metrics and recent release chronology were not established from the opened sources; undated documents lack independent freshness evidence.

## Sources read

1. https://learn.microsoft.com/en-us/azure/foundry/agents/overview — Microsoft, 2026-12-16.
2. https://learn.microsoft.com/en-us/azure/foundry/agents/concepts/agent-365-integration?bc=/microsoft-agent-365/breadcrumb/agent365/toc.json&toc=/microsoft-agent-365/toc.json — Microsoft, 2026-12-16.
3. https://learn.microsoft.com/en-us/entra/agent-id/what-is-microsoft-entra-agent-id?branch=main — Microsoft, 2026-12-08.
4. https://learn.microsoft.com/en-us/agent-framework/support/faq — Microsoft, 2026-10-26.
5. https://platform.openai.com/docs/guides/agents/overview — OpenAI, undated; failed after redirect with HTTP 404, no content used.
6. https://platform.openai.com/docs/guides/agents/sandboxes — OpenAI, undated; live page accessed 2026-12-18.
7. https://platform.openai.com/docs/pricing?latest-pricing=standard&legacy-pricing=standard — OpenAI, undated; live page accessed 2026-12-18.
8. https://developers.openai.com/codex/agent-approvals-security — OpenAI, undated; redirected to navigation-only content, no substantive article claim used.
9. https://platform.claude.com/docs/en/agent-sdk/overview — Anthropic, undated; live page accessed 2026-12-18.
10. https://platform.claude.com/docs/en/agent-sdk/hosting — Anthropic, undated; live page accessed 2026-12-18.
11. https://platform.claude.com/docs/en/agent-sdk/plugins — Anthropic, undated; live page accessed 2026-12-18.
12. https://platform.claude.com/docs/en/about-claude/pricing — Anthropic, undated; live page accessed 2026-12-18.
