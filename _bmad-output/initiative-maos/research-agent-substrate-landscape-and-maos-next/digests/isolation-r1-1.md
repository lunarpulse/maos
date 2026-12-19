# Digest: isolation and edge substrates — round 1

## Findings

Undated pages are live documentation or live vendor pages accessed 2026-12-18; their publication and last-modified dates were not displayed. Access date establishes observation, not publication freshness. Claims marked stale exceed the applicable freshness bar. Vendor adoption and performance figures are vendor claims, not independently verified.

### Cloudflare Agents, Sandbox and Dynamic Workers
- [Axes 1, 2, 6] Cloudflare offers a Linux container inside a dedicated-kernel microVM and a separate Dynamic Worker JavaScript sandbox using V8 plus a process-level sandbox; one Worker can invoke both, but Dynamic Workers cannot start child processes or use native add-ons. | source: https://developers.cloudflare.com/sandbox/concepts/ | publisher: Cloudflare | pub: 2026-11-24 | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 2, 3] Dynamic Workers do not inherit host bindings, credentials or data, and host code selects provided methods; generic Dynamic Workers can access the Internet unless `globalOutbound` is set to null. | source: https://developers.cloudflare.com/sandbox/concepts/ | publisher: Cloudflare | pub: 2026-11-24 | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 1, 2, 3, 6] Experimental Code Mode uses a Dynamic Worker per execution pass, defaults external fetch/connect to blocked, and exposes host-managed connectors for MCP, OpenAPI, AI SDK tools or custom code without handing connector credentials to generated code. | source: https://developers.cloudflare.com/agents/tools/codemode/how-it-works | publisher: Cloudflare | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 5, 8] Code Mode records connector calls, pending approvals and snippets in SQLite-backed Durable Object facets; approval aborts and reruns the code, replaying recorded prior results, but stale running executions are marked errors rather than automatically resumed. | source: https://developers.cloudflare.com/agents/tools/codemode/how-it-works | publisher: Cloudflare | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 6, 8] Code Mode replay requires matching connector call order and arguments; nondeterminism needs explicit recorded steps, and concurrent calls can produce replay divergence. | source: https://developers.cloudflare.com/agents/tools/codemode/how-it-works | publisher: Cloudflare | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### E2B
- [Axes 1, 2, 3] E2B documents one Firecracker/KVM microVM and guest kernel per session, per-sandbox IP/CIDR/domain allow-deny controls, optional fail-closed SOCKS5 proxy, and secret resolution at egress rather than in the guest. | source: https://e2b.dev/enterprise | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 1, 6] E2B lists managed Cloud, customer-VPC data planes with E2B control plane on AWS/GCP/Azure, and an available Apache-2.0 E2B Embed single-node stack; its separate private-cloud deployment is in development rather than generally available. | source: https://e2b.dev/enterprise | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 3, 5] E2B documents enterprise SSO/SCIM and cloud workload identity, but says RBAC is planned. | source: https://e2b.dev/enterprise | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 4, 8, 10] E2B documents pause, snapshot and fork, signed lifecycle webhooks, enterprise OTLP metrics/logs, and per-second CPU/RAM billing while running with no paused-sandbox charge. | source: https://e2b.dev/enterprise | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axis 11] E2B claims more than three billion sandboxes started and more than 27 million monthly SDK downloads; these are self-reported, not independently verified. | source: https://e2b.dev/enterprise | publisher: E2B | pub: undated | accessed: 2026-12-18 | confidence: medium | class: trajectory

### Daytona
- [Axes 1, 2, 6, 8] Daytona describes sandbox computers with dedicated kernels, filesystems, network stacks and allocated resources, OCI/Docker compatibility and persistence; its documentation lists Python, TypeScript, Ruby, Go and Java SDKs, API and CLI. | source: https://www.daytona.io/docs/en/ | publisher: Daytona | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 3, 5, 6, 8] Daytona documentation lists MCP, snapshots, volumes, audit logs, secrets, network limits and bring-your-own-compute, but the overview does not establish their precise availability or isolation implementation. | source: https://www.daytona.io/docs/en/ | publisher: Daytona | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [Axis 11] Daytona's overview distinguishes v0 from the newer v2 platform and gives separately namespaced SDK entry points for migration. | source: https://www.daytona.io/docs/en/ | publisher: Daytona | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory

