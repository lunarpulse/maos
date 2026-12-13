# ENT-1 — Enterprise-governed `cohort-a2a-daemon` posture

**Applies to:** v2.2 and later, `network`-feature builds only.
**Decision record:** [ADR-057](../adr/ADR-057-enterprise-governance-is-a-daemon-posture.md).
**Gate:** `check-multi-tenant-loom` legs `enterprise-governance-reaches-cohort-daemon`, `enterprise-governance-daemon-dead-wire-negative`, `enterprise-governance-daemon-dispatch-threaded` (blocking at v2.2).

There is no enterprise Spirit. The "enterprise-governed Spirit class" is a **posture you instantiate on the collective daemon**, and it attaches to a reference Spirit you already run. This runbook is the template.

---

## 1. What the posture does

With the posture attached, every collective operation the `cohort-a2a-daemon` serves — a cross-team cohort digest read — runs the full chain before it is admitted:

```mermaid
flowchart LR
  A["inbound cohort:digest-read<br/>(TLS-pinned peer)"] --> B["cohort consent gate<br/>(manifest accept tuple)"]
  B --> C["SSO principal<br/>MAOS_SSO_*"]
  C --> D["Enterprise PDP<br/>MAOS_PDP_POLICY*"]
  D --> E["kernel mint<br/>Scope::LoomRead"]
  E --> F["identity.asserted<br/>kind-30 TL row"]
  F --> G["at-rest seal<br/>MAOS_KMS_MASTER_KEY or MAOS_KMS_ENDPOINT"]
  G --> H["SIEM forward<br/>MAOS_SIEM_FILE"]
  H --> I["request admitted<br/>reply obligation minted"]
```

Any refusal in **SSO / PDP / mint / at-rest** turns the pending ACK into a NACK: no grant, no reply obligation, no cohort audit row. A SIEM sink failure is reported to the operator and the record stays buffered in the Transparency Log — it does not refuse the read (the record is already durable; see §6).

Without the posture the daemon serves those same reads with none of it. That was the state of every release before v2.2.

---

## 2. Environment groups

Set as many groups as your deployment governs. Setting **none** leaves the daemon byte-for-byte in its pre-v2.2 behaviour, and the daemon says so on stderr at boot.

### SSO — who is asking

| Variable | Required | Meaning |
|---|---|---|
| `MAOS_SSO_JWKS` | yes, unless `MAOS_SSO_DISCOVERY_ISSUER` | static JWKS document (JSON) for signature verification (the air-gap key source; works with no network) |
| `MAOS_SSO_DISCOVERY_ISSUER` | no | OIDC issuer URL (https, no userinfo, query or fragment) whose discovery document and rotating keys the verifier follows instead of `MAOS_SSO_JWKS`. `MAOS_SSO_ISSUERS` must hold **exactly this one issuer** (one issuer per Host; a second entry is `sso_discovery_issuers_not_exclusive`). Setting it together with `MAOS_SSO_JWKS` leaves SSO configured-down. Needs the `online-adapters` build and a public https issuer (Story 23-2) |
| `MAOS_SSO_JWKS_TTL_SECS` | no | seconds a discovered key set is trusted; default 3600 (1…604800). Only with `MAOS_SSO_DISCOVERY_ISSUER`. Past it, assertions fail closed until a refresh succeeds. The TTL starts when a fetch completes. **Revocation window, in terms of the last published set that contains the key:** a successful refresh revokes a key only when the set it publishes omits it. A fetch can obtain a set containing the key, the issuer can then withdraw it, and that in-flight fetch still completes and renews the key's TTL; the key verifies until the first successful refresh that returns a set without it, and never past the TTL counted from the completion of the last successful fetch whose set contained it (at most 7 days at the maximum TTL, in monotonic time, plus any time the host is suspended, in wall time). Half the TTL plus the idle tick is a scheduling target, not a completion bound: it needs a refresh to start and succeed and `MAOS_SSO_JWKS_MIN_REFRESH_SECS` at most TTL/2; when the minimum equals the TTL the idle-only path can expire the keys (fail closed) before the next fetch completes. An attacker who can block the fetch (without breaking TLS) can keep a withdrawn key valid for the full TTL. A valid but empty key set retires the keys at once; a malformed one keeps them |
| `MAOS_SSO_JWKS_MIN_REFRESH_SECS` | no | minimum seconds between two refresh attempts (measured from when the previous fetch actually began, millisecond resolution); default 30, at most the TTL. Only with `MAOS_SSO_DISCOVERY_ISSUER`. There is no knob for the 30 s fetch bound described below |
| `MAOS_SSO_ISSUERS` | yes | comma-separated trusted `iss` values |
| `MAOS_SSO_AUDIENCE` | yes | expected `aud` |
| `MAOS_SSO_ALGS` | no | allowed algorithms; default `RS256,ES256` |
| `MAOS_SSO_ASSERTION` | yes | the OIDC assertion the daemon presents at issuance; a directed task that carries its own (`maosctl ask --assertion-file`) overrides it for that task's turn |

