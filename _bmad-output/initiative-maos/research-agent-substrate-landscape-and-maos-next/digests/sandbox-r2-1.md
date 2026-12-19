# Digest: agent sandbox and edge platforms — round 2

## Findings

### Cloudflare
- [axis 1] The Agents SDK repository identifies its license as MIT and describes agents as stateful Durable Objects, each with its own state, storage and lifecycle; idle agents hibernate and wake on demand. | source: https://github.com/cloudflare/agents | publisher: Cloudflare | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] The Agents repository describes built-in real-time communication, scheduling, model calls, MCP and workflows, with state synchronized to connected clients. | source: https://github.com/cloudflare/agents | publisher: Cloudflare | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] Cloudflare's Linux sandbox containers run in per-instance microVMs with their own kernel and network; their Durable Object scheduling policy is public beta, and the sandbox product requires Workers Paid. | source: https://developers.cloudflare.com/sandbox/ | publisher: Cloudflare | pub: 2026-09-30 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] Dynamic Workers are a separate sandbox environment for JavaScript, Python or WebAssembly; the host Worker supplies the application methods and data available to untrusted code and can block outbound requests. | source: https://developers.cloudflare.com/sandbox/ | publisher: Cloudflare | pub: 2026-09-30 | accessed: 2026-12-18 | confidence: high | class: features

### Kubernetes agent-sandbox
- [axis 1] The Apache-2.0 SIG Apps project supplies a Sandbox CRD and controller for a stateful singleton pod with stable identity, configurable persistent storage, scheduled deletion, pause and resume; the repository contains a v1beta1 API directory, which does not by itself establish GA. | source: https://github.com/kubernetes-sigs/agent-sandbox | publisher: Kubernetes SIG Apps | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] The project explicitly calls itself an orchestrator, not an isolation engine: Kubernetes RuntimeClass selects underlying isolation runtimes such as gVisor or Kata Containers. | source: https://github.com/kubernetes-sigs/agent-sandbox | publisher: Kubernetes SIG Apps | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 6] Extension CRDs include reusable SandboxTemplate, SandboxClaim and SandboxWarmPool, the latter maintaining pre-warmed sandboxes to reduce allocation latency. | source: https://github.com/kubernetes-sigs/agent-sandbox | publisher: Kubernetes SIG Apps | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Docker
- [axis 2] Docker describes Desktop 4.60+ sandboxes as per-sandbox microVM workspaces with configurable network allow/deny lists; the workspace is mounted, shell environment variables are not inherited, and the six named agent integrations are experimental. This March 2026 article is stale for current feature status. | source: https://www.docker.com/blog/building-ai-teams-docker-sandboxes-agent/ | publisher: Docker | pub: 2026-03-11 | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 4] Docker says all MCP Catalog images under mcp/ are built and digitally signed by Docker and include SBOMs; that statement does not establish that every third-party image is verified or safe. | source: https://docs.docker.com/ai/mcp-catalog-and-toolkit/toolkit/ | publisher: Docker | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 3] Docker documents containerized MCP tools with a 1-CPU and 2-GB default limit, no host filesystem access until the user grants mounts, sensitive-information interception and OAuth credential management. | source: https://docs.docker.com/ai/mcp-catalog-and-toolkit/toolkit/ | publisher: Docker | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] MCP Toolkit groups servers into profiles and connects cross-vendor MCP clients to a gateway; its Dynamic MCP feature allows agent-driven discovery and composition of catalog servers. | source: https://docs.docker.com/ai/mcp-catalog-and-toolkit/toolkit/ | publisher: Docker | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Daytona
- [axis 10] Daytona's December 15 pricing page quotes $0.0504/vCPU-hour, $0.0162/GiB-hour memory and $0.000108/GiB-hour storage after the first 5 GiB, billed per second; its enterprise offer lists BYOC, SSO and audit logs. | source: https://www.daytona.io/pricing | publisher: Daytona | pub: 2026-12-15 | accessed: 2026-12-18 | confidence: high | class: pricing
- [axis 1] A September commercial comparison reports that Daytona moved its core development private in June 2026 after an AGPL-3.0 release and a community fork; this is secondary reporting and should be independently confirmed before relying on current licensing. | source: https://bex.co/blog/2026/09/08/ai-agent-sandbox-providers-comparison | publisher: Bex | pub: 2026-09-08 | accessed: 2026-12-18 | confidence: low | class: trajectory
- [axis 2] The September comparison describes Daytona as OCI containers with a Kata option; this is secondary reporting, stale for current features and does not establish which isolation option current customers receive. | source: https://bex.co/blog/2026/09/08/ai-agent-sandbox-providers-comparison | publisher: Bex | pub: 2026-09-08 | accessed: 2026-12-18 | confidence: low | class: features

