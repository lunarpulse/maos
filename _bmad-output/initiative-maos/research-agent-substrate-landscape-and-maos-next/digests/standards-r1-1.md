# Digest: standards and governance — round 1

## Findings

Date note: undated living pages were assessed from their live content accessed 2026-12-18, not from a known publication date. A dated revision or release older than one month is flagged stale for current-version claims; stale does not mean superseded.

### Model Context Protocol
- The 2026-07-28 MCP changelog describes changes from revision 2025-11-25; this is the most recent revision evidenced in this search, but its age exceeds the one-month version freshness bar (stale). | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog?full=1 | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: medium | class: version
- The 2026-07-28 changelog specifies stateless requests, removal of the initialization handshake and protocol-level session header, and a required `server/discover` RPC advertising versions, capabilities and identity. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog?full=1 | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- The revision moves experimental tasks into an official extension, using polling and `tasks/update`, and defines extensions capability fields; broken HTTP response streams are no longer resumable and in-flight requests must be reissued. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog?full=1 | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- Multi-round-trip requests now carry elicitation and other information requests as an interim result, with client responses supplied on retry; the prior URL-elicitation completion notification was removed. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog?full=1 | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- OAuth hardening requires validation of a present authorization-response issuer and issuer-scoped persisted credentials; dynamic client registration is deprecated in favor of Client ID Metadata Documents, but remains available for compatibility. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog?full=1 | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- The revision documents OpenTelemetry trace-context propagation, deprecates Roots, Sampling and Logging for new implementations, and adopts a minimum twelve-month feature-deprecation window. | source: https://modelcontextprotocol.io/specification/2026-07-28/changelog?full=1 | publisher: Model Context Protocol | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard

### Agent2Agent
- The Linux Foundation's A2A specification landing page identifies 1.0.0 as its latest released version and announces A2A joining the Agentic AI Foundation. | source: https://a2a-protocol.org/latest/specification/ | publisher: Linux Foundation / A2A project | pub: undated | accessed: 2026-12-18 | confidence: high | class: version
- The A2A repository marks v1.0.1 as its latest GitHub release; its release notes are dated 2026-05-26 and cover specification bug fixes, so this version evidence is stale against the one-month bar. | source: https://github.com/a2aproject/A2A/releases | publisher: A2A project | pub: undated | accessed: 2026-12-18 | confidence: high | class: version
- A2A specifies agent discovery via Agent Cards, agent-to-agent messages and task lifecycle operations, streaming, push notifications, authorization, and JSON-RPC, gRPC and HTTP/JSON bindings. | source: https://a2a-protocol.org/latest/specification/ | publisher: Linux Foundation / A2A project | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- The A2A specification includes Agent Card signing, canonicalization, signature format and verification sections; the existence of signing provisions does not establish that any particular deployment enforces them. | source: https://a2a-protocol.org/latest/specification/ | publisher: Linux Foundation / A2A project | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- The A2A documentation links project SDKs in Python, Go, Java, JavaScript, .NET and Rust; links alone are not evidence of production adoption. | source: https://a2a-protocol.org/latest/specification/ | publisher: Linux Foundation / A2A project | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory

### Agentic AI Foundation and AGNTCY
- The AAIF projects page describes the foundation as a host for open-source agentic AI technology projects, but its retrieved text does not enumerate those projects. | source: https://aaif.io/projects?hsLang=en | publisher: Agentic AI Foundation | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory
- The AAIF members page describes a collaborative membership organization but the retrieved page text does not enumerate members. | source: https://aaif.io/members?hsLang=en | publisher: Agentic AI Foundation | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory
- AGNTCY describes an open-source stack for federated discovery, communications, agent/tool identity, observability and evaluation, plus a secure runtime; its site identifies AGNTCY as an LF Projects series. | source: https://agntcy.org/ | publisher: AGNTCY / LF Projects | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory
- AGNTCY lists Cisco, Dell, Google, Oracle and Red Hat in its technical steering committee; this is governance participation, not independent evidence that their production products implement all components. | source: https://agntcy.org/ | publisher: AGNTCY / LF Projects | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory
- AGNTCY's identity framework applies to agents, MCP servers and multi-agent systems, and describes identifier presentation and verification using identity-provider accounts or W3C decentralized identifiers and verifiable credentials. | source: https://spec.identity.agntcy.org/docs/intro | publisher: AGNTCY | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- AGNTCY describes a unique subject identifier associated with resolver metadata and one or more verifiable Agent Badges; it characterizes presentation and verification as its current focus rather than prescribing one identity issuer. | source: https://spec.identity.agntcy.org/docs/intro | publisher: AGNTCY | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard

