# Digest: WebAssembly agent and tool substrates — round 2

## Findings

### Wasmtime
- [axis 1] Wasmtime 51.0.2 is the latest stable release shown, dated 2026-12-17; 52.0.0-rc.1 is a prerelease. | source: https://github.com/bytecodealliance/wasmtime/releases | publisher: Bytecode Alliance | pub: 2026-12-17 | accessed: 2026-12-18 | confidence: high | class: version
- [axis 2] Release 51.0.2 fixes a Winch table-operation flaw that could let a guest corrupt host memory, a cross-thread GC root problem that could panic the host, and a nested async-fiber stack-limit problem that could abort the host; the release page also lists fixes in 50.0.5, 48.0.12 and 36.0.25. | source: https://github.com/bytecodealliance/wasmtime/releases | publisher: Bytecode Alliance | pub: 2026-12-17 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] CVE-2026-47261 allowed WASI path_open(TRUNCATE) to bypass the host's FilePerms::WRITE restriction; RustSec lists patched ranges beginning at 24.0.9, 36.0.10, 44.0.2 and 45.0.0 for their respective branches. | source: https://rustsec.org/advisories/RUSTSEC-2026-0149.html | publisher: RustSec | pub: 2026-05-22 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 2] The undated Wasmtime configuration API documents fuel consumption, epoch interruption and an allocation strategy, but the retrieved page is for 53.0.0-dev, not the current stable 51 release; it should not be treated as proof of the exact 51 defaults or pooling settings. Date evidence: documentation identifies its dev version and was retrieved on the access date. | source: https://docs.wasmtime.dev/api/wasmtime/struct.Config.html | publisher: Bytecode Alliance | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 9] The same 53.0.0-dev documentation states that native-debugger DWARF requires configuration and the debug-builtins build feature, is incompatible with Winch, and guest-level breakpoints, stepping and watchpoints are not yet supported; this is not evidence of exact 51 behavior. Date evidence: dev version and access date. | source: https://docs.wasmtime.dev/api/wasmtime/struct.Config.html | publisher: Bytecode Alliance | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

### WASI
- [axis 7] WASI 0.3.3 was released on 2026-12-08 and requires compatible runtimes and toolchains to support component-model cooperative thread built-ins; only one cooperative thread runs at a time per instance and parallel thread spawning is excluded. | source: https://github.com/WebAssembly/WASI/releases | publisher: WebAssembly WASI subgroup | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: standard
- [axis 7] WASI 0.3.2 was tagged 2026-10-13, and the release listing includes 0.3.0 and 0.3.1 as well as 0.3.3; the living roadmap identifies 0.3.0 as shipped on 2026-06-11 and 0.3.1 on 2026-08-11. | source: https://github.com/WebAssembly/WASI/releases | publisher: WebAssembly WASI subgroup | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: standard
- [axis 7] The undated living WASI roadmap says Wasmtime 46 and later enable WASI 0.3 by default and jco also supports it; 0.3 uses native async functions, streams and futures, replacing the 0.2 wasi:io package. Date evidence: roadmap names the June and August 2026 releases and was accessed on the stated date. | source: https://github.com/bytecodealliance/wasi.dev/blob/main/docs/roadmap.md | publisher: Bytecode Alliance | pub: undated | accessed: 2026-12-18 | confidence: high | class: standard
- [axis 7] WASI 0.3.3 also introduces an HTTP filter world behind an unstable release flag, distinct from the released cooperative-thread built-ins. | source: https://github.com/WebAssembly/WASI/releases | publisher: WebAssembly WASI subgroup | pub: 2026-12-08 | accessed: 2026-12-18 | confidence: high | class: standard