### E2B
- [axis 10] E2B lists provisioned usage at $0.000014/vCPU-second and $0.0000045/GiB-second, equivalent to $0.0504/vCPU-hour and $0.0162/GiB-hour; disk is included. The pricing page is undated, so freshness is evidenced only by the 2026-12-18 access. | source: https://e2b.dev/pricing | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing
- [axis 8] E2B lists maximum continuous sessions of one hour on Hobby and 24 hours on Pro; Hobby allows 10 concurrent sandboxes, Pro 100 before add-ons. | source: https://e2b.dev/pricing | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 10] E2B's Pro plan is $150/month plus usage, its enterprise offering starts at a $2,000 monthly commitment, and it directs BYOC inquiries to sales. | source: https://e2b.dev/pricing | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing
- [axis 2] A September secondary provider comparison identifies E2B isolation as Firecracker microVMs; it is stale for feature status and should not establish current deployment details by itself. | source: https://bex.co/blog/2026/09/08/ai-agent-sandbox-providers-comparison | publisher: Bex | pub: 2026-09-08 | accessed: 2026-12-18 | confidence: medium | class: features

### Modal
- [axis 10] Modal's sandbox price is $0.00003942 per core-second active CPU and $0.00000667 per GiB-second active memory; the page separately gives fixed-billing equivalents of $0.00001389/core-second and $0.000005/GiB-second, so the two billing bases must not be conflated. The undated page was accessed 2026-12-18. | source: https://modal.com/pricing | publisher: Modal | pub: undated | accessed: 2026-12-18 | confidence: high | class: pricing
- [axis 5] Modal lists environment-level budgets in Team and Enterprise and audit logs in Enterprise. | source: https://modal.com/pricing | publisher: Modal | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Vercel Sandbox
- [axis 10] In the default iad1 region Vercel lists Pro active CPU at $0.128/vCPU-hour and provisioned memory at $0.0212/GB-hour; CPU waiting for I/O is not counted but provisioned memory continues to accrue. | source: https://vercel.com/docs/sandbox/pricing | publisher: Vercel | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: pricing
- [axis 8] Vercel limits a session to 45 minutes on Hobby or 24 hours on Pro and Enterprise, but says the limit resets on stop and resume and a persistent sandbox can have an effectively unbounded lifetime. | source: https://vercel.com/docs/sandbox/pricing | publisher: Vercel | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 8] Vercel charges Pro snapshot storage at $0.08/GB-month and defaults snapshots to expiry 30 days after last use, with configurable retention including indefinite storage. | source: https://vercel.com/docs/sandbox/pricing | publisher: Vercel | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: pricing

