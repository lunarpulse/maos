# Digest: open-source agent runtimes and frameworks — round 1

## Findings

Undated, mutable documentation and repository pages have no publication date visible in the retrieved text; the access date is the only freshness evidence and does not establish when the described feature shipped. Star counts are snapshots, not measures of active use. The 20-call research budget limited coverage.

### LangGraph and LangSmith Deployment
- [1, 6, 7, 11] LangGraph is a Python stateful-agent orchestration framework, MIT-licensed and usable without LangChain; its repository also points to a separate JavaScript/TypeScript implementation, and showed 46,471 stars on the access date. | source: https://github.com/langchain-ai/langgraph | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [5, 8] LangGraph documents durable execution resuming after failures, human inspection and modification of agent state, short-term and long-term memory. | source: https://github.com/langchain-ai/langgraph | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [4, 9] LangSmith integration provides execution-path traces, state transitions and metrics, and the repository describes agent trajectory evaluations. | source: https://github.com/langchain-ai/langgraph | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [1, 9, 10] Self-hosted LangSmith is an Enterprise add-on requiring a sales-issued trial license key, runs in the customer's Kubernetes cluster, and includes observability, evaluation and prompt engineering; the page does not publish its price. | source: https://docs.langchain.com/langsmith/self-hosted | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing
- [1, 2] Self-hosted LangSmith optionally offers sandboxes requiring KVM-capable nodes and JuiceFS on EKS, GKE or AKS; self-hosted Agent Server hosting is optional and standalone servers can run without a control plane. | source: https://docs.langchain.com/langsmith/self-hosted | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [1] LangSmith's optional self-hosted LLM Gateway is labeled beta, while its Engine recommendations and fixes documentation explicitly mentions air-gapped installations with Helm chart 0.17.0 or later. | source: https://docs.langchain.com/langsmith/self-hosted | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [4, 8] Self-hosted LangSmith uses PostgreSQL for transactional data, ClickHouse or optional SmithDB for traces, and Redis/Valkey for queueing and caching. | source: https://docs.langchain.com/langsmith/self-hosted | publisher: LangChain | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### OpenClaw
- [1, 2, 3] OpenClaw's documentation defines one trust boundary per gateway, explicitly says it is not a hostile multi-tenant boundary, and advises separate gateways and credentials for mixed-trust operators. | source: https://docs.openclaw.ai/gateway/security | publisher: OpenClaw | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [2, 3, 5] Regular host installs bind the gateway to loopback, unknown direct-message senders generally require pairing, and group access generally uses allowlists and mention gates; container image bind defaults differ. | source: https://docs.openclaw.ai/gateway/security | publisher: OpenClaw | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [3, 6] The OpenClaw security documentation identifies per-agent tool permissions, sandboxing, plugin controls and a CLI security audit, but the retrieved overview does not establish default sandbox isolation or all network egress controls. | source: https://docs.openclaw.ai/gateway/security | publisher: OpenClaw | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [6, 11] ClawHub distributes markdown-driven third-party skills; Unit 42 reported five malicious skills that escaped contemporaneous screening, and said OpenClaw deleted them and banned the accounts after disclosure. | source: https://unit42.paloaltonetworks.com/openclaw-ai-supply-chain-risk/ | publisher: Palo Alto Networks Unit 42 | pub: 2026-06-23 | accessed: 2026-12-18 | confidence: high | class: trajectory
- [4, 11] Unit 42's February–May 2026 investigation found infostealers, scanner evasion and deceptive financial behavior among those skills despite ClawScan and VirusTotal screening; this documents a historical incident, not the current prevalence or current scanner effectiveness. | source: https://unit42.paloaltonetworks.com/openclaw-ai-supply-chain-risk/ | publisher: Palo Alto Networks Unit 42 | pub: 2026-06-23 | accessed: 2026-12-18 | confidence: high | class: trajectory

