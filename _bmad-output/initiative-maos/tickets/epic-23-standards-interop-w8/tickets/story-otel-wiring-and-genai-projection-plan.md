---
title: "OpenTelemetry wiring and GenAI projection"
type: feature
ticket: 3
status: done
route: full
route_source: auto
baseline_revision: f41f79bb419c1cfdfbf5e6d7fcdeb839ccdbcbcd
risk: medium
---

# OpenTelemetry wiring and GenAI projection — migrated historical plan

## Intent

Configured OTLP exports redacted GenAI task traces with matching cost-frame token counts.

## Boundaries & Constraints

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

The exact original acceptance criteria and decisions remain in _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-3-otel-wiring-and-genai-projection.md#acceptance-criteria; preserve all subcriteria and later rulings. This record does not represent a new plan approval.

## Implementation Notes

GenAI semantic conventions v0.1.0 at d0e74ba6c48b. Local branch `bmad/23.3-otel-local` starts the typed projection and privacy slice from main. The original size-first decision controlled transport adoption. Under the 2026-12-06 local-evidence ruling, local candidate evidence replaces the prerequisite that 23.4's cursor/reader idiom be landed and usable for this closure. 23.3 uses its own reader and cursor, acknowledgement and cursor namespace. Revalidation against the landed 23.4 reader and fence is a deferred LANDING obligation. 23.4 explicitly has no floor, so retain the OTLP-owned bounded floor and `otel.gap` required by D-23-3-15 A.

Parallel execution (2026-12-05): implement the independent durable reader and HTTP JSON candidate outside the kernel. The 23.4 reference for ordered insertion identity, cursor durability and fence semantics is `f3296e3309af234e8ea0da30f0c2bff5fa836c0c` plus a local four-file delta of SHA-256 `e57a9e2cf06153e93adb7c77e96b0307edb9612f091efa0cde2475ef4d7d4202`. That pointer is a semantics reference, not a code dependency: its four files import `maos_domain::forget_fence`, `maos_audit::insertion::DispatchTicket` and `maos_audit::siem_cursor`, none of which exist at `f3296e33`, and this story links none of that code (its own cursor store, its own floor, its own `maos-iac` unpayloaded reader). Re-bind it to the complete 23.4 patch hash once the 23.4 tree is frozen. The reference's local `export_core_23_4` passed 19 cases. Consume only ordered insertion identity, cursor durability, and reader/fence semantics; do not couple acknowledgements or import the TLS collector path.

Kernel crates: `crates/maos-kernel-core` is unchanged. `crates/maos-domain` carries exactly the design's T4 (`SecretKey::OtlpBearer`, +6/−1 lines); the cursor-file helper that an earlier draft had put there lives in `maos-bin`'s `purge` module, so `data_root.rs` is the base file again.

## Verification

Before landing, revalidate against the landed 23.4 reader and fence, AC7 restart/gap and bad early-cursor witnesses, and all other original AC1–AC10 requirements; re-measure the integrated release binary. No hosted work or production collector was authorized.

Everything below ran offline on the final candidate with `--locked`. The evidence logs are kept outside the repository because it is public.

**Tests on the final tree.** `maos-telemetry` with `otlp-http,iac-reader`: 7 unit tests, the environment isolation test, 22 gate tests, `otlp_durable_23_3` 39, `otlp_genai_23_3` 19, `otlp_http_23_3` 13, `otlp_live_23_3` 1 and `otlp_privacy_23_3` 2; without features 77 pass. The whole `maos-iac` crate (123 library tests and its integration tests) passes, as do the `maos-secrets` HTTP-KMS tests, the bound transport and a short non-2xx body among them. `maos-bin`: `otel_wiring_23_3` 14 against a real daemon, the 9 unit tests of the extracted export loop, and `online_adapters_23_0`, `maos_uninstall_16_4` and `cohort_daemon_smoke_13_5c` with a random 0600 `MAOS_AUDIT_KEY` exported.

**Build shapes and gates**: the six `cargo check -p maos-bin` shapes and `maos-telemetry` with and without `otlp-http`; composition-root completeness (11 adapters, 20 constructions), the env contract (168 variables), the workspace count (60), the service boundary, the dependency closure, the stability matrix, the kernel baseline (28,394 lines, the pin unchanged), the ticket tree, `cargo deny` and `rustfmt --check` on every changed file. `check-air-gap` reports the std `TcpListener` and `getaddrinfo` symbols that CI already records as an advisory observation; the netns witness is hosted-only.