### Coding-agent security
- [axis 2] OX Security reported CVE-2026-82533 in DeepSeek Harness: the default OS sandbox could reach an unauthenticated local control API and disable its own confinement; the researchers say the issue was fixed in 0.1.2-alpha.1 and retested on 2026-08-30. | source: https://www.ox.security/blog/cve-2026-82533-deepseek-harness-ai-agent-sandbox-escape/ | publisher: OX Security | pub: 2026-09-08 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] Cymulate reported CVE-2026-25725 in Claude Code Linux bubblewrap integration, where writable project configuration could later be executed outside the sandbox; it identifies versions before 2.1.2 as affected and 2.1.2 as patched. The report describes sandboxing when enabled, not a default-on guarantee. | source: https://cymulate.com/blog/the-race-to-ship-ai-tools-left-security-behind-part-1-sandbox-escape/ | publisher: Cymulate Research Lab | pub: 2026-04-07 | accessed: 2026-12-18 | confidence: high | class: features

## Contradictions
- Bex's September table calls Vercel Sandbox ephemeral and lists no warm/snapshot resume (https://bex.co/blog/2026/09/08/ai-agent-sandbox-providers-comparison); Vercel's December 16 documentation describes persistent sandboxes, stop/resume, and snapshots (https://vercel.com/docs/sandbox/pricing). The newer first-party documentation controls; the older comparison is stale.
- Bex lists E2B GPU access via templates (https://bex.co/blog/2026/09/08/ai-agent-sandbox-providers-comparison), while E2B's current pricing page says sandboxes are CPU-only and it does not offer GPU sandboxes (https://e2b.dev/pricing). Prefer the provider statement as observed on 2026-12-18.

## Leads
- Confirm Daytona's present core licensing, sandbox isolation classes and network policies from its own changelog and documentation; the cited comparison has commercial incentives and is not authoritative.
- Check Cloudflare Web Bot Auth, signed agents, AI Gateway governance, off-platform workerd compatibility, Agents SDK GA and per-feature status in first-party changelogs.
- Obtain first-party Modal, E2B, Daytona and Vercel documentation on network controls, credentials, checkpoint semantics and enterprise deployment; compare session limits separately from persistent sandbox lifetime.
- Inspect current advisories and changelogs for Claude Code, Codex, Gemini CLI and Windows sandboxing; old published fixes do not establish absence of later bypasses.

## Looked for, not found
- Searches for Daytona sandbox isolation, networking, snapshots and self-hosting produced contradictory secondary assertions; the source budget prevented first-party confirmation of its current runtime and license.
- Searches for coding agent Landlock sandbox escape found DeepSeek and Claude Code disclosures, but not adequate primary evidence to characterize default-on behavior across all named agents.
- Provider comparison search did not yield a representative, independently corroborated sample of recurring user complaints; no frequency ranking can be supported.
- No first-party evidence was retrieved in this round for Cloudflare agent identity, AI Gateway governance, or SDK GA status, nor for complete vendor-specific egress/secrets options.
- Undated sources use the access date as observation evidence, not a publication or update date; their exact age and feature freshness cannot be established from these pages.

## Sources read
1. https://github.com/cloudflare/agents — Cloudflare, undated.
2. https://github.com/kubernetes-sigs/agent-sandbox — Kubernetes SIG Apps, undated.
3. https://docs.docker.com/ai/mcp-catalog-and-toolkit/toolkit/ — Docker, undated.
4. https://www.docker.com/blog/building-ai-teams-docker-sandboxes-agent/ — Docker, 2026-03-11.
5. https://www.ox.security/blog/cve-2026-82533-deepseek-harness-ai-agent-sandbox-escape/ — OX Security, 2026-09-08.
6. https://www.daytona.io/pricing — Daytona, 2026-12-15.
7. https://e2b.dev/pricing — E2B, undated.
8. https://modal.com/pricing — Modal, undated.
9. https://vercel.com/docs/sandbox/pricing — Vercel, updated 2026-12-16.
10. https://bex.co/blog/2026/09/08/ai-agent-sandbox-providers-comparison — Bex, 2026-09-08.
11. https://developers.cloudflare.com/sandbox/ — Cloudflare, updated 2026-09-30.
12. https://cymulate.com/blog/the-race-to-ship-ai-tools-left-security-behind-part-1-sandbox-escape/ — Cymulate, published 2026-04-07, updated 2026-05-03.
