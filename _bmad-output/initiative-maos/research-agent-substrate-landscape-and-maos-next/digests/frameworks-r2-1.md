# Digest: open-source agent frameworks and durable execution — round 2

## Findings

Undated live documentation and repositories below were observed on 2026-12-18; the access date is snapshot evidence, not proof of the date a feature shipped. Microsoft’s April announcement is **stale** for current feature and trajectory status. No latest-version assertion is made from an undated README.

### LangGraph Platform / LangSmith Deployment
- [axis 10] LangSmith lists Developer at $0 per seat/month with 5,000 base traces, Plus at $39 per seat/month with 10,000 base traces, and Enterprise at custom pricing; usage after included traces is pay-as-you-go. | source: https://www.langchain.com/pricing | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing
- [axis 1] The pricing page reserves self-hosted and hybrid deployment for Enterprise, while Plus lists Agent Server access. | source: https://www.langchain.com/pricing | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 3] Enterprise lists custom SSO, attribute-based access control, and role-based access control. | source: https://www.langchain.com/pricing | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Agent Server documents A2A and MCP endpoint groups alongside assistants, threads, stateless runs and persistent store APIs. | source: https://docs.langchain.com/langsmith/server-api-ref | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 3] LangSmith deployments require an organization-valid LangSmith API key in the X-Api-Key header, according to the Agent Server API reference; this does not describe every possible standalone-server authentication configuration. | source: https://docs.langchain.com/langsmith/server-api-ref | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Temporal
- [axis 7] Temporal’s Python OpenAI Agents SDK integration runs the agent loop, tool selection and handoffs inside a workflow and model calls as activities; completed model activities are not repeated on workflow replay. | source: https://docs.temporal.io/develop/python/integrations/openai-agents | publisher: Temporal | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] The integration requires I/O-performing tools to be backed by an activity or Nexus operation; ordinary function tools run inside the workflow and must be deterministic, while LocalShellTool and ComputerTool are unsupported. | source: https://docs.temporal.io/develop/python/integrations/openai-agents | publisher: Temporal | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Nested OpenAI SDK agents used as tools are supported, and their model calls become activities; the plugin also registers configured MCP server and sandbox providers. | source: https://docs.temporal.io/develop/python/integrations/openai-agents | publisher: Temporal | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 1] Temporal’s documented OpenAI integration moved into a separate package and its version 2 upgrade has breaking changes; the docs advise finishing open runs or using Worker Versioning. | source: https://docs.temporal.io/develop/python/integrations/openai-agents | publisher: Temporal | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: features

### Letta
- [axis 8] Agent File packages agent system prompts, editable memory, tool code and schemas, and LLM settings for checkpointing and transfer between compatible implementations. | source: https://github.com/letta-ai/agent-file | publisher: Letta | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [axis 7] Letta documents importing an .af file into a Letta server via ADE, Python or TypeScript SDK, or REST; the format repository is Apache-2.0. | source: https://github.com/letta-ai/agent-file | publisher: Letta | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 10] The .af repository proposes portability across compatible frameworks, but the concrete import examples documented on the retrieved page are Letta-server examples, not evidence of independent framework adoption. | source: https://github.com/letta-ai/agent-file | publisher: Letta | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### CrewAI
- [axis 1] CrewAI’s open-source Python framework is MIT-licensed and distinguishes role-based multi-agent Crews from event-driven Flows; its commercial AMP Suite adds a control plane for deployment, observability and governance, with on-premises and cloud options. | source: https://github.com/crewAIInc/crewAI | publisher: CrewAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 10] CrewAI’s pricing page lists Basic as free with 50 workflow executions per month and Enterprise as custom-priced. | source: https://crewai.com/pricing | publisher: CrewAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing
- [axis 3] CrewAI lists Enterprise SSO, RBAC, workload identity, PII redaction and policies, with deployment in CrewAI cloud, a customer VPC or customer infrastructure. | source: https://crewai.com/pricing | publisher: CrewAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 5] CrewAI’s pricing comparison lists human-in-the-loop input and export as MCP server in both Basic and Enterprise; its text does not establish that all governance controls are in the open-source core. | source: https://crewai.com/pricing | publisher: CrewAI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### OpenHands
- [axis 1] The current OpenHands repository identifies its Agent Canvas as a self-hosted control center with an MIT repository license, supporting local, Docker, VM, remote and cloud agent backends. | source: https://github.com/OpenHands/OpenHands | publisher: OpenHands | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] OpenHands explicitly warns that running its agent server without a sandbox grants access to the machine’s filesystem; its multi-sandbox option runs each new conversation in a separate Docker container with its own Agent Server and tools. | source: https://github.com/OpenHands/OpenHands | publisher: OpenHands | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Agent Canvas supports OpenHands and third-party ACP-compatible agents, including Claude Code, Codex, Gemini CLI, Pi and OpenCode, and can use different local, remote or cloud backends. | source: https://github.com/OpenHands/OpenHands | publisher: OpenHands | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Goose and oi-kit
- [axis 1] Goose’s Apache-2.0 repository states that the project is part of the Agentic AI Foundation at the Linux Foundation. | source: https://github.com/aaif-goose/goose | publisher: Goose maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Goose connects tools through MCP and exposes itself as an ACP agent subprocess, streaming responses, tool activity and permission requests to a client. | source: https://github.com/aaif-goose/goose | publisher: Goose maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 6] Its reusable oi-kit is alpha: Rust provides the complete agent runtime, whereas Python and Kotlin bindings currently cover model providers, streaming and conversation compaction; the application owns policies and storage. | source: https://github.com/aaif-goose/goose | publisher: Goose maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Dapr Agents
- [axis 1] Dapr Agents is an Apache-2.0 Python framework in the Dapr/CNCF project with workflow-based orchestration and Kubernetes deployment. | source: https://github.com/dapr/dapr-agents | publisher: Dapr maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Dapr Agents supports agent-to-agent service invocation and loosely coupled pub/sub collaboration; loaded sidecar MCPServer tools are auto-discovered and wrapped as workflow tools unless disabled or filtered. | source: https://github.com/dapr/dapr-agents | publisher: Dapr maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 3] The repository says Dapr can scope access to a database or message broker to selected app deployments and that Dapr Agents uses mTLS for underlying component communication. | source: https://github.com/dapr/dapr-agents | publisher: Dapr maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 9] The repository describes distributed tracing for service-to-service invocation and built-in observability for agent systems. | source: https://github.com/dapr/dapr-agents | publisher: Dapr maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Microsoft Agent Governance Toolkit / Agent OS
- [axis 1] Microsoft announced the MIT-licensed Agent Governance Toolkit as seven independently installable packages in April 2026, with foundation governance an aspiration at that date, not an established transfer; this announcement is stale for current status. | source: https://opensource.microsoft.com/blog/2026/04/02/introducing-the-agent-governance-toolkit-open-source-runtime-security-for-ai-agents/ | publisher: Microsoft | pub: 2026-04-02 | accessed: 2026-12-18 | confidence: medium | class: trajectory
- [axis 3] Microsoft describes Agent OS as a stateless action-interception policy engine supporting YAML, OPA Rego and Cedar, and describes execution rings and a kill switch in Agent Runtime; the source is a stale vendor announcement, not independent verification of complete mediation. | source: https://opensource.microsoft.com/blog/2026/04/02/introducing-the-agent-governance-toolkit-open-source-runtime-security-for-ai-agents/ | publisher: Microsoft | pub: 2026-04-02 | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 4] Microsoft describes DID/Ed25519 agent identity and signed marketplace plugins with manifest verification and capability gating; its framework integrations use native extension points, making coverage dependent on those integrations rather than evidence of an OS-level security boundary. | source: https://opensource.microsoft.com/blog/2026/04/02/introducing-the-agent-governance-toolkit-open-source-runtime-security-for-ai-agents/ | publisher: Microsoft | pub: 2026-04-02 | accessed: 2026-12-18 | confidence: medium | class: features