### wasmCloud
- [axis 1] wasmCloud 2.14.0 is marked the latest release and was published 2026-12-16. | source: https://github.com/wasmCloud/wasmCloud/releases | publisher: wasmCloud | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: version
- [axis 7] In wasmCloud v2's Kubernetes-native architecture, an operator schedules workloads to healthy host pods over NATS, while a runtime gateway reverse-proxies HTTP directly to component hosts rather than sending the HTTP data plane through NATS; each HTTP request instantiates a preloaded component. This architectural explanation is stale against the three-month feature freshness bar. | source: https://wasmcloud.com/community/2026-04-01-community-meeting/ | publisher: wasmCloud | pub: 2026-04-01 | accessed: 2026-12-18 | confidence: medium | class: features
- [axis 3] The v2.14.0 changelog lists workload plugin-secret references, scoped TLS egress for host plugins, issuer-selected SPIFFE IDs, host-component plugins enabled by default, and a prompt before loading project plugins requesting host access. | source: https://github.com/wasmCloud/wasmCloud/releases | publisher: wasmCloud | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 4] wasmCloud's v2.14.0 release includes Sigstore JSON and SPDX SBOM assets for runtime images; this is release-artifact evidence, not proof of mandatory verification of third-party agent or tool components. | source: https://github.com/wasmCloud/wasmCloud/releases | publisher: wasmCloud | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 4] The 2.14.0 changelog explicitly adds documentation stating that signed leases do not cover grant scope; the release listing alone does not establish a complete threat model for leases. | source: https://github.com/wasmCloud/wasmCloud/releases | publisher: wasmCloud | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: features

### Spin
- [axis 1] Spin 4.4.0 is marked latest, published 2026-12-16; the release includes instructions to verify the Spin executable with cosign, which does not establish enforced verification of application components. | source: https://github.com/spinframework/spin/releases | publisher: Spin Project | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: version
- [axis 7] Spin 4.1 describes independently compiled and sandboxed Wasm HTTP middleware components, composed by importing and exporting wasi:http/handler; a dependency inherits outbound-host configuration only when explicitly granted. This August announcement is stale against the three-month feature bar. | source: https://spinframework.dev/blog/announcing-spin-4-1 | publisher: Spin Project | pub: 2026-08-26 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] Spin 4.1 describes local HTTP service chaining across WASIp2 and WASIp3 and support for both the final 0.3.0 and March 2026 0.3 release-candidate interfaces. This August announcement is stale against the three-month feature bar. | source: https://spinframework.dev/blog/announcing-spin-4-1 | publisher: Spin Project | pub: 2026-08-26 | accessed: 2026-12-18 | confidence: high | class: features
- [axis 11] The 4.4.0 changelog lists an agent-sandbox proposal and a governance update listing a spin-code-sandbox project; these entries alone do not establish a generally available agent runtime. | source: https://github.com/spinframework/spin/releases | publisher: Spin Project | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: high | class: trajectory

### Wassette
- [axis 1] Microsoft's undated repository README calls Wassette early development and explicitly not production-ready; it is an MIT-licensed MCP runtime for WebAssembly components and demonstrates loading a component using an OCI URL. Date evidence: live repository read on access date; no dated release was established by this source. | source: https://github.com/microsoft/wassette | publisher: Microsoft | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 7] The same README describes Wasm components as reusable without MCP-specific implementation, with Wassette providing the MCP integration over the Wasmtime sandbox. Date evidence: live repository read on access date. | source: https://github.com/microsoft/wassette | publisher: Microsoft | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### IronClaw
- [axis 6] NEAR AI's undated README describes dynamically built WASM tools and hot-loadable WASM tools and channels, as well as separate MCP-server integration. Date evidence: live repository read on access date; release version was not established. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [axis 3] IronClaw's README claims untrusted WASM tools have capability-based permissions, secrets are injected at the host boundary rather than exposed directly to tools, and HTTP access uses explicitly approved hosts and paths; this is a project description, not an independent security validation. Date evidence: live repository read on access date. | source: https://github.com/nearai/ironclaw | publisher: NEAR AI | pub: undated | accessed: 2026-12-18 | confidence: medium | class: features

### Isolation comparison
- [axis 2] A June 2026 security analysis contrasts capability-scoped Wasm with gVisor's userspace-kernel interception and microVM hardware virtualization with a guest kernel; it identifies Wasm compilation and lack of a full Linux/POSIX environment as compatibility limits, and describes layering as possible. Its qualitative strength ranking is the author's assessment, not a controlled comparative security measurement. This analysis is stale against the three-month feature bar. | source: https://secagentlabs.com/blog/agent-tool-sandboxing-isolation-layers | publisher: secagentlabs Research | pub: 2026-06-24 | accessed: 2026-12-18 | confidence: medium | class: features