Any `MAOS_SSO_*` variable being present turns the SSO arm on. If the verifier then cannot be built or is unhealthy, the subsystem is demoted to *configured-down* and **denies** issuance — it never falls open. Configured-down with a typed reason (printed once at boot as `maos: SSO is configured but down: <reason>`, and appended to every denial): both key sources set (`sso_key_sources_exclusive`), a tuning knob without `MAOS_SSO_DISCOVERY_ISSUER` (`sso_tuning_without_discovery`), an unusable knob (`sso_tuning_invalid: <name>`), a discovery issuer that is not https or is not the only entry of `MAOS_SSO_ISSUERS` (`sso_discovery_issuer_not_https`, `sso_discovery_issuer_invalid`, `sso_discovery_issuer_not_trusted`, `sso_discovery_issuers_not_exclusive`), a `MAOS_SSO_*` variable whose value is not valid UTF-8 (`sso_env_not_unicode: <NAME>`; the name, never the value, is printed, and the variable is never read as absent), and a build without `online-adapters` (`sso_discovery_needs_online_adapters`).

**Discovery mode.** An issuer that is unreachable at boot does **not** demote SSO: the Host stays up, issuance is denied (`identity provider is unavailable`) until the first key fetch succeeds, and the refresher retries by itself every minimum interval. A document whose `issuer` differs from the configured one by any byte, a `jwks_uri` that is not https or that resolves to a loopback, link-local, private or reserved address, and a redirect from either URL each load no key. A private-address IdP is not supported. **A fetch that does not answer within 30 s is abandoned** (`sso_discovery_fetch_abandoned`) and the next refresh runs on a fresh worker; at most one abandoned worker exists at a time, and its late answer is dropped. If the issuer **never answers at all and the operating system never times the connection out**, the abandoned and the replacement workers stay stuck and discovery stays down (issuance denied) until one fetch answers; restart the Host if that does not happen. A successful answer with no usable key retires the cached keys. The response body is capped at 10 MiB by the transport before discovery's own 256 KiB check, and the JWKS content type is not checked. A key whose `kid` is over 256 bytes is skipped, not a refusal of the refresh. No positive round trip to a live IdP over TLS has been exercised. **The principal is asserted, not authenticated, at the door** until Story 24-1: whoever holds the door bearer chooses the assertion they carry. A carried assertion is copied in memory (environment value, per-task scope, per-mint string) and none of the copies is zeroised; `maosctl ask --assertion-file` follows symlinks (mounted secrets are symlinks) and checks the opened file (regular file, size cap), so a FIFO is refused.

### PDP — may they

| Variable | Required | Meaning |
|---|---|---|
| `MAOS_PDP_POLICY_FILE` | one of | path to a Cedar policy set |
| `MAOS_PDP_POLICY_INLINE` | one of | inline Cedar policy text |
| `MAOS_PDP_REFRESH_INTERVAL_MS` | no | reconciler cadence, default 30 000 |
| `MAOS_PDP_STALENESS_TTL_MS` | no | fail-closed TTL, default 300 000 |

The daemon evaluates one issuance per collective operation with the authenticated principal's attributes (`sub`, `iss`, `aud`, plus any claim attributes) as PDP request attributes.

### At-rest — sealed

| Variable | Required | Meaning |
|---|---|---|
| `MAOS_KMS_MASTER_KEY` | yes, unless `MAOS_KMS_ENDPOINT` | hex-encoded 32-byte org master key (dev/CI custody; absent, malformed or all-zero refuses the boot) |

The daemon takes its sealer from the *same* hook the collective store uses. Unset ⇒ the governed record is byte-identical plaintext (the v1.5 default). Set-but-unhealthy ⇒ the read is refused; a sealed posture never degrades to plaintext. An invalid KMS configuration refuses the boot (exit 78). An external endpoint that is down at boot does not refuse the boot: sealed writes are refused until a probe succeeds. Sealed Collective rows are write-only until a reader exists (`RELEASE-HOLDS.md` row 23-8.a). **Identity assertions in the Transparency Log are not sealed by this story:** the `identity.asserted` row is plain JSON.

Instead of the local key, an operator who runs a KMS or HSM sets `MAOS_KMS_ENDPOINT` to a `maos.kms.v1` sidecar (wire: `docs/reference/kms-wire-v1.md`; reference sidecar for OpenBao Transit: `examples/kms-sidecar-openbao/`, not a release artifact, not security-reviewed):