### Modal Sandboxes
- [Axes 1, 2] Modal says each sandbox can select either gVisor user-space syscall handling or a KVM microVM with its own Linux kernel; its product page describes GPU sandboxes and domain egress controls. | source: https://modal.com/products/sandboxes | publisher: Modal | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 6, 8] Modal documents custom sandbox images and filesystem snapshots, including full or partial filesystem snapshots. | source: https://modal.com/products/sandboxes | publisher: Modal | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axis 10] Modal lists $0.1419 per physical CPU core-hour, described as two vCPU equivalent, and $0.0240 per GiB-hour, billing per second at the maximum of requested and actual resources; the page states a 0.125-core minimum. | source: https://modal.com/products/sandboxes | publisher: Modal | pub: undated | accessed: 2026-12-18 | confidence: medium | class: pricing
- [Axis 11] Modal claims its scheduling infrastructure has been tested at over one million concurrent sandboxes; the page presents customer quotations from Cognition, Linear and Ramp, not independently verified adoption metrics. | source: https://modal.com/products/sandboxes | publisher: Modal | pub: undated | accessed: 2026-12-18 | confidence: medium | class: trajectory

### Vercel Sandbox
- [Axes 1, 2, 5] Vercel documents managed Linux Firecracker microVMs with per-sandbox filesystems and networks, outbound network restrictions, and optional separate Linux users for agents within a sandbox; the Linux users are not separate microVMs. | source: https://vercel.com/docs/sandbox | publisher: Vercel | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 3, 6] Vercel provides project OIDC or access-token authentication, managed GitHub/npm/AI Gateway credentials, custom OCI images via its container registry, and JavaScript/TypeScript and Python SDKs plus a CLI. | source: https://vercel.com/docs/sandbox | publisher: Vercel | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [Axis 8] Vercel says persistent sandboxes automatically save state on stop and resume, with snapshots and attached Drives available for filesystem persistence. | source: https://vercel.com/docs/sandbox | publisher: Vercel | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [Axis 10] Vercel bills active CPU and allocated memory; its published `iad1` example for one vCPU and 2 GB is $1.05/day at 1% CPU or $4.09/day fully busy, excluding other charges and included usage. | source: https://vercel.com/docs/sandbox | publisher: Vercel | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: pricing

### WASI and Wasmtime
- [Axes 1, 7, 11] WASI's release documentation calls 0.2 stable but superseded and 0.3 stable/current, adding native async; it says Wasmtime 46 and later enables 0.3 components by default while most other toolchains still target 0.2 and jco's Node 0.3 shim is experimental. | source: https://wasi.dev/releases | publisher: Bytecode Alliance / WASI.dev | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [Axes 1, 11] WASI 1.0 is not listed as released: the standardization phases required before it are still undefined, according to the releases page. | source: https://wasi.dev/releases | publisher: Bytecode Alliance / WASI.dev | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [Axis 11] The roadmap records WASI 0.3.0 as shipped on 2026-06-11, while its release schedule still labels 0.3.2 and 0.3.3 as planned despite their scheduled dates having passed; patch-level current status is therefore not established by this page. | source: https://wasi.dev/roadmap | publisher: Bytecode Alliance / WASI.dev | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory
- [Axes 6, 7] WASI components support cross-language composition via interfaces; WASI 0.1 modules have wider runtime support and are widely used in production, which should not be conflated with universal 0.3 tooling readiness. | source: https://wasi.dev/releases | publisher: Bytecode Alliance / WASI.dev | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard

### Microsoft Wassette
- [Axes 1, 2, 6, 7] Wassette is an MIT-licensed MCP runtime for WebAssembly components using Wasmtime isolation, with documented loading of a component from an OCI registry and integrations with coding-agent MCP clients. | source: https://github.com/microsoft/wassette | publisher: Microsoft | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [Axes 1, 11] The Wassette repository explicitly warns it is early development and not production-ready. | source: https://github.com/microsoft/wassette | publisher: Microsoft | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### wasmCloud
- [Axes 4, 6, 7] wasmCloud v2 packages components and WIT interfaces as OCI artifacts rather than container images; `wash` publishes them, compatible registries store them, and Kubernetes workload manifests can reference them. | source: https://wasmcloud.com/docs/overview/packaging | publisher: wasmCloud | pub: 2026-07-29 | accessed: 2026-12-18 | confidence: high | class: features
- [Axis 6] The packaging documentation identifies wasm.directory as a community-run index over OCI registries, rather than a single mandatory registry. | source: https://wasmcloud.com/docs/overview/packaging | publisher: wasmCloud | pub: 2026-07-29 | accessed: 2026-12-18 | confidence: high | class: features

