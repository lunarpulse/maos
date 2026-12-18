# Digest: Cross-vendor agent composability — round 3

## Findings

### MCP migration and adoption
- The 2026-07-28 MCP revision removes sessions and initialization, requires request-level version and capabilities metadata, and mandates `server/discover`; clients may probe it for backwards compatibility over STDIO. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- MCP's migration replaces server-initiated requests with a multi-round-trip retry, moves tasks to an extension, replaces subscription mechanisms, and requires retrying interrupted HTTP streams as new requests; older results omitting `resultType` must be interpreted as complete. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- Roots, Sampling and Logging remain functional during deprecation but new implementations should not add them; the specification suggests tool parameters or resource URIs, direct model APIs, and stderr or OpenTelemetry respectively, while deprecated OAuth dynamic registration remains for compatibility. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard

### A2A conformance and cross-protocol security
- The A2A TCK tests gRPC, JSON-RPC and HTTP+JSON according to interfaces declared in the Agent Card and emits per-requirement, per-transport reports; signed-card verification and client tenant propagation are manual obligations, so a 100% automated score is not complete conformance. | source: https://github.com/a2aproject/a2a-tck | publisher: A2A Project | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- The foundation's A2A 1.0.1 versus MCP 2026-07-28 analysis describes A2A agent delegation alongside MCP tool access, and states that A2A recommends rather than requires PKCE and has no standard Agent Card field explicitly identifying the OAuth resource. | source: https://aaif.io/blog/designing-secure-authorization-across-a2a-and-mcp | publisher: Agentic AI Foundation | pub: 2026-11-19 | accessed: 2026-12-18 | confidence: high | class: standard
- The foundation's cross-domain example says token exchange or identity chaining requires an authorization-server trust relationship; where that is absent, A2A has an authorization-required task state but does not standardize the URL notification format or elicitation steps. | source: https://aaif.io/blog/designing-secure-authorization-across-a2a-and-mcp | publisher: Agentic AI Foundation | pub: 2026-11-19 | accessed: 2026-12-18 | confidence: high | class: standard

### Agent Skills
- Agent Skills became an Agentic AI Foundation hosted project in October 2026, with a multi-organization technical steering committee; the foundation identifies Anthropic as its originator and describes the specification as open source under Apache 2.0 and CC BY 4.0. | source: https://aaif.io/blog/agent-skills-sharing-team-expertise-across-ai-agents | publisher: Agentic AI Foundation | pub: 2026-10-22 | accessed: 2026-12-18 | confidence: high | class: trajectory
- The foundation reports Block engineers sharing skills across Goose, Codex, Claude and Amp, while noting that a compatible format does not supply the access or capabilities a task requires. | source: https://aaif.io/blog/agent-skills-sharing-team-expertise-across-ai-agents | publisher: Agentic AI Foundation | pub: 2026-10-22 | accessed: 2026-12-18 | confidence: medium | class: features
- The foundation identifies skills.sh as a popular skills registry and describes internal skills marketplaces; this does not establish that any one registry is the specification's mandatory packaging or discovery standard. | source: https://aaif.io/blog/agent-skills-sharing-team-expertise-across-ai-agents | publisher: Agentic AI Foundation | pub: 2026-10-22 | accessed: 2026-12-18 | confidence: medium | class: features

### Agent Client Protocol
- ACP's published interim governance is joint between Zed and JetBrains, with an intention to move to an independent foundation rather than a claim that this has already happened. | source: https://agentclientprotocol.com/community/governance | publisher: Agent Client Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- The ACP directory lists Zed and JetBrains IDEs as clients and describes integrations for VS Code, Emacs and Neovim as extensions or plugins. | source: https://agentclientprotocol.com/get-started/clients | publisher: Agent Client Protocol | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- The ACP Registry publishes a programmatically accessible curated catalog with distribution metadata, listing Gemini CLI, GitHub Copilot, Kiro and others; Claude and Codex entries are explicitly wrappers or adapters rather than proof of native ACP. | source: https://agentclientprotocol.com/registry | publisher: Agent Client Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- ACP's client directory describes Plurnk and Plurnk Web as using ACPv2 sessions, but does not establish v2's protocol-wide standardization or stability. | source: https://agentclientprotocol.com/get-started/clients | publisher: Agent Client Protocol | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