| Variable | Required | Meaning |
|---|---|---|
| `MAOS_KMS_ENDPOINT` | instead of `MAOS_KMS_MASTER_KEY` | base URL of the sidecar: `https`, or `http` only to a literal loopback address. Setting both variables refuses the boot. Needs the default (`online-adapters`) build |
| `MAOS_KMS_BEARER` | no | bearer sent on wrap and unwrap to that endpoint; read through the credential store (the environment under `MAOS_SECRETS_BACKEND=encrypted-file`); never logged. While it is pending or unreadable every call is refused and the boot says so |
| `MAOS_KMS_ALLOW_PRIVATE` | no | `1` admits private (RFC 1918 / fc00::/7) **and loopback** addresses for the endpoint, including a name that resolves to them (the connection resolves the name again, so it can move between them); link-local and reserved never |

The endpoint is vetted once at boot. A host **name** is not SSRF-protected (the connection is not bound to the vetted addresses, `RELEASE-HOLDS.md` row 23-8.c): prefer a literal address. Three deployment conditions:

- **Loopback `http` does not authenticate the listener** (row 23-8.b). MAOS sends the data key (base64) and the bearer to whatever process listens on that port; if the sidecar is down another local user can bind the port, answer `/health`, collect data keys and the bearer, and replay the bearer to the real sidecar. Run the sidecar on a privileged or otherwise unclaimable port, or under the same OS user with the port bound before MAOS starts, or put TLS in front and use `https`. A Unix-domain-socket owner check is not implemented.
- **No private-CA `https`** (row 23-8.g): the transport trusts the bundled webpki roots only. Use a loopback sidecar or a publicly-trusted certificate; a CA-bundle setting is a follow-up decision.
- **Timeouts hold for a literal IP only** (row 23-8.d): 5 s per wrap/unwrap and 2 s per probe. For a host name the DNS lookup is not bounded, so a call can block longer; writes are still refused once health goes stale (30 s).

### SIEM — exported

| Variable | Required | Meaning |
|---|---|---|
| `MAOS_SIEM_FILE` | one of the two sinks | localhost sink path for the redacted NDJSON/CEF projection (plain append, process-local watermark: a restart re-sends the retained tail) |
| `MAOS_SIEM_ENDPOINT` | one of the two sinks | `host:port` (IPv6 in brackets, port default 6514) of a syslog-over-TLS (RFC 5425) collector; TLS only, one TLS connection per batch, acknowledged by the collector's `close_notify`; needs `MAOS_SIEM_CA_FILE` and an `online-adapters` build; with `MAOS_SIEM_FILE` it refuses the boot (`siem_config_conflict`) |
| `MAOS_SIEM_CA_FILE` | with the endpoint | PEM CA bundle the collector must chain to (the only trust anchors) |
| `MAOS_SIEM_CLIENT_CERT_FILE` / `MAOS_SIEM_CLIENT_KEY` | both or neither | mutual TLS: the certificate chain, and its PEM private key read through the credential store (`siem-client-key`; never logged, removed by `maos purge`) |
| `MAOS_SIEM_ALLOW_PRIVATE` | no | `1` or `true` admits private and loopback collector addresses; link-local and reserved are always refused |

If a collector never answers `close_notify`, export stalls after the first batch and resends it every 60 s and on nudges without backoff. `siem_sink_no_close_notify` makes the stall visible, but it is not self-healing: up to 512 duplicate rows per attempt can accumulate without a lifetime bound. Repair the collector's close behavior (D-23-4-18 A; RELEASE-HOLDS 23-4.c).

### OTLP — optional traces

| Variable | Meaning |
|---|---|
| `MAOS_OTLP_ENDPOINT` | Trusted collector base URL. MAOS appends `/v1/traces`. Use HTTPS; plain HTTP is allowed only on a literal loopback IP. Unset disables the exporter. Requires `online-adapters`. |
| `MAOS_OTLP_BEARER` | Optional `otlp-bearer` credential in the SecretStore. Sent only to the configured collector; MAOS never follows a redirect. |
| `MAOS_OTLP_ALLOW_PRIVATE` | Set to `1` to admit private collector addresses. Link-local and reserved destinations remain refused. |

MAOS exports trace metadata, not prompts, tool arguments, answers or principal IDs. See [GenAI trace fields](../reference/otel-genai-v0.1.0.md) for delivery and retention behavior.

### A2A — optional external task listener