### Spin / Fermyon and wasmcp
- [Axes 1, 2, 6, 7] A stale November 2025 Spin guide describes wasmcp composing Rust, Python and TypeScript tool components into a sandboxed MCP server component, deployable locally, on Kubernetes or Fermyon Wasm Functions, with stdio and Streamable HTTP transports. | source: https://spinframework.dev/blog/mcp-with-wasmcp | publisher: Spin Framework | pub: 2025-11-25 | accessed: 2026-12-18 | confidence: medium | class: features
- [Axes 4, 6] The stale guide says wasmcp framework components are pulled from GitHub Container Registry and component binaries can be pushed to and pulled from OCI registries; it does not establish signing or signature verification. | source: https://spinframework.dev/blog/mcp-with-wasmcp | publisher: Spin Framework | pub: 2025-11-25 | accessed: 2026-12-18 | confidence: medium | class: features

### OS-level isolation status
- [Axis 2] In the sourced deployments above, E2B and Vercel document Firecracker microVMs and Modal offers gVisor or KVM microVM isolation; these are provider configurations, not evidence about which coding-agent CLIs use Landlock, seccomp or Seatbelt. | source: https://modal.com/products/sandboxes | publisher: Modal | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

## Contradictions

- The Cloudflare general Dynamic Worker documentation says Internet access is available unless disabled, whereas the Code Mode executor documentation says it disables external fetch/connect by default; these are different configuration layers, not evidence of a product contradiction. Sources: https://developers.cloudflare.com/sandbox/concepts/ and https://developers.cloudflare.com/agents/tools/codemode/how-it-works.
- WASI roadmap labels the scheduled October and December 2026 patch releases as planned despite the dates being past; the live releases page declares 0.3 stable/current without identifying the newest patch. Sources: https://wasi.dev/roadmap and https://wasi.dev/releases. Actual patch release status not verified from a read source.

## Leads

- Verify current WASI 0.3 patch releases against tagged releases, and check Wasmtime and other runtime compatibility on a dated source.
- Check E2B Embed's single-node air-gap operational prerequisites and the status/timing of its separate private cloud; examine signed webhook verification and agent/tool artifact signing.
- Check current wasmCloud, Spin/Akamai, wasmcp and Wassette release notes for production support, signing, attestations, policy and actual component-registry trust enforcement.
- Check Cloudflare agent identity, payments, managed pricing, GA/preview boundaries, and coding-agent OS sandbox implementations.
- Inspect provider pricing pages, security documentation and recent issue trackers for Daytona, E2B, Modal and Vercel, including complaints fixed since reporting.

## Looked for, not found

- Cloudflare agent identity/payment implementation, SDK license, exact deployment and GA status, prices, agent/tool catalog, spend controls and kill switch were not established from sources read.
- E2B current numerical prices, agent budget controls and portable migration cost were not established from sources read.
- Daytona isolation primitive, exact egress defaults, token brokering, deployment/license details, current prices and rollback semantics were not established by its overview.
- Modal self-host/air-gap, license, identity brokering, human approvals, durable execution, current session limits and migration costs were not established by its product page.
- Vercel self-host/air-gap or license, HITL controls, kill switch, numerical session limits and leaving costs were not established by its overview.
- A project demonstrably verifying signed agent or MCP-tool WASM components from an OCI registry was not established; OCI distribution alone is not signing or provenance.
- wasmCloud and Spin runtime production support status, current security/egress behavior, licenses, signing and Akamai relationship were not established; do not infer experimental or production readiness from the older Spin guide.
- Landlock/seccomp/Seatbelt-specific coding-agent shipping status, recent independent user complaints, and whether prior complaints were fixed were not established.

## Sources read

1. https://developers.cloudflare.com/sandbox/concepts/ — Cloudflare, 2026-11-24.
2. https://developers.cloudflare.com/agents/tools/codemode/how-it-works — Cloudflare, undated; live documentation accessed 2026-12-18.
3. https://e2b.dev/enterprise — E2B, undated; live vendor page accessed 2026-12-18.
4. https://www.daytona.io/docs/en/ — Daytona, undated; live documentation accessed 2026-12-18.
5. https://modal.com/products/sandboxes — Modal, undated; live vendor page accessed 2026-12-18.
6. https://vercel.com/docs/sandbox — Vercel, 2026-12-16.
7. https://wasi.dev/releases — Bytecode Alliance / WASI.dev, undated; live documentation accessed 2026-12-18.
8. https://wasi.dev/roadmap — Bytecode Alliance / WASI.dev, undated; live documentation accessed 2026-12-18.
9. https://github.com/microsoft/wassette — Microsoft, undated; live repository accessed 2026-12-18.
10. https://wasmcloud.com/docs/overview/packaging — wasmCloud, 2026-07-29.
11. https://spinframework.dev/blog/mcp-with-wasmcp — Spin Framework, 2025-11-25.
