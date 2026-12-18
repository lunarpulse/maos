# Digest: self-hosted agent runtimes and Kubernetes infrastructure — round 2

## Findings

### OpenClaw
- [axis 1] GitHub identifies the repository as MIT licensed and showed 396,379 stars on the access date; this is repository metadata, not an independent reading of the LICENSE file. | source: https://github.com/openclaw/openclaw | publisher: OpenClaw on GitHub | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] CVE-2026-32302 allowed a malicious browser origin to obtain a privileged operator session through a trusted reverse proxy in versions before 2026.3.11; the patch enforces browser-origin validation even when proxy headers are present. This historical advisory is stale for current features but directly evidences the past vulnerability and fix. | source: https://github.com/openclaw/openclaw/security/advisories/GHSA-5wcw-8jjv-m286 | publisher: OpenClaw security advisory | pub: 2026-03-12 | accessed: 2026-12-18 | confidence: high | class: features

### IronClaw
- [axis 1] GitHub identifies nearai/ironclaw as Apache-2.0 licensed and showed 12,724 stars on the access date; the repository is under the NEAR AI organization. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI on GitHub | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] IronClaw's documentation describes resource-limited tool containers and explicit endpoint allowlists, rather than assuming all tool network access is trusted. | source: https://docs.ironclaw.com/security | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 3] The documentation says secrets are encrypted at rest, kept out of tool containers and injected into outgoing requests by a host-side proxy for permitted endpoints; this is a stated architecture, not an independent audit. | source: https://docs.ironclaw.com/security | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 4] The documentation describes regex and heuristic secret detection, input sanitization, a severity-based policy engine and wrapped tool outputs; the descriptions do not establish that prompt injection or leakage is completely prevented. | source: https://docs.ironclaw.com/security | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

### Hermes Agent
- [axis 1] The Nous Research repository identifies Hermes as MIT licensed and displayed approximately 274,000 stars on the access date. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research on GitHub | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Hermes describes a single gateway for Telegram, Discord, Slack, WhatsApp, Signal and CLI; it supports multiple model providers and isolated subagents, with the stated isolation not by itself specifying an OS security boundary. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 6] Hermes describes autonomously created skills compatible with the agentskills.io standard and session search for cross-session recall. | source: https://github.com/NousResearch/hermes-agent | publisher: Nous Research on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 2] CVE-2026-144411 affected Hermes 0.20.1 through 0.21.0: an already-allowed messaging sender could create a goal gate that executed as the gateway process outside the configured terminal sandbox, without admin approval; 0.21.1 fixed creation by requiring an explicit messaging admin. | source: https://github.com/NousResearch/hermes-agent/security/advisories/GHSA-8hwc-9vw4-p6q9 | publisher: Nous Research security advisory | pub: 2026-12-02 | accessed: 2026-12-18 | confidence: high | class: features

### NanoClaw
- [axis 1] The nanocoai repository reports an MIT license and approximately 31,300 stars at access; repository ownership alone does not establish its legal governance model. | source: https://github.com/nanocoai/nanoclaw | publisher: NanoClaw on GitHub | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] NanoClaw describes one host process, separate Linux containers and explicitly mounted filesystems for agents; per-agent workspaces have their own instructions, memory and containers. | source: https://github.com/nanocoai/nanoclaw | publisher: NanoClaw on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 3] NanoClaw states that its credential gateway injects credentials for outbound requests routed through the configured proxy and can enforce per-agent policies; rate limits and other policy features depend on the selected gateway. | source: https://github.com/nanocoai/nanoclaw | publisher: NanoClaw on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 6] NanoClaw distributes channel adapters on a channels branch and alternative provider modules in skill payloads copied into the user's fork; reusable agent templates bundle instructions, MCP tools and skills but not secrets. | source: https://github.com/nanocoai/nanoclaw | publisher: NanoClaw on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 7] NanoClaw offers Claude, Codex, Cursor and OpenCode harness choices per agent group, and says Slack teammates can each have their own bot identity, container and memory. | source: https://github.com/nanocoai/nanoclaw | publisher: NanoClaw on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

### kagent
- [axis 1] CNCF identifies kagent as a Sandbox project accepted on 2025-05-22; Sandbox is a maturity classification, not evidence of production-grade isolation or a GA guarantee. | source: https://www.cncf.io/projects/kagent/ | publisher: CNCF | pub: 2026-12-17 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 1] The GitHub repository identifies an Apache-2.0 license and displayed approximately 4,800 stars on access. | source: https://github.com/kagent-dev/kagent | publisher: kagent on GitHub | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Kubernetes Agent and reusable AgentTemplate resources combine prompts, tools, subagents and model configuration; a Harness selects the Go or Python ADK, Codex, Claude or a custom runtime, and RemoteMCPServer resources can be shared between agents. | source: https://github.com/kagent-dev/kagent | publisher: kagent on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 8] The controller exposes gRPC, A2A and MCP APIs; the substrate manages suspension, resumption and snapshots, while PostgreSQL stores sessions, tasks and conversation history independently of the agent process. | source: https://github.com/kagent-dev/kagent | publisher: kagent on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 9] kagent describes OpenTelemetry traces for agent, model and tool execution. | source: https://github.com/kagent-dev/kagent | publisher: kagent on GitHub | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