The Host file's `[host.a2a]` table enables a second TLS socket. Start with one
directable Spirit alias and one peer granted only the required intents. Pin a
client certificate fingerprint or configure the peer's bearer issuer and
subject; a door bearer is not valid on this socket. Distribute
`a2a/card-signing-key.pub.jwk` from the MAOS data root out of band. Do not
distribute the `.p8` key. See [ADR-073](../adr/ADR-073-a2a-v1-http-listener.md)
and [Host configuration](../adr/ADR-071-host-configuration-file.md).

To send outbound only, configure `[[host.a2a.outbound]]` entries in `[host.a2a]` and nothing
else: the Host then opens no listener. Every effective listener audience (the configured
`audience`, else the interface URL of each exposed alias) must differ from
`MAOS_SSO_AUDIENCE`; an outbound `bearer_file` must be a regular file (no symlink), mode
`0600`, at most 4,096 bytes; the Host refuses to boot otherwise. The listener has no per-source
connection bound, so put a firewall or proxy in front of an exposed port. Authentication
failures are counters and a rate-limited stderr line, never log rows; a denial of an admitted
peer is one rupture row. A2A tasks are capped at 8 queued per peer, 128 per Host and, per
exposed Spirit, half of its queue (16 of 32, derived); a `peer_queued` above 16 is refused at
boot. Peers together never take the other half of a Spirit's queue, so they never refuse the
operator door's own `ask`.

### A2A — optional external task listener

The Host file's `[host.a2a]` table enables a second TLS socket. Start with one
directable Spirit alias and one peer granted only the required intents. Pin a
client certificate fingerprint or configure the peer's bearer issuer and
subject; a door bearer is not valid on this socket. Distribute
`a2a/card-signing-key.pub.jwk` from the MAOS data root out of band. Do not
distribute the `.p8` key. See [ADR-073](../adr/ADR-073-a2a-v1-http-listener.md)
and [Host configuration](../adr/ADR-071-host-configuration-file.md).

To send outbound only, configure `[[host.a2a.outbound]]` entries in `[host.a2a]` and nothing
else: the Host then opens no listener. Every effective listener audience (the configured
`audience`, else the interface URL of each exposed alias) must differ from
`MAOS_SSO_AUDIENCE`; an outbound `bearer_file` must be a regular file (no symlink), mode
`0600`, at most 4,096 bytes; the Host refuses to boot otherwise. The listener has no per-source
connection bound, so put a firewall or proxy in front of an exposed port. Authentication
failures are counters and a rate-limited stderr line, never log rows; a denial of an admitted
peer is one rupture row. A2A tasks are capped at 8 queued per peer, 128 per Host and, per
exposed Spirit, half of its queue (16 of 32, derived); a `peer_queued` above 16 is refused at
boot. Peers together never take the other half of a Spirit's queue, so they never refuse the
operator door's own `ask`.

---

## 3. The daemon attach pattern

The posture binds to the `control_spirit` already named in your daemon TOML. That Spirit's manifest must declare the collective read grant, because the kernel mints `Scope::LoomRead` only for a Spirit whose manifest declared it:

```toml
# spirits/<control_spirit>/manifest.toml
[capabilities.required.loom]
read = true
```

The composition root admits that Spirit through the ordinary admission path at daemon start. Nothing seeds the policy table by hand.

Boot output tells you exactly which posture you got:

```
maos: cohort-a2a-daemon collective reads are ENTERPRISE-GOVERNED (Story 13.5a) —
      control spirit researcher pid 0, sso=true, pdp=true, at-rest-seal=true, siem=true
```

or, if no group is set:

```
maos: cohort-a2a-daemon collective reads are UNGOVERNED — set
      MAOS_SSO_*/MAOS_KMS_*/MAOS_SIEM_* (and MAOS_PDP_POLICY*) to attach the
      enterprise daemon posture (Story 13.5a)
```

**Read that line on every deploy.** It is the difference between governed and silently ungoverned.

---

## 4. Worked example — governing `researcher` under the collective daemon