## Contradictions
- The living roadmap still calls 0.3.2 and 0.3.3 planned, whereas the authoritative release list shows 0.3.2 released October 13 and 0.3.3 December 8, 2026: https://github.com/bytecodealliance/wasi.dev/blob/main/docs/roadmap.md versus https://github.com/WebAssembly/WASI/releases. The roadmap's prospective cooperative-thread status is similarly superseded by the 0.3.3 release notes.
- wasmCloud's April meeting says Wasmtime 43 shipped a WASI P3 release candidate, whereas the living roadmap says Wasmtime 46+ enables final WASI 0.3 by default; these refer to different milestones rather than evidence of a conflict: https://wasmcloud.com/community/2026-04-01-community-meeting/ and https://github.com/bytecodealliance/wasi.dev/blob/main/docs/roadmap.md.

## Leads
- Spin's 4.4 changelog points to agent-sandbox proposal #3760 and spin-code-sandbox governance change #3794; investigate implementation and actual release status rather than treating a proposal as GA: https://github.com/spinframework/spin/releases.
- wasmCloud 2.14.0 links to changes concerning signed-lease grant scope, scoped plugin TLS, and user approval of host-accessing plugins; inspect linked pull requests for exact trust boundaries: https://github.com/wasmCloud/wasmCloud/releases.
- Wassette repository lists release highlights through v0.8.1, but a file listing is not evidence that it is the latest released version: https://github.com/microsoft/wassette.

## Looked for, not found
- Searched Wasmtime releases and 2026 WASI security advisories; exact current LTS support policy and exact stable pooling/resource-limit configuration were not established in the sources read.
- Searched WASI 0.3 and 1.0 release timing; specific current 1.0 blockers were not established in the roadmap and tagged releases read.
- Searched wasmCloud 2026 architecture and releases; exact CNCF maturity, named production adopters, wascap policy, and enforcement of signatures on third-party components were not established.
- Searched Spin/Fermyon and Wassette 2026 releases; acquisition terms, exact current Wassette release, Wassette's detailed permission schema, and cosign/Notation verification enforcement were not established by the sources read.
- Searched IronClaw WASM sandbox signing; distribution and enforced signature verification for third-party tools were not established by its README.
- Searched broad 2026 WASM agent sandboxing; did not establish primary-source current status for wasmcp, mcp.run/Extism, Hyper-mcp, Docker or Cloudflare equivalents, or a head-to-head benchmark covering WASM, gVisor and microVM attack resistance.
- Searched 2026 WASI/toolchain status; precise current Python, JavaScript and Go component-build compatibility, sizes and debugger limitations beyond Wasmtime dev documentation were not established.

## Sources read
1. https://github.com/bytecodealliance/wasmtime/releases — Bytecode Alliance, 2026-12-17.
2. https://rustsec.org/advisories/RUSTSEC-2026-0149.html — RustSec, 2026-05-22, modified 2026-10-12.
3. https://github.com/bytecodealliance/wasi.dev/blob/main/docs/roadmap.md — Bytecode Alliance, undated; internal dated milestones and access date used.
4. https://github.com/WebAssembly/WASI/releases — WASI subgroup, 2026-12-08.
5. https://wasmcloud.com/community/2026-04-01-community-meeting/ — wasmCloud, 2026-04-01.
6. https://github.com/wasmCloud/wasmCloud/releases — wasmCloud, 2026-12-16.
7. https://github.com/spinframework/spin/releases — Spin Project, 2026-12-16.
8. https://github.com/microsoft/wassette — Microsoft, undated; live repository access date used.
9. https://github.com/nearai/ironclaw — NEAR AI, undated; live repository access date used.
10. https://docs.wasmtime.dev/api/wasmtime/struct.Config.html — Bytecode Alliance, undated; page identifies version 53.0.0-dev, access date used.
11. https://secagentlabs.com/blog/agent-tool-sandboxing-isolation-layers — secagentlabs Research, 2026-06-24.
12. https://spinframework.dev/blog/announcing-spin-4-1 — Spin Project, 2026-08-26.