### IronClaw
- [1, 6, 11] NEAR AI's IronClaw is a self-hostable Rust agent, whose GitHub repository reported 12,724 stars on access; its README advertises MIT OR Apache-2.0, while GitHub's metadata identifies Apache-2.0. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [2, 3] The README describes untrusted WASM tools with capability-based permissions, approved HTTP host/path allowlists, credentials injected at the host boundary, leak detection, and prompt-injection defenses. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [2, 7] The README separately describes Docker sandboxing with per-job tokens and orchestrator/worker pattern; this is distinct from its WASM tool sandbox. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [6, 7] IronClaw advertises dynamically built WASM tools, drop-in WASM tool and channel plugins, and MCP server connectivity. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [5, 8] IronClaw documents cron/event-triggered routines, parallel jobs with isolated contexts, hybrid full-text/vector memory, workspace files and persistent identity files. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [3] IronClaw onboarding configures an encrypted local credential store and web UI login token. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Hermes Agent
- [1, 6, 11] Nous Research's Python Hermes Agent repository showed 273,994 stars on access; its README badge says MIT, although GitHub's license metadata says Other. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [1, 2] Hermes can run locally or on user-controlled infrastructure and lists local, Docker, SSH, Modal, Daytona and Vercel Sandbox terminal backends; these are alternatives rather than evidence that all deployments are sandboxed. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [5, 7] Hermes documents isolated subagent delegation with configurable provider, model and limits, and a stop command for interrupting current work. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [6, 8] Hermes describes autonomous skill creation and refinement, compatibility with agentskills.io, agent-curated memory and FTS5 cross-session conversation search. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [3, 7, 10] Hermes supports several model providers and user-supplied endpoints, plus optional OAuth access to the Nous Portal tool gateway or user-supplied per-tool credentials; the retrieved page does not provide current Portal prices. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### kagent
- [1, 6, 7, 11] kagent is a CNCF Sandbox Kubernetes-native agent framework; agents, model configuration and MCP tools are declared as Kubernetes resources and managed by a controller with a web UI. | source: https://kagent.dev/blog/agents-on-every-cloud | publisher: kagent / Solo.io | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [2, 3, 8] The demonstrated deployment starts an agent pod, uses Kubernetes Secrets for model credentials, and includes PostgreSQL for state; the article does not establish that a pod is a hostile-tenant security boundary. | source: https://kagent.dev/blog/agents-on-every-cloud | publisher: kagent / Solo.io | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [6, 7] kagent exposes agents using A2A, supports MCP tool servers, and lists OpenAI, Anthropic, Azure OpenAI, Gemini and Ollama as interchangeable model provider options. | source: https://kagent.dev/blog/agents-on-every-cloud | publisher: kagent / Solo.io | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [10] The publisher states that the open-source distributions of kagent and agentgateway are free to deploy from AWS, Azure and Google Cloud marketplaces; infrastructure and model charges are not specified. | source: https://kagent.dev/blog/agents-on-every-cloud | publisher: kagent / Solo.io | pub: undated | accessed: 2026-12-18 | confidence: medium | class: pricing

### agentgateway
- [1, 7, 11] agentgateway is described as a Linux Foundation project and an AI-aware data plane using Kubernetes Gateway API, speaking MCP and A2A; it is a gateway rather than the agent runtime itself. | source: https://kagent.dev/blog/agents-on-every-cloud | publisher: kagent / Solo.io | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [3, 4, 5, 9] The publisher describes per-route policy, authentication and authorization, rate limits, traffic logs, metrics, traces, LLM provider routing and failover, and prompt guards. | source: https://kagent.dev/blog/agents-on-every-cloud | publisher: kagent / Solo.io | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [1, 11] The releases page identifies v1.8.1 as latest, dated 2026-12-01, with container images, Helm charts and standalone binaries; it fixes a Flux deployment problem in the v1.8.0 CRD chart. | source: https://github.com/agentgateway/agentgateway/releases | publisher: agentgateway | pub: 2026-12-01 | accessed: 2026-12-18 | confidence: high | class: version
- [4, 11] The v1.8.1 release lists a GitHub-verified signed commit and SHA-256 digests for downloadable binaries, evidence of release artifact integrity metadata rather than an agent/tool-signing mechanism. | source: https://github.com/agentgateway/agentgateway/releases | publisher: agentgateway | pub: 2026-12-01 | accessed: 2026-12-18 | confidence: high | class: version