### agentgateway
- [axis 1] GitHub identifies agentgateway as Apache-2.0 licensed and showed 6,904 stars on access. | source: https://github.com/agentgateway/agentgateway | publisher: agentgateway on GitHub | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 1] AAIF says agentgateway became its fourth hosted project on 2026-06-04 under Linux Foundation neutral governance; AAIF hosting is not a CNCF maturity level. | source: https://aaif.io/blog/six-months-in-the-aaif-agentgateway-s-community-takes-off | publisher: Agentic AI Foundation | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 11] AAIF reports 374 code contributors in 2026 through early December, 86% outside Solo.io; it identifies Microsoft, Etsy, Quizlet, Adobe and AWS among external contributors, not necessarily users. | source: https://aaif.io/blog/six-months-in-the-aaif-agentgateway-s-community-takes-off | publisher: Agentic AI Foundation | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: medium | class: trajectory
- [axis 5] AAIF reports enterprise-managed MCP authorization in v1.4, token and dollar cost tracking by model, provider, user and team in v1.3, and API-key-scoped budgets for standalone deployments in v1.5. | source: https://aaif.io/blog/six-months-in-the-aaif-agentgateway-s-community-takes-off | publisher: Agentic AI Foundation | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 4] AAIF reports unified logs for LLM, MCP and A2A calls in v1.3; this does not establish tamper evidence or replay. | source: https://aaif.io/blog/six-months-in-the-aaif-agentgateway-s-community-takes-off | publisher: Agentic AI Foundation | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 6] AAIF reports a Skills extension enabling discovery and loading through agentgateway v1.8, released 2026-12-01; the article does not establish signature verification. | source: https://aaif.io/blog/six-months-in-the-aaif-agentgateway-s-community-takes-off | publisher: Agentic AI Foundation | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 11] AAIF points to use stories for NetApp Instaclustr, iFLYTEK and DNB, with the DNB story covering both kagent and agentgateway; the cited foundation article is not itself independent customer verification. | source: https://aaif.io/blog/six-months-in-the-aaif-agentgateway-s-community-takes-off | publisher: Agentic AI Foundation | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: medium | class: trajectory

## Contradictions
- kagent's GitHub page shows approximately 4,800 repository stars, while CNCF's project insights displays 3,031 project stars on the same access date; scope and refresh cadence are not specified, so the figures should not be reconciled as identical measures (https://github.com/kagent-dev/kagent; https://www.cncf.io/projects/kagent/).
- Hermes advertises isolated subagents and supports sandboxed terminal backends, but a fixed advisory shows an independent messaging control path ran goal gates on the gateway host; subagent/terminal isolation therefore was not a universal boundary in the affected versions (https://github.com/NousResearch/hermes-agent; https://github.com/NousResearch/hermes-agent/security/advisories/GHSA-8hwc-9vw4-p6q9).

## Leads
- Search results identify OpenClaw v2026.12.13 published 2026-12-16, Hermes v1.0.5 published 2026-12-16, kagent v1.1.0-rc1 published 2026-12-17 and agentgateway v1.8.1 marked latest; these are search snippets, not directly read release pages, and need direct validation before use as definitive latest versions.
- Search results identify an IronClaw release 1.4.1 dated 2026-09-29; its age exceeds the one-month version freshness bar and newer releases may exist.
- Inspect NanoClaw's hardening documentation, current advisory list and release history; distinguish Docker isolation from credential-gateway policy coverage.
- Investigate ClawHub scanning and signing, 2026 malicious-skill campaigns, exposed-instance measurements, secure enterprise distributions, and IronClaw and NanoClaw security advisories with dated primary evidence.

## Looked for, not found
- Searches for IronClaw and Hermes 2026 CVEs returned a specific Hermes advisory, but did not establish a complete IronClaw advisory or CVE history. Absence here is not evidence of absence of vulnerabilities.
- Search for current Kubernetes infrastructure releases surfaced a kagent release candidate and agentgateway latest label, but their latest stable versions and publication dates were not directly verified in this run.
- Searches and repository pages did not establish comparable contributor counts for OpenClaw, IronClaw, Hermes or NanoClaw, current security-signing coverage, or governance entities beyond repository ownership; these remain unverified.
- Repository metadata identifies licenses but the underlying LICENSE file contents were not independently read in this run. Undated live documentation and repository metadata use the access date as their currency evidence, not a verified last-modified date.

## Sources read
1. https://github.com/openclaw/openclaw — OpenClaw on GitHub, undated.
2. https://github.com/nearai/ironclaw — NEAR AI on GitHub, undated.
3. https://github.com/NousResearch/hermes-agent — Nous Research on GitHub, undated.
4. https://github.com/kagent-dev/kagent — kagent on GitHub, undated.
5. https://github.com/agentgateway/agentgateway — agentgateway on GitHub, undated.
6. https://docs.ironclaw.com/security — NEAR AI, undated.
7. https://www.cncf.io/projects/kagent/ — CNCF, 2026-12-17.
8. https://aaif.io/blog/six-months-in-the-aaif-agentgateway-s-community-takes-off — Agentic AI Foundation, 2026-12-08.
9. https://github.com/NousResearch/hermes-agent/security/advisories/GHSA-8hwc-9vw4-p6q9 — Nous Research, 2026-12-02.
10. https://github.com/openclaw/openclaw/security/advisories/GHSA-5wcw-8jjv-m286 — OpenClaw, 2026-03-12.
11. https://github.com/nanocoai/nanoclaw — NanoClaw on GitHub, undated.