`researcher` is an existing reference Spirit; its manifest already declares `loom.read`. No new crate, no scaffold, no `maos-spirit-cli` generation step is needed — the posture attaches to what you run today. (When you *do* need a fresh Spirit for other reasons, the real scaffold is `maos-spirit-derive`'s `#[spirit]` + `maos-spirit-sdk` / `spirit_test`, with `examples/example-spirit` and `cargo run -p xtask -- example-spirit-regen` as the living template — not ADR-008, which is the registry publish/discover protocol.)

`daemon.toml`:

```toml
manifest_path   = '/etc/maos/cohort-manifest.toml'
authority_keys  = ['<hex ed25519 authority pubkey>']
local_host      = 'host-a'
control_spirit  = 'researcher'
peers           = [ ... ]

[tcp]
listen_addr     = '0.0.0.0:8443'
own_cert_chain  = '/etc/maos/tls/host-a.chain.pem'
own_private_key = '/etc/maos/tls/host-a.key.pem'
peer_pins       = [ ... ]

[digest_summary]
frames    = 0
halts     = 0
conflicts = 0
```

Launch:

```sh
export MAOS_SSO_JWKS="$(cat /etc/maos/idp-jwks.json)"
export MAOS_SSO_ISSUERS='https://idp.example.com'
export MAOS_SSO_AUDIENCE='maos-cohort-daemon'
export MAOS_SSO_ASSERTION="$(cat /run/secrets/daemon-oidc-assertion)"

export MAOS_PDP_POLICY_FILE=/etc/maos/policy.cedar

export MAOS_KMS_MASTER_KEY="$(cat /run/secrets/org-master-key.hex)"

# Either a local file sink ...
export MAOS_SIEM_FILE=/var/log/maos/siem.ndjson
# ... or a syslog-over-TLS collector (one sink per Host; online-adapters build):
# export MAOS_SIEM_ENDPOINT=siem.example.com:6514
# export MAOS_SIEM_CA_FILE=/etc/maos/siem-ca.pem
# export MAOS_SIEM_CLIENT_CERT_FILE=/etc/maos/siem-client.pem   # optional mutual TLS
# export MAOS_SIEM_CLIENT_KEY="$(cat /run/secrets/siem-client-key.pem)"

export MAOS_COHORT_DAEMON_CONFIG=/etc/maos/daemon.toml
export MAOS_ONE_SHOT=cohort-a2a-daemon
maos
```

Verify a governed read afterwards:

```sh
# the provenance row for the principal that authorized the read
maosctl audit query --kind identity.asserted

# the sealed governed-collective-read record, correlated to the digest request_id
maosctl audit query --intent-contains cohort:digest-read-governed
```

---

## 5. Failure modes and what they mean

| Symptom | Cause | Action |
|---|---|---|
| Boot log says **UNGOVERNED** | no enterprise env group set, or `MAOS_COHORT_DAEMON_CONFIG` absent | set the groups; re-deploy |
| Boot fails: `control Spirit manifest ... is unreadable` | `control_spirit` has no `spirits/<id>/manifest.toml` under the process CWD | run `maos` from the workspace/install root, or fix `control_spirit` |
| Every collective read NACKs with `kernel capability mediation failed` | control Spirit does not declare `[capabilities.required.loom] read = true` | add the grant, re-admit |
| Every collective read NACKs with `enterprise SSO is configured but MAOS_SSO_ASSERTION is absent` | SSO group set without an assertion | supply `MAOS_SSO_ASSERTION` |
| Every mint is denied with `identity provider is unavailable` and SSO uses discovery | no key fetch has succeeded yet, or the cached keys are older than `MAOS_SSO_JWKS_TTL_SECS` (stale keys are never served), or the last answer named no usable key | check that the issuer and its `jwks_uri` are reachable over public https; the refresher retries every `MAOS_SSO_JWKS_MIN_REFRESH_SECS`, a fetch older than 30 s is abandoned (`sso_discovery_fetch_abandoned`) and replaced, and issuance resumes at the first successful refresh; an issuer that never answers at all leaves discovery down until it does (restart the Host if it stays stuck) |
| An assertion signed by a freshly rotated key is denied `identity key material unavailable` | the `kid` is unknown and the last refresh was less than `MAOS_SSO_JWKS_MIN_REFRESH_SECS` ago (refresh-limited) | retry after the minimum interval; the next unknown `kid` triggers exactly one refresh |
| The FIRST collective (digest) read after an identity-provider key rotation can NACK with `identity provider is unavailable` or `identity key material unavailable` (unless a refresh has already published the key); retries may keep NACKing for a while | a collective read is verified inside the cohort admission lock and never waits for key discovery: an unknown `kid`, or a key set past its TTL, is refused at once unless a refresh has already published the key. The refusal asks the refresher to run, but only if the limiter (`MAOS_SSO_JWKS_MIN_REFRESH_SECS`) is open: a new `kid` that arrives within the minimum refresh interval of the previous refresh is refused WITHOUT scheduling a refresh (the nudge is dropped, not queued). The first request after the limiter reopens starts the refresh and is itself refused; a later retry succeeds once that refresh has published. The sequence can end sooner: if an already-running refresh publishes the new key before the limiter reopens, a retry can succeed while the limiter is still closed, and if the idle refresh published it before the first request, the first request can succeed. Every retry is the peer's: the daemon does not retry. If the issuer reuses a `kid` with new key material, the cached key is found, the signature check fails and the refusal does not itself ask for a refresh: recovery is on the next successful publication, normally the half-TTL idle refresh (about half `MAOS_SSO_JWKS_TTL_SECS` plus the idle tick after the last refresh: a scheduling target gated by the limiter, not a completion bound). **Residual (item I, accepted by the operator 2026-11-26 as a documented limit):** the key a token was verified with is rechecked immediately before the mint, but a key withdrawn by a publication after that check and before the token is stored is not detected; that window is the duration of the mint (policy, context, quota shard, token store), with no fixed bound, and is small against the TTL-long revocation window (a withdrawn key verifies until the next successful refresh) | have the peer retry after the minimum refresh interval; no operator action. A caller who triggers a refresh just before a genuine rotation delays discovery of the new key by up to that interval. To avoid the reused-`kid` delay, rotate to a NEW `kid`. If every retry keeps failing, see the two rows above (the refresh itself is failing). The residual is accepted by the operator as a documented limit (2026-11-26; RELEASE-HOLDS 23-2.f, item I); closing it needs a kernel change |
| `maosctl ask --assertion-file` is refused with `sso_assertion_invalid` | the assertion is empty, oversized, outside the compact-JWT alphabet (refused at the route; no receipt row is written), or does not verify against this Host's SSO configuration (bad signature, expired, wrong issuer or audience), or the Host has no SSO configured; nothing was queued | fix or renew the assertion; omit the flag to use the Host's environment assertion |
| A collective read NACKs with `enterprise PDP denied capability issuance for loom.read` | the Cedar policy does not permit this read: the subject is the originating Spirit the sending Host attested (`Spirit::"collective:<host-len>:<host>:<incarnation-len>:<incarnation>:<spirit>"`), and `context.origin` / `context.operator` carry the origin and the verified operator (section 8) | fix the policy for that origin and operator, or accept the deny; a permit or forbid written for the control Spirit's PID does not match a collective read |
| A collective read NACKs with `collective read refused: delegation_<reason>` | the sending Host's attestation is absent (an unattested read is refused under this posture), addressed to another Host, for another operation or request, issued in the receiver's future, not yet valid, expired, or longer than 60 s (see section 8) | request the read through the sending Host's operator door; check both Hosts' clocks |
| Every collective read NACKs with `at-rest seal refused` | the KMS is unhealthy: with `MAOS_KMS_ENDPOINT`, the sidecar or its KMS is down, answered 5xx or something other than `maos.kms.v1`, or no probe succeeded in the last 30 s; with `MAOS_KMS_MASTER_KEY`, the key is unusable | repair the KMS or the sidecar; sealing resumes at the next successful probe (every 10 s). The daemon will not write plaintext under a sealed posture |
| Boot exits 78 with `kms_config_conflict`, `kms_config_incomplete`, `kms_master_key_invalid`, `kms_endpoint_refused` or `kms_endpoint_unsupported_build` | `MAOS_KMS_ENDPOINT` and `MAOS_KMS_MASTER_KEY` both set; a `MAOS_KMS_*` variable with neither; a master key that is not 64 hex characters or is all zero; an endpoint that is `http` to a non-loopback host, a private/link-local address without `MAOS_KMS_ALLOW_PRIVATE`, or carries userinfo/query/fragment; an endpoint host name that resolves to 17 or more distinct addresses (or whose lookup does not finish in 2 s); the endpoint in a build without `online-adapters` | fix the variables named in the message (no value is printed); an endpoint that is merely unreachable is not a boot refusal |
| `SIEM export not acknowledged (<code>) — N record(s) remain` | A refusal or other export error stopped the tick. After sink refusal, N is the exact retained backlog after the cursor, or unknown when a source could not be counted. Connect and TLS codes include `siem_sink_connect_failed`, `siem_sink_timeout`, `siem_sink_tls_refused`, `siem_sink_no_close_notify`, `siem_sink_drain_exhausted`, `siem_sink_io` and `outbound_*`. Local codes include `siem_source_unavailable` (missing, unreadable or changed source), `siem_cursor_io`, `siem_journal_failed`, `siem_client_key_pending`, `siem_sink_file_io` and `siem_sink_unconfigured`. | Repair the source, collector, route, credentials or local destination named by the code. A still-retained batch without a durable acknowledgement can be retried; one line is printed per distinct reason. |
| `siem_frame_too_large` | The next projected syslog message exceeds 1 MiB. It is not sent, truncated or skipped, and later rows cannot overtake it. | Inspect the retained audit log and resolve the oversized row using your retention policy. Increasing the collector's limit does not change MAOS's export limit. |
| Boot exits 78 with `siem_config_conflict`, `siem_endpoint_unsupported_build`, `siem_endpoint_refused`, `siem_ca_missing`, `siem_ca_invalid`, `siem_client_incomplete`, `siem_client_cert_invalid` or `siem_client_key_invalid` | Conflicting sinks, unsupported build, invalid endpoint/policy, absent or invalid CA, or missing or mismatched client credentials. Non-UTF-8 CA and client certificate paths are invalid. | Fix the named variable (no value is printed). A collector that is merely unreachable does not refuse boot. |

---

## 6. Known limitations (v2.2)

- **Network cursor and delivery.** On `MAOS_SIEM_ENDPOINT`, the database-scoped cursor records the insertion id, frame id and sink hash. It lives beside the audit database: `siem-cursor.json` for `transparency.sqlite`, `siem-cursor.json.<digest>` for other file names. An old fixed-name cursor is not adopted for a non-default database; plan for replay of retained rows. Restart resumes after a valid durable cursor. The at-least-once guarantee applies to retained, sendable rows and collectors that process a batch before replying to the TLS close. A crossed close can advance the cursor without application receipt or durable storage (D-23-4-16 A). Deduplicate replayed batches on CEF `externalId`. A rejected cursor can replay the retained log and leaves a `siem.cursor.reset` journal entry and `.corrupt-<ns>` file. When segment expiry removes unsent rows, export journals one `siem.gap` per transition before persisting the new position. A failed cursor directory sync blocks dispatch and recovery until it succeeds.
- **Network batch and live-WAL limits.** One batch holds at most 512 messages and 1 MiB of projected syslog bytes, inclusive of a singleton at 1 MiB (D-23-4-17 A); larger messages stop export without advancing beyond the last delivered row. The live network path takes no snapshot copy. It ends its WAL read transaction and rechecks the sealed generation after materializing the batch, before TLS dispatch. A same-process forget that completes before the linearized exporter handoff invalidates the batch, even after the generation check. A batch already handed off cannot be retracted from the remote collector; there is no cross-process forget/handoff guarantee, and TLS close proves neither application receipt nor durable storage. Other replacements after the last check can still race dispatch. A stalled collector holds no read mark or audit writer lock. Rotation retries a skipped truncate at later policy checks without waiting on a pinned reader; ordinary local I/O and journal writes can still contend.
- **Legacy file append.** `MAOS_SIEM_FILE` appends redacted snapshot lines in the unchanged format, without `externalId` or a durable cursor. Its process-local timestamp watermark can miss late rows and replay lines after a failed partial append or a restart. A non-UTF-8 path leaves the file sink configured-down; `siem_sink_file_io` reports a failed snapshot or append. There is no directory sync or rotation guarantee beyond plain append. See RELEASE-HOLDS 23-4.k and `later-siem-file-sink-durability`.
- **PDP subject granularity (Story 24.5).** A collective digest read requested through the operator door (`POST /v1/collective/digest-read`) is evaluated for the originating Spirit and verified operator its sending Host attests, on the one unchanged posture; the kernel mint and mediated `loom.read` stay with the local control Spirit, and no new posture flag exists. This holds only for that governed path. A read that carries no attestation is refused, a Spirit cannot request a read itself (the Spirit ABI is unchanged), no other enterprise traffic changed, and A2A configuration visibility is untouched. See section 8 for the policy contract and its limits.
- **The posture needs a bootable build, not a particular feature set.** It is available in the shipped default build and in the profile without `online-adapters` (`--no-default-features --features network,wasm-host`). The compile-shape build (`--no-default-features`, with or without `--features air-gap`) has no posture because it does not boot (`maos run` exits 2, `BuildShapeUnsupported`). `maos-secrets` is in every build; `maos-sso` and `maos-siem` are optional behind `network`; `maos-pdp` is non-optional. Static-key SSO, the local-key seal and the SIEM file sink need no route; see [AG-1](ag-1-air-gap-deployment.md), "Enterprise posture in the enclave".

## 8. Operator-requested collective digest reads — Story 24.5 candidate

An authenticated person asks the sending Host's operator door for one consented daily digest of a peer Host on behalf of one live Spirit: `POST /v1/collective/digest-read` with exactly `{"target": "<host id>", "spirit": "<spirit id>"}` (action `collective.digest_read`, target `peer:<host id>`, human-only: a shared bearer is refused even under an explicit permit). The sending Host, which the receiving Host has pinned, builds the attestation; no assertion or bearer is transmitted. The receiving Host verifies at its own clock, before any policy evaluation or mint, that the attestation names it as audience, the digest-read operation and daily scope, the same request id, the authenticated sender as issuer, and `issued_at <= now < expires_at` with at most 60 s between them. The deadline is clamped to the operator assertion's own expiry by the sender; hosts therefore need roughly synchronized clocks, and a read issued from the receiver's future is refused.

Policy (Cedar, loaded as `MAOS_PDP_POLICY*`):

- principal: `Spirit::"collective:<host-len>:<host>:<incarnation-len>:<incarnation>:<spirit>"`, where the incarnation is `<boot nonce hex>:<spirit pid>` of the sending Host; the same Spirit id or PID at another Host or boot is another subject;
- action `Action::"loom.read"`, resource `Resource::"spirit"`, unchanged;
- `context.origin` = `{issuer_host, spirit, incarnation}`; `context.operator` = `{issuer, subject}` plus any verified attribute the sending Host's operator admission allowlists. `issuer` and `subject` are reserved and cannot be supplied as attributes. Every value is a literal string; an absent attribute is absent, never defaulted, so `context has operator && context.operator has dept && ...` is how a rule requires one.

Example (S1 for Alice only):

```cedar
permit(principal == Spirit::"collective:6:host-b:21:00000000000000ab:7001:s1",
       action == Action::"loom.read", resource)
  when { context has operator && context.operator.subject == "alice"
         && context.operator.issuer == "https://idp.example.com" };
```

Migration: a policy written for the control Spirit's PID (including a PID-0 `forbid`) does not match a collective read; rewrite it for the collective subject before relying on it. Org-wide rules that name no subject still apply. The reconciler's attribute-free evaluations are unchanged.

Limits: the production door provisions no operator-attribute allowlist today, so the verified identity keys (`issuer`, `subject`) are the operator axis; attributes reach policy only where a root composes an allowlist. Delegation trusts the pinned sending Host for this one operation (D-24-5-01 A); a Spirit-originated request seam is not part of this story.

## 7. Peer certificate rotation — Story 23-7 candidate only

This procedure is for the rotation-enabled candidate, not the v1.1.0 release. Use the daemon's authenticated operator door. A held or missing floor cannot be repaired by approving a re-pin.

1. Provision the declared forward leaf and matching private key on the rotating host; sign and distribute the admissible cohort reissue. The keys alone do not authorize publication, and publication on that host does not advance another receiver's declaration. Check the signed and serving leaf on the host, and verify the receiving peers' windows and eventual committed promotions separately.
2. For a same-fingerprint restart, obtain the live sender's decimal boot nonce from its current boot's `cohort:daemon-started` audit row. In `maosctl a2a repin list` at the receiver, match its pending detection, pinned fingerprint and nonce. Approve with `maosctl a2a repin approve <peer> --boot-nonce <decimal>` at that receiver only. This does not change its pinned fingerprint. For a reverse path, inspect and consent at the other receiver independently. A Pull ACK admits work; verify the receiver's authenticated artifact receipt and durable state rather than treating the ACK as recovery.
3. A rotating latch or a leaf refused in TLS cannot be repaired by door consent or by waiting for grace. Preserve the pin file and fence; stop and provision the affected receiver with a floor-admissible signed manifest, matching peer declarations and pin anchors, and the verified live peer nonce. Use only the currently declared key material; never put a retired key back into service. Stage one host at a time and allow the last host's new nonce through the same receiver-side consent procedure. Quarantine an inconsistent or uncertain restore instead of bypassing trust checks.

For evidence, distinguish a fresh TLS handshake, each receiver's own evidence and its application traffic. The digest summarizes receiver-side refusals; absence of an individual event or a pending request is not proof of readiness. Flat listener refusals count only in the unattributed overflow; a named bucket means an authenticated established socket lost its pin binding. A refused reverse Push is logged and does not mark the peer's Pull health. No elapsed time, bounded compromise exposure or release/fleet recovery is guaranteed.

## A2A and the enterprise posture line

The `maos: online adapters compiled: ...; configured: ...` boot line lists
the adapters tracked by endpoint environment-variable presence, not every
online adapter. **It does not report A2A**, even when A2A is compiled or
configured. In particular, `configured: none` does not mean A2A is disabled.
The 2026-12-07 operator decision keeps it out: A2A is configured by the Host
file, not an environment variable, and adding it requires a separate predicate.
This leaves a visibility gap: the line alone cannot tell you A2A's state.
The counterargument is that a single boot line would make the gap harder to miss.
Inspect the file passed to `maos serve --config` and its `[host.a2a]` and
`[[host.a2a.outbound]]` tables (see §2 and [Host configuration](../adr/ADR-071-host-configuration-file.md)).
Outbound-only configuration opens no listener; the file describes configured
intent, not proof that a listener is running. Check boot errors and the
Host's listening sockets separately for runtime evidence.
Re-open the decision if a later epic adds a Host-file adapter predicate: distinguish
listener from outbound configuration and do not present either as runtime health.