### Dapr Agents
- [1, 8] Dapr's core concepts document deprecates the ephemeral `Agent` class as of v1.0.0-rc.1 and describes `DurableAgent` as workflow-backed, checkpointed, persistent and recoverable across restarts. | source: https://docs.dapr.io/developing-ai/dapr-agents/dapr-agents-core-concepts | publisher: Dapr | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [4, 8] Dapr Agents describes event-sourced workflow replay to reconstruct state and replay-aware logging that suppresses duplicate logs during rehydration. | source: https://docs.dapr.io/developing-ai/dapr-agents/dapr-agents-core-concepts | publisher: Dapr | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [5, 7] A DurableAgent can wrap an external executor such as Claude Agent SDK while Dapr supplies durable workflow triggers, state, human approval, streaming and tracing; the documentation also describes multi-agent collaboration and MCP support. | source: https://docs.dapr.io/developing-ai/dapr-agents/dapr-agents-core-concepts | publisher: Dapr | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

## Contradictions
- IronClaw's GitHub metadata reports Apache-2.0 while its README displays MIT OR Apache-2.0; these are not necessarily incompatible, but the exact license election should be checked against license files. Both observations: https://github.com/nearai/ironclaw.
- Hermes GitHub metadata reports Other while the README badge says MIT; component and repository license files need independent verification. Both observations: https://github.com/NousResearch/hermes-agent.
- Unit 42's historical demonstration of malicious skills passing scans does not contradict the documented subsequent removal of those specific skills; it does not establish current marketplace exposure. https://unit42.paloaltonetworks.com/openclaw-ai-supply-chain-risk/.

## Leads
- Check release pages, dates and dated GitHub vitality for LangGraph, OpenClaw, IronClaw, Hermes, kagent and Dapr Agents, and license files for IronClaw and Hermes.
- Verify self-hosted LangSmith's precise license terms, standalone Agent Server pricing, air-gap support by component, and whether KVM sandbox boundaries are per session or agent.
- Read current OpenClaw and Hermes advisories and IronHub/ClawHub registry controls; determine which security incidents have been fixed and whether repeat complaints persist.
- Check current AAIF foundation status, source licenses and governance detail for agentgateway, plus kagent audit, identity, sandboxing and replay.
- Investigate Temporal, Letta AgentFile, CrewAI, OpenHands, Goose and notable additional claw siblings in a follow-up.

## Looked for, not found
- Latest dated release and dated stars/contributors for every repository except agentgateway release, and stars for OpenClaw, kagent, agentgateway, Dapr; exact OpenClaw, kagent, agentgateway and Dapr repository licenses were not established by the sources read.
- Explicit answers for all isolation, egress, identity, broker, audit, attestation, approval, budget, kill-switch, catalog, protocol, crash recovery, evaluation, lock-in and pricing axes for each priority substrate; no absence of a feature should be inferred.
- Current public self-hosted LangSmith price; current dollar prices for the other platforms; comparable user complaint frequency and post-incident current prevalence; specific IronClaw/Hermes security incidents.
- Temporal, Letta, CrewAI, OpenHands and Goose: not investigated to evidentiary standard within budget; no substantive claims made.
- Publication dates for mutable GitHub repository pages, the LangSmith, OpenClaw and Dapr documentation pages and the kagent blog page were not visible in the retrieved text; accessed date is the only freshness evidence.

## Sources read
1. https://github.com/langchain-ai/langgraph — LangChain, undated.
2. https://docs.langchain.com/langsmith/self-hosted — LangChain, undated.
3. https://github.com/nearai/ironclaw — NEAR AI, undated.
4. https://github.com/NousResearch/hermes-agent — Nous Research, undated.
5. https://docs.openclaw.ai/gateway/security — OpenClaw, undated.
6. https://kagent.dev/blog/agents-on-every-cloud — kagent / Solo.io, undated.
7. https://github.com/agentgateway/agentgateway/releases — agentgateway, v1.8.1 dated 2026-12-01.
8. https://unit42.paloaltonetworks.com/openclaw-ai-supply-chain-risk/ — Palo Alto Networks Unit 42, 2026-06-23.
9. https://docs.dapr.io/developing-ai/dapr-agents/dapr-agents-core-concepts — Dapr, undated.