**Restart and expiry evidence (AC7, partial).** A real daemon SIGKILLed with its batch's acknowledgement held re-sends identical span ids after restart and never re-sends an acknowledged task; a real sealed segment expired through the production `rotate_through`/`expire_segments` is one `audit.segment.expired` row followed by one `otel.gap` row and no exported trace; a segment that expires while a page is being read is a journaled gap, never a silently skipped range. Deferred: the 60-minute rotation-floor lapse inside a running daemon (real clock, no operator knob); it is proven only at unit level with an injected clock.

**Transport decision, D-23-3-01/-06/-07** (GNU strip 2.44, rustc 1.100.0, stripped): the gRPC candidate measured 40,999,256 B without TLS, so a lower bound, and OTLP over HTTP with JSON measured 39,625,304 B. gRPC is 1,373,952 B larger, so B, the hand-written HTTP exporter, is the transport and the never-wired gRPC candidate was deleted. The AC8 clean cutover is applied: the `otlp` feature, `opentelemetry-otlp`, the direct `tonic` dependency and the SDK `testing` feature in normal dependencies are removed; `tonic` 0.13.1 and `prost` 0.13.5 leave `Cargo.lock` and `cargo deny check` passes. **D-23-3-07 RULED (2026-12-06):** the final candidate measured 39,737,816 B stripped; the operator raised the in-tree limit to 48,836,277 B. This ceiling supersedes the older 41,943,040 B ruled ceiling for the in-tree gate; it is not an integrated-binary measurement, which remains a landing obligation.

**Proven red (T7).** One deliberate mutation per acceptance criterion, each restored byte-identically afterwards, fails exactly its witness: AC1 an exporter installed with no endpoint; AC2 a tool span with a wrong GenAI operation name (the first plant stayed green until the operation name was asserted on every span kind); AC3 a row joined to an open task by spirit pid alone, the boot ignored; AC4 the bearer in a second header; AC5 a delivery that waits on the exporter; AC7 a skipped segment that is not detected. AC7's restart plant, the cursor moved before the 2xx, was run in the earlier pass.

**Reviews.** Three independent read-only reviews followed the first pass. The first (F1–F22) is closed except for the labelled boundaries below: a partial rejection is never re-sent; retryable failures back off; a redirect through the policed transport is parked, not retried; the live sink reads no `OTEL_*`; every byte the collector receives is scanned for planted content; tasks acknowledged above a pinned cursor are persisted in a bounded acknowledged set; pages are read without the payload column; the floor timer is durable; windows join by boot and pid; reset evidence is kept; `service.instance.id` is random per boot; the `RELEASE-HOLDS` rows and the reference doc match the code; kind-3 halt raises inside a directed task are projected to `maos.halt`, and `maos.capability` is labelled not wired (the design's fallback C: no kind-7 writer carries a capability scope label). The second (M0–M3, L1–L10) is closed except L6, which is deliberate: the kernel trim above; a park whose journal write failed is retried without re-exporting; every counter is on the operator status line; an unreadable 2xx is parked as `ack_malformed`; 405/406/411/415 are held like 404; the floor lapses without a writable cursor file; no attached row is dropped by a clock step; one held batch does not slow the scan; the export loop is extracted and unit-tested; the daemon tests scrub `OTEL_*`, read the exporter's thread from `/proc` and prove a blank endpoint is unset; the AC5(a) witness has no elapsed-time assertion and a hang guard; `TimedHttp` binding is tested. The third found that the unreadable-2xx rule also caught a non-2xx answer with a short body: the transport now keeps the status of a failed answer, so it is held and retried. It also closed the last items: a halt raise tagged `halt.carried` is projected (a carry row is told by its correlation id), a maximum-size cursor round-trips under 16 KiB in a test, and the records name the status-line fields.

**Accepted boundaries and partial AC3.** A halt raised outside a directed task is counted and not exported (hold row 23-3.k); the label rule is a reviewed deny-list (row 23-3.c); a build without `network` ignores `MAOS_OTLP_ENDPOINT`, a DNS outage at boot is exit 78 and the bearer header is not zeroised; there is no retry cap (a batch that keeps failing holds the cursor until the rotation floor lapses); each replay page reads its live rows under the log mutex. AC3 remains partial: no daemon-level run includes a real model and tool call, because no existing fixture makes a Spirit call a provider and an MCP tool inside a directed task (the reader is proven on rows written through the real adapter and the projection on the same shapes); that witness is deferred.

**Deferred LANDING obligations:** revalidate against the landed 23.4 reader and fence and re-measure the integrated release binary. AC9 hosted legs and AC10 landing evidence directory remain deferred, not passed; AC3's real-model-and-tool daemon witness and AC7's running-daemon 60-minute floor lapse also remain unproved.

Historical tracker: _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml.