### Agent identity and authorization
- The IETF WIMSE working group's AIMS draft -01 was published 2026-11-02 and is an active informational Internet-Draft expiring 2027-05-06, not a finalized RFC; the dated draft exceeds the one-month version freshness bar (stale). | source: https://datatracker.ietf.org/doc/html/draft-ietf-wimse-aims | publisher: IETF | pub: 2026-11-02 | accessed: 2026-12-18 | confidence: high | class: version
- AIMS proposes composing existing workload identity and OAuth mechanisms instead of defining a new protocol, and treats agents as workloads requiring identifiable principals and delegated authority recorded in audit trails. | source: https://datatracker.ietf.org/doc/html/draft-ietf-wimse-aims | publisher: IETF | pub: 2026-11-02 | accessed: 2026-12-18 | confidence: high | class: standard
- The AIMS draft requires one WIMSE identifier per agent, permits a SPIFFE ID, calls for cryptographically bound and expiring credentials, and says the LLM must not access agent or tool credentials; this is a draft requirement, not proof of widespread implementation. | source: https://datatracker.ietf.org/doc/html/draft-ietf-wimse-aims | publisher: IETF | pub: 2026-11-02 | accessed: 2026-12-18 | confidence: high | class: standard
- The OpenID Foundation announced its Agent Auth working group on 2026-11-24 to develop agent and principal identity, cross-domain authorization, supervision, delegation, trust discovery and lifecycle specifications; its initial draft contributions had not yet been adopted by the working group at announcement. | source: https://openid.net/announcing-the-agent-auth-aauth-working-group/ | publisher: OpenID Foundation | pub: 2026-11-24 | accessed: 2026-12-18 | confidence: high | class: trajectory
- The OpenID AAuth announcement calls for proof of possession on each request and future role-specific conformance testing, with future suites contingent on sufficient adoption and funding. | source: https://openid.net/announcing-the-agent-auth-aauth-working-group/ | publisher: OpenID Foundation | pub: 2026-11-24 | accessed: 2026-12-18 | confidence: high | class: trajectory

### EU AI Act
- Article 12 describes automatic event logging for high-risk AI systems, intended to support risk identification, post-market monitoring and operational monitoring; it is not framed as a blanket agent-specific logging obligation. | source: https://ai-act-service-desk.ec.europa.eu/en/ai-act/article-12 | publisher: European Commission AI Act Service Desk | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- Article 26 describes duties for deployers of high-risk AI systems including human oversight and monitoring, and makes log retention a deployer concern under the article's conditions; applicability depends on the legal classification and role. | source: https://ai-act-service-desk.ec.europa.eu/en/ai-act/article-26 | publisher: European Commission AI Act Service Desk | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard

## Contradictions
- A2A's [specification landing page](https://a2a-protocol.org/latest/specification/) calls 1.0.0 its latest released version, while the [project's GitHub releases](https://github.com/a2aproject/A2A/releases) mark 1.0.1 latest. The sources may apply different publication channels or the documentation may lag; neither explanation was independently verified.

## Leads
- Establish the official MCP Registry's current availability, namespace verification, signing policy, and relationship to `server/discover`.
- Check A2A v1.0.1 release versus the latest specification landing page, card-signing optionality, and deployed verification.
- Trace IBM Agent Communication Protocol's disposition relative to A2A; distinguish it from the editor-facing Agent Client Protocol and the unrelated commerce ACP.
- Read current official EU implementation timetable and enacted amendments, not merely proposed delay dates, before assigning effective dates to high-risk obligations.
- Establish real deployments and interoperability of AGNTCY identity and SLIM, OpenID AAuth, and SPIFFE agent identity.
- Follow NIST agent identity initiative, OWASP agentic top ten, ISO/IEC 42001, CNCF agent work, and supply-chain signing/provenance practices.
- Recheck AP2, x402 and commerce ACP primary sources; the AP2/x402 documentation URL returned 404.

## Looked for, not found
- MCP official registry status, MCP server signing/attestation requirements, MCP governance membership, named MCP adopters, and confirmation of a later-than-July revision: not established in the sources read.
- Verified list of AAIF members/projects, named A2A commercial adopters, IBM ACP migration and editor-facing ACP relationship: not established; retrieved AAIF pages omit their dynamic lists.
- AGNTCY SLIM version, transport guarantees and actual production implementers: not established from the retrieved overview.
- NIST or OWASP guidance, ISO/IEC 42001, specific agent audit or transparency-log standards, and Sigstore/SLSA/in-toto usage for MCP servers or skills: not established in the sources read.
- Current legally effective EU high-risk applicability dates and the status of later amendments: not established; no dates inferred.
- AP2/x402/commerce ACP authoritative status: not established because the selected official AP2 source failed with HTTP 404.

## Sources read
1. https://modelcontextprotocol.io/specification/2026-07-28/changelog?full=1 — Model Context Protocol, undated; revision date appears in URL.
2. https://a2a-protocol.org/latest/specification/ — Linux Foundation / A2A project, undated; live page is date evidence.
3. https://github.com/a2aproject/A2A/releases — A2A project, undated page; individual release notes dated 2026-05-26 and 2026-03-12.
4. https://aaif.io/projects?hsLang=en — Agentic AI Foundation, undated; live page is date evidence.
5. https://aaif.io/members?hsLang=en — Agentic AI Foundation, undated; live page is date evidence.
6. https://agntcy.org/ — AGNTCY / LF Projects, undated; live page is date evidence.
7. https://datatracker.ietf.org/doc/html/draft-ietf-wimse-aims — IETF, 2026-11-02.
8. https://openid.net/announcing-the-agent-auth-aauth-working-group/ — OpenID Foundation, 2026-11-24.
9. https://ai-act-service-desk.ec.europa.eu/en/ai-act/article-12 — European Commission AI Act Service Desk, undated; live page is date evidence.
10. https://ai-act-service-desk.ec.europa.eu/en/ai-act/article-26 — European Commission AI Act Service Desk, undated; live page is date evidence.
11. https://ap2-protocol.org/topics/ap2-and-x402 — AP2 documentation, undated; fetch failed HTTP 404 and supplies no claim.
12. https://spec.identity.agntcy.org/docs/intro — AGNTCY, undated; page copyright 2026 is date evidence, not a publication date.