### Cross-cloud catalogs and delegated authority
- Google Cloud Agent Registry documents manual registration of external-cloud, on-premises and cross-project agents as Service resources: A2A registrations import or synchronize an Agent Card and index its skills, whereas non-A2A REST agents register an endpoint and lack searchable A2A skills. | source: https://docs.cloud.google.com/agent-registry/manual-registration | publisher: Google Cloud | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- AWS documents AgentCore Identity on-behalf-of exchange for agents and MCP servers, supporting RFC 8693 and JWT authorization grants, including a Microsoft OAuth provider configuration; the identity provider decides whether the delegation and requested scopes are permitted. | source: https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/on-behalf-of-token-exchange.html | publisher: Amazon Web Services | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Portable agent definitions
- Oracle's development guide shows the same JSON or YAML Agent Spec representation loaded through framework adapters, naming WayFlow, LangGraph, AutoGen and CrewAI; its example separately supplies a tool implementation registry and model endpoint, so the declarative definition alone is not a self-contained executable. | source: https://oracle.github.io/agent-spec/development/howtoguides/howto_execute_agentspec_across_frameworks.html | publisher: Oracle | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- Oracle's development documentation also lists adapters for Microsoft Agent Framework and OpenAI Agents; these are vendor-documented adapter availability claims, not independent proof of complete semantic equivalence. | source: https://oracle.github.io/agent-spec/development/howtoguides/howto_execute_agentspec_across_frameworks.html | publisher: Oracle | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

## Contradictions

- No direct contradiction established: ACP describes an intended future independent foundation in its current interim governance page (https://agentclientprotocol.com/community/governance), whereas Agent Skills is explicitly already hosted by AAIF (https://aaif.io/blog/agent-skills-sharing-team-expertise-across-ai-agents); they are distinct projects and must not be conflated.
- No direct contradiction established: the A2A TCK produces numeric compatibility scores but explicitly excludes pending manual obligations from automated percentages (https://github.com/a2aproject/a2a-tck); this qualifies, rather than disproves, any automated 100% score.

## Leads

- Search surfaced a purported MCP modern Java client at https://java.sdk.modelcontextprotocol.io/latest/client-modern/ claiming support since 2.2.0, but the primary page returned HTTP 404 when read; do not treat the search snippet as verified support.
- Oracle's adapter pages and framework-owned integration documentation are leads for testing each named framework and its supported component subset independently.
- ACP's v2 references in the client list warrant checking official RFDs and the wire-version specification before inferring v2 maturity.

## Looked for, not found

- Web searches for MCP 2026-07-28 SDK adoption did not produce a successfully read major-client support or migration-incident source in this run; the surfaced Java documentation failed with 404. No claim of non-adoption follows.
- Searches for A2A interoperability conformance surfaced the official TCK, but this run did not establish a dated independent interop event or named cross-vendor pair that passed a public test report, nor a 0.3-to-1.0 streaming migration account.
- Search for A2A/MCP developer interoperability concerns found a dated foundation security analysis, not enough independent developer reports to establish the most repeated 2026 complaints.
- This run found no independently evidenced shipping cross-domain SPIFFE federation, transaction-token agent delegation, container/OCI/WASM agent packaging standard, or current MCP SEP roadmap status; absence is limited to these searches and selected sources.
- Undated documentation and repository pages above have no explicit publication or last-updated date in the retrieved text; the access date is the only recency evidence, so their feature freshness is unverified. The MCP changelog identifies the revision date as 2026-07-28, not an independently established page publication date.

## Sources read

1. https://java.sdk.modelcontextprotocol.io/latest/client-modern/ — MCP Java SDK, undated; fetch failed with HTTP 404, no contents verified.
2. https://modelcontextprotocol.io/specification/2026-07-28/changelog — Model Context Protocol, undated; revision dated 2026-07-28.
3. https://github.com/a2aproject/a2a-tck — A2A Project, undated.
4. https://aaif.io/blog/agent-skills-sharing-team-expertise-across-ai-agents — Agentic AI Foundation, 2026-10-22.
5. https://agentclientprotocol.com/community/governance — Agent Client Protocol, undated.
6. https://agentclientprotocol.com/registry — Agent Client Protocol, undated.
7. https://docs.cloud.google.com/agent-registry/manual-registration — Google Cloud, undated.
8. https://oracle.github.io/agent-spec/development/howtoguides/howto_execute_agentspec_across_frameworks.html — Oracle, undated; development documentation.
9. https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/on-behalf-of-token-exchange.html — Amazon Web Services, undated.
10. https://aaif.io/blog/designing-secure-authorization-across-a2a-and-mcp — Agentic AI Foundation, 2026-11-19.
11. https://agentclientprotocol.com/get-started/clients — Agent Client Protocol, undated.