## Contradictions

No direct factual contradiction established between the sources read. Scope differences matter: Microsoft’s announcement claims interception of every agent action, while it also says integrations hook framework-native extension points; these statements do not prove mediation of actions bypassing those hooks (https://opensource.microsoft.com/blog/2026/04/02/introducing-the-agent-governance-toolkit-open-source-runtime-security-for-ai-agents/). Similarly, .af is described as portable between compatible frameworks, but examples only establish Letta import (https://github.com/letta-ai/agent-file).

## Leads

- Verify latest dated releases for every framework and engine, including whether repository README state is released rather than unreleased main-branch code.
- Check Temporal’s Pydantic AI integration, human approval signal pattern, engine license and cloud versus self-hosted operation using its official docs and release pages.
- Follow Microsoft toolkit repository releases and tests for actual interception boundaries, security isolation, plugin signing verification and adoption since the stale announcement.
- Check LangSmith audit-log availability and standalone server licensing; inspect CrewAI audit-log documentation and OpenHands SDK/runtime licensing separately from Agent Canvas.
- Inspect Letta server repository and .af third-party implementations; verify Goose recipes/subagents and Dapr SPIFFE identity at documented trust boundaries.

## Looked for, not found

- The Letta Agent File search and its upstream repository did not establish a named independent non-Letta framework implementing .af import/export; this is a search-limited absence, not proof no adopter exists.
- Searches for 2026 agent kernels returned Microsoft Agent OS and Open Agent Kernel, but the latter’s implementation and enforcement boundaries were not read; no assertion of equivalent kernel isolation is justified.
- The requested current latest-release versions and dates, Temporal engine license, standalone LangSmith licensing, Dapr Agents SPIFFE specifics, and OpenHands SDK/enterprise terms were not verified within the source/call budget.

## Sources read

1. https://www.langchain.com/pricing — LangChain, undated; observed 2026-12-18.
2. https://docs.temporal.io/develop/python/integrations/openai-agents — Temporal, updated 2026-12-08.
3. https://github.com/letta-ai/agent-file — Letta, undated; observed 2026-12-18.
4. https://github.com/crewAIInc/crewAI — CrewAI, undated; observed 2026-12-18.
5. https://github.com/OpenHands/OpenHands — OpenHands, undated; observed 2026-12-18.
6. https://github.com/aaif-goose/goose — Goose maintainers, undated; observed 2026-12-18.
7. https://github.com/dapr/dapr-agents — Dapr maintainers, undated; observed 2026-12-18.
8. https://opensource.microsoft.com/blog/2026/04/02/introducing-the-agent-governance-toolkit-open-source-runtime-security-for-ai-agents/ — Microsoft, 2026-04-02; stale.
9. https://crewai.com/pricing — CrewAI, undated; observed 2026-12-18.
10. https://docs.langchain.com/langsmith/server-api-ref — LangChain, undated; observed 2026-12-18.
