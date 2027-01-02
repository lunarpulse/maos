---
title: Run MAOS
sidebar_position: 2
description: Stand up and operate the MAOS kernel.
---

# Run MAOS

For operators standing up and running the MAOS kernel.

## Build the kernel

```bash
cargo build -p maos-bin --release
```

## Start the daemon

```bash
./target/release/maos init    # first-time setup (creates $MAOS_HOME)
./target/release/maos run     # start the kernel daemon
```

`maos init` is also the one writer of the operator door's `control.json`:
it records the loopback endpoint and bearer token the mutating verbs
authenticate with. Rotation is `rm $MAOS_HOME/control.json && maos init`.

### Crypto provider

`maos init --crypto-provider ring` records `[crypto] provider = "ring"` in
`$MAOS_HOME/config.toml`. A fresh init defaults to `ring`; an older home without
the section also defaults to `ring`. Re-running init with the flag changes only
the crypto selection, effective on the next boot. Unknown or malformed
selections refuse boot with exit 78 and list the providers available in that
build. Each boot journals `crypto.provider.selected` with the provider, version
and whether the selection came from config or the default. Inspect it with
`maosctl audit query --frame-kind TelemetryEvent --intent-contains crypto.provider`.
Trust only rows whose origin is `Kernel` and pid is `0`; a Spirit can emit the
same intent and its rows are not evidence of the selected provider.

v1.0 ships `ring` only: this is a pluggability seam, not FIPS validation. A
FIPS 140-3 validated module is planned for v1.5. Daemon boot re-verifies
installed publisher signatures and ComplianceClaims using the selected
provider. `maosctl spirit install` and `maosctl import` remain ring-direct
install-time pre-checks. An explicit `maos run <installed-manifest>` likewise
uses ring-direct publisher verification and does not evaluate the ComplianceClaim;
it is not covered by the daemon boot re-verification guarantee. Vetting, yank
and registry publish checks also remain ring-direct. Audit-artifact signatures,
publisher tooling and rustls TLS are outside this provider boundary.
Kernel-internal T3 admission verifies the image lock through the selected provider
instance as well (20-13 L2); the kernel constructs no provider of its own.


### The evaluator shell

```bash
./target/release/maos shell
```

The shell loads the reference Spirit (`hello-spirit`) into the scheduler
under a real pid, then renders a REPL. Directives are typed as
`@hello-spirit <message>`; `Ctrl-D` exits. A deliberately ambiguous
directive — for example `@hello-spirit refactor src/main.rs to be more
idiomatic` — halts the Spirit on `task.acceptance_criterion.ambiguous`:

```
[HALT task.acceptance_criterion.ambiguous] 'more idiomatic' is undefined; …
halt 01M2GJ3GJMJRBB7PWQXPKWJT3K — type a clarification, or:
  maosctl halt resolve 01M2GJ3GJMJRBB7PWQXPKWJT3K --spirit hello-spirit \
    --kind provided-context --text "…"
```

Resolve it on **either surface** — type the clarification directly into the
REPL, or from a second terminal:

```bash
maosctl halt list --spirit hello-spirit          # shows the halt_id
maosctl halt resolve <halt_id> --spirit hello-spirit \
  --kind provided-context --text "idiomatic = clippy-clean, no unwrap"
```

Both surfaces share one mechanism (the operator door): the REPL renders the
resolution the moment the registry flips, and the Spirit **proceeds with
your clarification**. `maos audit query --spirit hello-spirit` then shows
the halt row and the `operator.halt-resolve` completion row — including
whether it completed.

### Inference mode (ADR-064)

The kernel's inference can run from a cassette (hermetic), record into one,
or call a live provider:

```bash
MAOS_INFERENCE_MODE=replay MAOS_REPLAY_CASSETTE=<cassette.json> maos shell
MAOS_INFERENCE_MODE=record MAOS_REPLAY_CASSETTE=<out.json> maos shell
MAOS_INFERENCE_MODE=live    maos shell
```

### Provider keys (today)

Live inference resolves `MAOS_ANTHROPIC_API_KEY`, `MAOS_OPENAI_API_KEY`,
`MAOS_GEMINI_API_KEY` and `MAOS_KIMI_API_KEY` through the OS keyring by default.
If the bounded keyring attempt is unavailable
or the named entry is absent, MAOS falls back to the composition-root-captured
environment value and records a `secret.source.fallback` audit event without key
material. Set `MAOS_SECRETS_BACKEND=env` for headless CI, or
`MAOS_SECRETS_BACKEND=encrypted-file` with `MAOS_KMS_MASTER_KEY` (or, for a KMS or
HSM you run, `MAOS_KMS_ENDPOINT` pointing at a `maos.kms.v1` sidecar and the
optional `MAOS_KMS_BEARER`; Story 23-8) for the sealed
file vault. A sidecar on a private or loopback address, including plain `http` to
a literal loopback address, needs `kms=<scheme>://<host>:<port>` in `outbound_private`
or `MAOS_KMS_ALLOW_PRIVATE=1`. A refused endpoint stops the boot with `kms_endpoint_refused`, which names the
endpoint (scheme, host and port only, never userinfo, path or query) and the `outbound_private` element that would admit it. Keys are resolved when providers are constructed; just-in-time
materialization and bounded in-memory lifetime remain open.

When the keyring is healthy and the named entry is absent, MAOS promotes the
captured environment credential into the keyring at boot, and later boots
resolve from the keyring; the promotion is journaled without key material. A
later `maos purge` removes keyring entries under MAOS's namespace, including
entries created by this promotion.

The keyring is safer for secrets at rest and keeps them out of process
environment listings. It does not protect a key from another process running as
your user on the same host.

The keyring names for the new keys are `gemini-api-key` and `kimi-api-key`.
Provider construction refuses non-visible-ASCII credential bytes (only 0x21–0x7E
is accepted), names the key but never its value, and refuses boot with exit 78.
Gemini sends its key only in `x-goog-api-key`, never a URL; Kimi uses Bearer auth
through the reusable OpenAI-compatible driver at `https://api.moonshot.ai`.

`MAOS_DEFAULT_PROVIDER=anthropic|openai|gemini|kimi|ollama` selects the router
default; empty is unset. An unregistered id refuses boot and names the registered
ids, rather than silently selecting another provider. Existing registration order
is preserved, with Gemini and Kimi between OpenAI and Ollama, only with their keys.
Explicit replay registers all five ids without credentials or network traffic.

### OpenTelemetry traces

Set `MAOS_OTLP_ENDPOINT` to a trusted OTLP collector base URL to enable traces.
Use HTTPS, or HTTP on a literal loopback IP that is declared
(`outbound_private = ["otlp=http://127.0.0.1:4318"]`, or `MAOS_OUTBOUND_PRIVATE`) or
admitted by `MAOS_OTLP_ALLOW_PRIVATE=1`. Set `MAOS_OTLP_ALLOW_PRIVATE=1` (or declare the
exact endpoint) only for a private collector. Supply optional `MAOS_OTLP_BEARER` through the
SecretStore (`otlp-bearer`). A refused endpoint stops the boot with `otlp_endpoint_refused`, which names the
endpoint (scheme, host and port only, never userinfo, path or query) and the `outbound_private` element that would
admit it. Unset the endpoint to disable all OTLP export;
standard `OTEL_*` variables are not read.

### Per-Spirit provider selection and endpoint pins

A Spirit can select a registered provider it declares in `provider.complete`:

```toml
[providers.primary]
id = "ollama"
endpoint_url = "http://127.0.0.1:11434"
# provider_endpoint_pin = "<64 hex characters: SHA-256 of the exact base URL>"
```

`primary.id` binds both token issuance and inference routing. `endpoint_url` is an
equality assertion against the boot configuration, not reconfiguration; `model_id`,
when present, must name a model the root admits for that provider (below). Non-empty
`fallback` is refused as `fallback_unsupported`: the primary token cannot authorise
another provider.

Endpoint pinning is **opt-in**: declaring `[providers]` selects/asserts configuration,
but only an explicit `provider_endpoint_pin` field enables the SHA-256 check.
Manifests without `[providers]`, or with a primary id but no pin, are not
endpoint-pinned. Deployment policy must require pins where endpoint locking is
mandatory. Model ids on the Gemini wire must use only ASCII letters, digits, `.`,
`_`, `:`, or `-`.

Gemini and OpenAI-compatible responses must include valid, nonnegative `u32`
input/output usage counts; absent or overflowing accounting data is refused
rather than reported as zero. Gemini also requires a nonempty finish reason;
an explicit blocked candidate may have no generated content and keeps its vendor
stop reason. Vendor stop labels are capped at 64 UTF-8 bytes; provider error text
is limited to a 512-byte source prefix with control characters removed.

Compute a pin with `printf %s 'http://127.0.0.1:11434' | sha256sum` and use the
digest as `provider_endpoint_pin`. Admission checks SHA-256 of the **exact configured
base-URL bytes**, without normalising scheme, case, port, path or trailing slash.
The Ollama default is `http://127.0.0.1:11434` (it was `http://localhost:11434`: a name over plain `http` is
never admitted). It is reached only when declared (`outbound_private = ["provider=http://127.0.0.1:11434"]`, or
`MAOS_OUTBOUND_PRIVATE`); undeclared, Ollama is not registered and the boot logs `provider_endpoint_undeclared`.
A pin computed from the old default no longer matches: recompute it.
`MAOS_OLLAMA_URL` is captured once at boot; a different URL refuses admission with
`endpoint_pin_mismatch`, before token issuance. Pins have the same meaning in
keyless replay as live mode. This locks configuration, **not network identity**:
DNS/TLS authentication remains the transport's responsibility.

The Gemini default is `gemini-3.5-flash-lite`; Kimi is `kimi-k3.1-pro` (D-20-4-12 B).
K2 ids are vendor-deprecated and refused by `check-model-currency`. Kimi's successor
requires a successful $1 top-up and has account-tier limits; see the
[vendor limits](https://platform.kimi.ai/docs/pricing/limits).

**20-4 landing boundary:** The Gemini/Kimi shell cassettes are explicitly `seed`;
they prove selection and routing (`infer:gemini->replay:…`, `infer:kimi->replay:…`),
not a vendor wire exchange. Fixture tests prove the wire shape. L2 (2026-11-11)
widened the kernel's rate-limit id set to `gemini` and `kimi`, so live, record and
deterministic calls pass the limiter; any other id still fails closed as
`Unconfigured`. No vendor round trip is claimed until the operator records one
(`ops-live-gemini-leg`, paid keys). The kernel IO adapter no longer echoes a
rejected request header (a credential) and keeps a non-2xx status when the
body exceeds 10 MiB.

### Manifest model pins

A `provider.complete` entry of the form `<provider>.<model>` is a **model pin**: the
model the Spirit is served by on that provider. A manifest pin takes precedence
over the default in the reviewed `xtask/model-profiles.toml`. The Researcher's
`anthropic.claude-sonnet-5-5` reaches the wire as `claude-sonnet-5-5` even though the
Anthropic profile defaults to `claude-haiku-5-5`. A bare `<provider>` entry is
provider-only and uses the profile default. Without a pin or a default, the
provider is unconfigured. The bound provider is
the Spirit's first declared provider the root has registered (or `[providers].primary`,
whose `model_id`, when set, is the pin); the model is that provider's pin.

The root admits, per provider, its configured default plus every id
`xtask/model-currency.toml` lists as `allowed`, so a Haiku workflow default, a Sonnet
pinned Spirit and the Sonnet eval judge coexist on one configured provider. A pin
outside that set is refused as `model_not_admitted` on every path that admits or stages
a manifest (`maos run`, `maosctl load`, the shell and one-shot hello, and every
hot- or cold-swap successor; a refused hot swap leaves the predecessor serving) and, if it
reaches a driver anyway, before any transport call. The Gemini exception is deliberate (20-4
review F1: the model id is a URL path segment): its admitted set is only its
configured model, so a Gemini pin must equal that model.

### MCP server bearers

Each live MCP server (`MAOS_MCP_<SERVER>_URI` for calendar, slack, linear,
figma, web, arxiv, github and citation-graph) takes its bearer from the same
secret store, under `MAOS_MCP_<SERVER>_BEARER` (keyring entry
`mcp-<server>-bearer`). The bearer is sent only as `Authorization: Bearer` to
that server; with none stored, no `Authorization` header is sent. The client
speaks MCP 2026-07-28 first and falls back to the `initialize` handshake and
`Mcp-Session-Id` of a 2025-11-25 server. `maos purge` removes the bearer entries
with the provider keys.

**Every MCP server, Researcher and Butler alike (breaking change).** Every call to these
servers goes out under a strict outbound policy: `https` to a public address. A private or
loopback address, and plain `http` to a literal loopback address, needs the exact endpoint in
`outbound_private` (`mcp=http://127.0.0.1:8123`, `MAOS_OUTBOUND_PRIVATE`) or
`MAOS_MCP_<S>_ALLOW_PRIVATE` set to `true` or `1` (distinct from the OAuth setting below; it does
not switch OAuth on). The Researcher's servers (`web`, `arxiv`, `github`, `citation-graph`) were
not policed before this change and are now. Plain `http` to anything but a literal
loopback address, link-local and reserved ranges are always refused. A refused
`MAOS_MCP_<S>_URI` (or an invalid `MAOS_MCP_<S>_ALLOW_PRIVATE`) fails the boot with a typed code
(`mcp_static_uri_refused`, `mcp_static_allow_private_invalid`) naming the setting, never a value.

### MCP server OAuth (client-credentials)

A live MCP server behind an enterprise authorization server takes short-lived tokens
instead of a pasted bearer (MCP authorization 2026-07-28, extension
`io.modelcontextprotocol/oauth-client-credentials`; no browser, no person). Register MAOS once
as a client at the authorization server, then set four names per server (`<S>` is `CALENDAR`,
`SLACK`, `LINEAR`, `FIGMA`, `WEB`, `ARXIV`, `GITHUB` or `CITATION_GRAPH`):

| Variable | Meaning |
|---|---|
| `MAOS_MCP_<S>_OAUTH_ISSUER` | the pinned issuer; its presence switches OAuth on for that server |
| `MAOS_MCP_<S>_OAUTH_CLIENT_ID` | the registered client id |
| `MAOS_MCP_<S>_OAUTH_CLIENT_SECRET` | the client secret, read through the secret store (keyring entry `mcp-<server>-oauth-client-secret`) |
| `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE` | `true` or `1` lets this server's OAuth endpoints resolve to private or loopback addresses (default: refused) |

On a 401 the client reads the server's protected-resource metadata, checks that it names the
pinned issuer, reads the issuer's metadata, requests a token for exactly that server (RFC 8707
`resource`, `client_secret_basic`) and retries the call once; the token lives in memory only and
is renewed shortly before it expires. A server with both `MAOS_MCP_<S>_BEARER` and
`MAOS_MCP_<S>_OAUTH_ISSUER`, or with an incomplete or invalid OAuth setting, is left
unconfigured for the run with a typed warning (`oauth_bearer_conflict`,
`oauth_config_incomplete`, `oauth_config_invalid`, `oauth_secret_unavailable`; never a value),
and a build without `online-adapters` refuses it as `oauth_unsupported_build`. A failed call
carries a code only (`oauth_token_unavailable`, `oauth_token_rejected`,
`oauth_insufficient_scope`, `oauth_issuer_mismatch`, and the others of `maos_mcp::oauth`); no
URL, token, secret or response body is in it. Every OAuth request is policed (class `mcp`): https only
(plain http only when the MCP URI and the issuer are both literal loopback addresses and the
server's `_OAUTH_ALLOW_PRIVATE` flag or an `mcp=` declaration admits them), no
redirect is followed, and the connection goes only to the addresses the policy vetted.
`https` trusts the bundled root set only, so an authorization server behind a private CA fails.

Set `MAOS_MCP_<S>_URI` as well, register the client for that exact resource and
provision its secret through the selected secret store. Rotate the long-lived
client secret at the authorization server if compromised; compromise need not be
detected by MAOS. `maos purge` removes the OAuth client-secret entries along
with the static bearer entries. Tokens are opaque to MAOS: the authorization
server and MCP server, not the client, enforce audience binding.

Only the pre-registered client-credentials grant with `client_secret_basic` is
supported. There is no browser authorization-code or device flow, Client ID
Metadata Documents, Dynamic Client Registration or `private_key_jwt`. Scope
comes from the challenge, then protected-resource metadata; there is no scope
environment setting. The eight servers above are the complete set; stdio MCP
servers use environment credentials instead. A 403 with an explicit Bearer
`insufficient_scope` challenge is a refusal, not a request for a broader token.

OAuth discovery and token exchanges use a 2 s default connect and socket I/O
timeout and an absolute 2 s GET or 5 s POST deadline. DNS lookup has its own
2 s deadline. These do not bound the MCP resource POST or the whole tool
invocation. One acquisition attempts at most two protected-resource metadata
GETs, three authorization-server metadata GETs and
one token POST; one acquisition is in flight per server, with a 10 s waiter
deadline. One 401 retry is allowed per tool call. A token with `expires_in`
renews at `expires_in - min(60 s, expires_in/10)`; without it, the token is
used until a 401.

OAuth responses are capped at 64 KiB; challenges at 4 KiB, eight challenges
and 32 parameters; tokens at 16 KiB of visible ASCII; and scope at 1 KiB
without `"` or `\`. Protected-resource metadata is limited to 16 issuers and
64 scopes. Userinfo and fragments are refused in OAuth-supplied URLs; this is
not a general shared outbound-policy guarantee. See `RELEASE-HOLDS.md` rows
23-1.a–e for claim boundaries, including the open Butler scheduling proof and
the historical HTTPS and platform evidence limits.

### Enterprise identity (SSO) key sources

The SSO key source and its tuning are set with these variables
(`docs/runbooks/ent-1-enterprise-daemon-posture.md` has the full table and every typed reason):

| Variable | Required | Meaning |
|---|---|---|
| `MAOS_SSO_JWKS` | yes, unless `MAOS_SSO_DISCOVERY_ISSUER` | a static JWKS document: the air-gap key source |
| `MAOS_SSO_DISCOVERY_ISSUER` | no (`online-adapters` build) | an https OIDC issuer whose rotating keys the Host follows instead of `MAOS_SSO_JWKS`; setting both leaves SSO configured-down |
| `MAOS_SSO_JWKS_TTL_SECS` | no, default 3600 (1 to 604800) | how long a discovered key set is trusted; past it assertions fail closed |
| `MAOS_SSO_JWKS_MIN_REFRESH_SECS` | no, default 30, at most the TTL | minimum time between two refreshes |
| `MAOS_SSO_ISSUERS` | yes | trusted `iss` values; with discovery it must hold exactly the discovery issuer |
| `MAOS_SSO_AUDIENCE` | yes | expected `aud` |
| `MAOS_SSO_ALGS` | no, default `RS256,ES256` | allowed algorithms |
| `MAOS_SSO_ASSERTION` | yes | the assertion the daemon presents at issuance; a task that carries its own (`maosctl ask --assertion-file`) overrides it for its turn |

Setting both key sources leaves SSO configured-down, which denies issuance and never
falls open. A key is revoked only by a successful refresh whose published set omits it:
a fetch can obtain a set that contains the key, the issuer can then withdraw it, and that
in-flight fetch still completes and renews the key's TTL. A withdrawn key therefore
verifies until the first successful refresh that returns a set without it, and never past
the TTL counted from the completion of the last successful fetch whose set contained it
(at most 7 days at the maximum TTL, in monotonic time, plus any time the host is
suspended). Half the TTL plus the idle tick is a scheduling target, not a completion
bound: it needs a refresh to start and succeed and a minimum refresh of at most half the
TTL, and when the minimum refresh equals the TTL the idle-only path can expire the keys
(fail closed) before the next fetch completes. Anyone who can block the fetch (without
breaking TLS) can keep a withdrawn key valid for the full TTL. A key set that is
malformed (as opposed to validly empty) keeps the old keys. A fetch that does not answer
within 30 s is abandoned; an issuer that never answers at all leaves discovery down until
it does. A cohort digest read is verified inside the cohort lock without ever waiting for
the identity provider, so the first digest request after an IdP key rotation can be refused
(unless a refresh has already published the key).
A retry usually recovers only after the refresh limiter has reopened (a new key id that
arrives within the minimum refresh interval of the previous refresh is refused without
scheduling a refresh) and a refresh has started and published, so repeated refusals are
possible, and every retry is made by the caller; the daemon does not retry. The sequence
can end sooner: if an already-running refresh publishes the new key before the limiter
reopens, a retry can succeed while the limiter is still closed, and if the idle refresh
published it before the first request, the first request can succeed. If the issuer reuses
a key id with new key material, the refusal does not itself ask for a refresh: recovery is
on the next successful publication, normally the half-TTL idle refresh (about half
`MAOS_SSO_JWKS_TTL_SECS` plus the idle tick, a scheduling target gated by the limiter, not
a completion bound). A token's key is rechecked just before it is minted; a key withdrawn
by a publication after that check and before the token is stored (the duration of the
mint, with no fixed bound) is not detected, which is small against the TTL-long
revocation window above; this residual is accepted by the operator (2026-11-26) as a documented limit (item I). A `MAOS_SSO_*`
variable that is not valid UTF-8 leaves SSO configured-down
(`sso_env_not_unicode: <NAME>`). The principal is asserted, not authenticated, at the
door. See the [enterprise daemon runbook](../runbooks/ent-1-enterprise-daemon-posture.md)
for every variable and typed reason.

### Remove MAOS state

`maos purge` is a dry run unless `--yes` is present. It names each MAOS-owned
root and credential before removal, leaves operator-authored signing and
configuration files intact, refuses while a live daemon or offline durable
operation holds a store, and writes a JSON receipt outside the deleted roots.
After purging data, let the installer remove its binaries: `dpkg -r maos`,
`rpm -e maos`, `pacman -R maos`, `brew uninstall maos`, or
`cargo uninstall maos-bin maos-cli maos-spirit-cli maos-registry`.
See [install and remove MAOS](./install.md); purge never deletes package-owned binaries.

On Linux, confirmed purge first removes this home's T3 containers: both MAOS
identity labels, their matching name, and a `/workspace` mount under this
home's workspace roots must agree. Other-home or unattributable labelled
containers are only reported with a removal command; label-less containers
are ignored. Empty dead-creator `maos.slice/spirit-*` leaves are removed, never
populated or live-creator leaves and never by killing. Private T3 custody
requires a valid CID captured before removal and freshly confirmed absent,
with the same private, owned directory identity rechecked. Podman may delete
its cidfile during removal; a CID missing at inventory never authorizes cleanup.
Empty process roots additionally require a positively absent creator PID.
Live/anonymous process roots, shared state
parents and `maos.slice` are retained; unknown/live spawn custody is retained.
Dry-run spawn-custody lines are conditional on CID absence. Enumeration uses
read-only `ps`/`inspect`, with bounded `container exists` only after failed
inspect: confirmed absence skips a vanished candidate; present/unknown stays
fatal with inspect status/stderr. Receipts add
`podman://<CID>`, `cgroup://<path>` and custody-directory rows, without changing
the schema: `left (<residue>)` can coexist with status `complete`, as with
Worker workspace residue. Read every row. User-namespace mappings and podman
storage/configuration are never edited.

Matching metadata is not unforgeable proof: another container creator under the
same rootless UID can forge the labels, name and mount. Same-UID runtime control
is not a privilege boundary. Bare `podman` is resolved on trusted operator PATH.
Surviving MAOS-written receipt rows produce `complete with residue: N left` in
the existing `next_step` string and final CLI line, with exit 1; receipt status
vocabulary and schema remain unchanged. HOME must be set and absolute; HOME or
ancestor purge roots and `..` paths are refused. Legacy ancestors are checked
without following symlinks; purge never uses the shared HOME-unset `/tmp` fallback.

`maos purge --keep-log --yes` checkpoints and keeps the Transparency Log. This
also keeps shared-memory rows and the principal namespace index when they share
that database, including capability-token rows and legacy `shell.turn` text.
The dry run reports those retained categories with counts before deletion.
When tenant mode is active the whole `teams/` subtree is retained — not only
the resolved team's log — and the dry run and receipt name every sibling team
log with its row counts. This retention is an operator-chosen, documented
exception to FR2's clean-uninstall guarantee; deletion is the default.

## Serve a standing Host

`maos serve --config <host.toml>` starts a Host from one file. The file declares the Host's settings and the
standing cast; every boot brings the same cast back, because the file names it. `maos run <manifest>` is
unchanged and reads no Host file.

```toml
[host]
home = "/srv/maos"                 # MAOS_HOME (absolute)
door_bind = "127.0.0.1:7600"       # MAOS_OPERATOR_HTTP_BIND (loopback only)
region = "eu-west"                 # MAOS_REGION_HOME
crypto_provider = "ring"           # MAOS_CRYPTO_PROVIDER
inference_mode = "replay"          # MAOS_INFERENCE_MODE: live, record or replay
audit_rotate_bytes = 268435456     # MAOS_AUDIT_ROTATE_BYTES (default 256 MiB)
audit_rotate_days = 30             # MAOS_AUDIT_ROTATE_DAYS (default 30)
# audit_keep_days = 365            # MAOS_AUDIT_KEEP_DAYS (default unset keeps every segment; at least 184)
# audit_accept_algorithms = ["Ed25519"]  # MAOS_AUDIT_ACCEPT_ALGORITHMS (default Ed25519)
# audit_required_signatures = 1    # MAOS_AUDIT_REQUIRED_SIGNATURES (default 1; 1 to 16)
# audit_scrub_truncate_wait_secs = 30   # MAOS_AUDIT_SCRUB_TRUNCATE_WAIT_SECS (default 30; 1 to 3600)
# audit_checkpoint_interval_secs = 60   # MAOS_AUDIT_CHECKPOINT_INTERVAL_SECS (default 60; 10 to 86400, or "none")
# audit_witnesses = ["w.example/w1 w.example/w1+<id>+<key> https://w.example/log"]  # MAOS_AUDIT_WITNESSES
# audit_witness_interval_secs = 300     # MAOS_AUDIT_WITNESS_INTERVAL_SECS (default 300; 10 to 86400)
# audit_witness_timeout_secs = 15       # MAOS_AUDIT_WITNESS_TIMEOUT_SECS (default 15; 1 to 120)
# audit_witness_export_wait_secs = 20   # MAOS_AUDIT_WITNESS_EXPORT_WAIT_SECS (default 20; 0 to 120)
# budget_policy_file = "/etc/maos/budget.json"          # MAOS_BUDGET_POLICY_FILE
# budget_refusal = "refuse"                             # MAOS_BUDGET_REFUSAL: warn (absent) or refuse
# publisher_pins_file = "/etc/maos/publisher-pins.json" # MAOS_PUBLISHER_PINS_FILE
# outbound_private = ["provider=http://127.0.0.1:11434", "mcp=https://mcp.corp.example:8443"]  # MAOS_OUTBOUND_PRIVATE
# Raw streams declare in their own scheme: "siem=tls://10.0.0.5:6514", "cohort=tls://10.0.1.7:9443",
# "postgres=tcp://10.0.2.9:5432", "worker_egress=http://127.0.0.1:8080" (or https://host:port)
# sso_issuers = ["https://idp.example"]                 # MAOS_SSO_ISSUERS (a list)
# sso_audience = "maos-door"                            # MAOS_SSO_AUDIENCE
# sso_jwks_file = "jwks.json"                           # its JSON becomes MAOS_SSO_JWKS
# sso_discovery_issuer = "https://idp.example"          # MAOS_SSO_DISCOVERY_ISSUER (instead of sso_jwks_file)

[[host.spirits]]
manifest = "spirits/butler/manifest.toml"   # relative to this file; `path` is an alias

[[host.spirits]]
installed = "researcher"                    # a registry-installed Spirit
```

| Key | Environment name | Rule |
|---|---|---|
| `home` | `MAOS_HOME` | Absolute path. |
| `door_bind` | `MAOS_OPERATOR_HTTP_BIND` | Loopback socket address; the door still needs `MAOS_OPERATOR_BEARER_TOKEN` (both or neither). |
| `region` | `MAOS_REGION_HOME` | An `ascii-v1` region tag. |
| `crypto_provider` | `MAOS_CRYPTO_PROVIDER` | Must equal the provider recorded in `<home>/config.toml` (default `ring`). |
| `inference_mode` | `MAOS_INFERENCE_MODE` | `live`, `record` or `replay`. |
| `audit_rotate_bytes` | `MAOS_AUDIT_ROTATE_BYTES` | Positive whole number of bytes; default 268435456 (256 MiB). When the live Transparency Log holds this many bytes, its oldest rows are sealed into a signed segment. |
| `audit_rotate_days` | `MAOS_AUDIT_ROTATE_DAYS` | Positive whole number of days; default 30. Live rows older than this are sealed into a signed segment. |
| `audit_keep_days` | `MAOS_AUDIT_KEEP_DAYS` | Positive whole number of days, **at least 184**, the retention floor (a lower value, in the file or in `MAOS_AUDIT_KEEP_DAYS`, refuses the boot with `host_config_setting`, exit 78; `maos preflight --config <host.toml> --upgrade` lists it as a failure with its fix before you switch binaries). Default unset: MAOS deletes no audit record, and `maosctl audit status` reads `unbounded_unset`. |
| `audit_accept_algorithms` | `MAOS_AUDIT_ACCEPT_ALGORITHMS` | A TOML array of signature algorithms the Host accepts when it verifies a checkpoint head; joined with `,` into the name. Only `Ed25519` is implemented; an unknown name, an empty array or a repeated name refuses the boot with `host_config_setting`. Absent: `Ed25519`. |
| `audit_required_signatures` | `MAOS_AUDIT_REQUIRED_SIGNATURES` | Whole number: how many valid signatures from distinct pinned keys a head needs. The Host signs with one checkpoint key, so `1` is the only value it can meet: any other value (above 16, or 2 to 16) refuses the boot with `host_config_setting`. An empty variable is refused, never read as unset. Absent: `1`. `maosctl` reads the policy from its own environment (`MAOS_AUDIT_ACCEPT_ALGORITHMS`, `MAOS_AUDIT_REQUIRED_SIGNATURES`), not from the Host file, so export them to `maosctl` when the Host file sets them. `maosctl audit trust-file` writes the same policy into the trust file it produces. |
| `audit_scrub_truncate_wait_secs` | `MAOS_AUDIT_SCRUB_TRUNCATE_WAIT_SECS` | Whole seconds, 1 to 3600 (anything else refuses the boot with `host_config_setting`): how long scrub completion waits for the log's WAL truncate. A reader that still blocks it does not keep the erasure open: the erasure completes with status `scrub_wal_pending` and the truncate is retried at every policy tick. Absent: `30`. |
| `audit_checkpoint_interval_secs` | `MAOS_AUDIT_CHECKPOINT_INTERVAL_SECS` | Whole seconds, 10 to 86400, or `none` (anything else refuses the boot with `host_config_setting`): how often `maos serve` signs a head over the log. Absent: `60`. `none` activates no evidence store and runs no cycle (the Host behaves as before the evidence core). The first start with a value other than `none` activates the evidence store: see "Signed heads over the log" below. `maos run` never activates it. |
| `audit_witnesses` | `MAOS_AUDIT_WITNESSES` | A TOML array of `<witness name> <vkey> [<vkey>...] <submission url>` entries (the variable joins them with `,`): outside witnesses that cosign the signed heads. A vkey is a signed-note verifier key of type 0x04 (Ed25519) or 0x06 (ML-DSA-44) under the witness's name. Absent class `closed`: no witness, no worker, no network. Refused at boot: a key that is the Host's own, a name equal to the origin, two entries with one name or key. See "Outside witnesses" below. |
| `audit_witness_interval_secs` | `MAOS_AUDIT_WITNESS_INTERVAL_SECS` | Whole seconds, 10 to 86400: at most one request to a witness per interval. Absent: `300`. |
| `audit_witness_timeout_secs` | `MAOS_AUDIT_WITNESS_TIMEOUT_SECS` | Whole seconds, 1 to 120: what one request may take. Absent: `15`. |
| `audit_witness_export_wait_secs` | `MAOS_AUDIT_WITNESS_EXPORT_WAIT_SECS` | Whole seconds, 0 to 120: how long an evidence export waits for the witnesses to cosign its head; `0` does not wait. Absent: `20`. |
| `budget_policy_file` | `MAOS_BUDGET_POLICY_FILE` | Path of the budget policy JSON (relative to this file). Absent: no policy, so no Spirit has a budget entry. An empty path refuses the boot. The file is still read through the protected installer-file reader: owned by root (the invoking user in a debug build), no symlink, not group- or world-writable, at most 256 KiB. |
| `budget_refusal` | `MAOS_BUDGET_REFUSAL` | `warn` or `refuse`; absent class `warn` in v1.2.0 (the one key that is not `closed` or `default`). Under `warn` a Spirit or CLI Worker with no entry in the budget policy starts, with one `budget.<subject>:unbudgeted` log row and one stderr line, and its router calls are forwarded unmetered. Under `refuse` it is refused `budget_absent` at start (before a pid exists, or before a Worker is bound) and at a router attempt. The release after v1.2.0 refuses by default. A Worker is budgeted by its `[cli_wrapper] class_name`; a schema-1 Worker has none and is unbudgeted. `refuse` needs `budget_policy_file`; an invalid or empty value refuses the boot (`host_config_setting`, exit 78). A zero `limit_micro_usd` is a budget: every router attempt of that Spirit is refused `budget_zero`. |
| `publisher_pins_file` | `MAOS_PUBLISHER_PINS_FILE` | Path of the publisher pins file (relative to this file); absent class `closed`. An installed Spirit boots only when this root-owned file anchors its publisher key. Absent, or with no entry for the Spirit's name: that Spirit is refused `installed_publisher_unanchored` (under `maos serve` the Host is refused `host_config_installed_refused`, exit 78). A key outside the entry's list: `installed_publisher_mismatch`. A file that is not protected (owned by root, the invoking user in a debug build; no symlink; not group- or world-writable; at most 256 KiB) refuses the boot `publisher_pins_unprotected`; a file that is missing, unreadable or invalid refuses it `publisher_pins_invalid` (under `maos serve`: `host_config_setting`, exit 78). An empty path refuses the boot. The registry-root ledger `installed-pins.json` is not read at boot. See "Anchor an installed Spirit's publisher" below. |
| `outbound_private` | `MAOS_OUTBOUND_PRIVATE` | A TOML array of `<class>=<scheme>://<host>:<port>` endpoints that may answer a private or loopback address; joined with `,` into the name, and a set variable wins. Absent class `closed`: nothing is declared, so every outbound HTTP client and raw stream admits public destinations only. Classes: `provider`, `registry`, `mcp`, `kms`, `push`, `otlp`, `a2a`, `oidc`, `siem`, `cohort`, `worker_egress`, `postgres`, `witness`. The raw-stream classes use their own scheme: `siem=tls://host:port`, `cohort=tls://addr:port`, `postgres=tcp://host:port` (the collective store's TCP host; a Unix-socket host needs none), and `worker_egress` keeps `http`/`https` (`worker_egress=http://127.0.0.1:8080` for a Worker granted a literal loopback address). A declaration admits exactly that scheme, host and port in that class (a declaration for another port, scheme, host or class admits nothing); a link-local or reserved answer stays refused even when declared. The port is mandatory (`https://host:443`, not `https://host`); a path, query, userinfo or fragment, a scheme other than `http` or `https`, an unknown class, an empty element, and `http` to anything but a literal loopback address (`127.0.0.1`, `[::1]`; `localhost` is a name, so write `http://127.0.0.1:11434`) each refuse the boot (`host_config_setting`, exit 78; under `maos run`, an error naming `MAOS_OUTBOUND_PRIVATE`) before any store opens. The refusal names the element's position and the rule, never the element. An existing per-endpoint flag (`MAOS_MCP_<S>_ALLOW_PRIVATE`, `MAOS_OTLP_ALLOW_PRIVATE`, `MAOS_KMS_ALLOW_PRIVATE`, `[host.a2a] outbound_allow_private`) keeps what it admits, and a flag together with a declaration admits both. |
| `foreign_agents` | `MAOS_FOREIGN_AGENTS` | Only `true`. Absent: the `container` form and the ACP Worker are refused admission. |
| `foreign_approval_hold_ms` | `MAOS_FOREIGN_APPROVAL_HOLD_MS` | 1 to 300000; absent 30000. The longest a foreign agent's request is held for an approval or an active halt. |
| `foreign_acp_permission` | `MAOS_FOREIGN_ACP_PERMISSION` | `reject`, `allow_once` or `ask` (a native approval); absent `reject`. How a foreign ACP agent's permission requests are answered; it grants the agent nothing outside its sandbox. |
| `foreign_operation_id_header` | `MAOS_FOREIGN_OPERATION_ID_HEADER` | Only `true`. Absent: nobody is told. With it, a foreign agent's request to a declared loopback endpoint carries the Host's operation id in `X-Maos-Operation-Id`, so a witness there can be matched with the log. |
| `sso_issuers` | `MAOS_SSO_ISSUERS` | A TOML array of issuer URLs; joined with `,` into the name. An element containing `,` refuses the boot. |
| `sso_audience` | `MAOS_SSO_AUDIENCE` | The audience the operator door expects in an assertion. |
| `sso_jwks_file` | `MAOS_SSO_JWKS` | Path of a JWKS file (relative to this file), at most 64 KiB and valid JSON; its JSON is placed in `MAOS_SSO_JWKS`. A set `MAOS_SSO_JWKS` wins. |
| `sso_discovery_issuer` | `MAOS_SSO_DISCOVERY_ISSUER` | The OIDC issuer whose discovery document and keys the verifier follows (needs the online-adapters build). Exclusive with `sso_jwks_file`. |
| `sso_algs` | `MAOS_SSO_ALGS` | A TOML array of `RS256` and `ES256`. Absent: `RS256,ES256`. |
| `sso_jwks_ttl_secs` | `MAOS_SSO_JWKS_TTL_SECS` | Whole seconds a discovered key set is trusted; discovery only. Absent: the existing default. |
| `sso_jwks_min_refresh_secs` | `MAOS_SSO_JWKS_MIN_REFRESH_SECS` | Whole seconds between discovery refreshes; discovery only. Absent: the existing default. |

**SSO modes.** No `sso_*` key set means SSO is off. Otherwise the effective configuration must be exactly *static*
(`sso_jwks_file`, `sso_issuers`, `sso_audience`) or *discovery* (`sso_discovery_issuer`, `sso_issuers`,
`sso_audience`); a tuning knob is for discovery only. Any other combination refuses the boot with
`host_config_setting`. A set variable counts as the key it stands for.

**Grants to foreign agents.** Three tables, all absent by default, so nothing is granted:

```toml
[host.foreign_fs_roots]            # the names an ACP manifest lists
project = { path = "/srv/agents/project", mode = "rw" }   # or "ro"

[host.foreign_tools]               # the tools a manifest may list; "free" is the only cost class
echo = { cost = "free" }
# server and tool, together, let a WASM Spirit call it: an MCP server of this Host and the tool's name there
lookup = { cost = "free", server = "web", tool = "search" }

[host.foreign_providers]           # the provider endpoints a foreign run is given the Host's key for
"api.openai.com:443" = "openai"    # or "anthropic"; each endpoint once; the key is MAOS_OPENAI_API_KEY or MAOS_ANTHROPIC_API_KEY
```

An agent reaches only the destinations its manifest lists and `outbound_private` or the network policy admits. A
listed provider endpoint gets the Host's key, added by the Host: the agent never holds it. A member whose manifest
lists a declared provider whose key is not set does not start. No grant binds a model to a foreign run yet, so a
budgeted foreign Spirit's provider calls are refused `budget_model_unbound`.

**An admitted ACP agent at boot.** With `foreign_agents = true`, a container runtime and the signed image lock, the
Host starts the agent in T3 when it boots the cast, and the Spirit takes the operator's directed tasks. A task a peer submits over A2A
is refused `peer_origin_unsupported`: the agent's session has no way to carry who asked. One task
is one new session of the agent. Only `end_turn` completes a task; the turn budget is the
manifest's `[budget] time_cap_seconds`, else 30 seconds. A run whose agent ends is not started again until the Host
is. The `container` form is admitted and not started.

In the log, `foreign.<run>:started` says that the container runs and `foreign.<run>:ready` that its agent takes tasks.
Unloading the Spirit stops the run, also while it is still being started, and the unload answers only after that:
`foreign_container_unconfirmed` means that the run may send nothing more but the runtime did not confirm its container
gone. A container that an ended Host left behind is removed before the next start; while that cannot be confirmed the
agent is refused `foreign_container_residue`. One that the runtime was still creating when its Host died can appear after
that look and is then not found: look for `maos-foreign-run-` containers after a Host was killed during a start.

**When a run ends by itself.** Its Spirit is unloaded with it, so a task for it is refused instead of waiting, and it is
not started again until the Host is. The reason is in the `foreign.<run>:stopped` row and in one line on the Host's error
output. A task that was running usually ends `session_ended`; one that had already ended keeps its outcome, and one whose time
was up ends `deadline_exceeded`. The row says why the run ended:

| `reason` of `foreign.<run>:stopped` | What happened |
|---|---|
| `foreign_refusals_exhausted` | More than 256 requests of one task got no answer: they were refused, before or after their decision, not sent, or cut off. |
| `foreign_operations_exhausted` | The agent asked for more than 1024 file reads and writes in one task. |
| `protocol_ended` | The agent broke the protocol; the `acp.protocol_error` row has the code. |
| `run_ended` | The agent or its container went away. |
| `bearer_lost` | The Host could not renew the run's own credential in time. |
| `spirit_unloaded` | The Spirit was unloaded. |

**During a halt of the Spirit** a new task still starts and its prompt goes to the agent. The network requests of the turn
wait for the halt to be resolved, at most `foreign_approval_hold_ms`: a request is judged again when the halt is
resolved, and may then be sent, and is refused when the time is over. File reads and writes are refused at once. Holding the whole queue during a halt comes with story 42.4.

Both limits are fixed. A request the agent makes while no task runs is refused `foreign_outside_task` and counts the same
way, over the time until the next task.

The agent reads and writes files of a granted root only through the Host. Each write waits for your approval, which
shows its size and path. A halt or a stop that arrives in the instant in which an approved write takes the file's name does
not take that write back. A file that has a second name (a hard link) is not read (`foreign_file_linked`); a second name that is removed in the
moment the file is opened is not seen.

Nobody but the Host's user may be able to move what the Host writes into, or the Host refuses `foreign_directory_shared`:

- **The granted directory and every directory inside it on the way to the file**, for a write: each belongs to the Host's
  user or root and neither its group nor others may write it. A checkout made with umask 002 is group-writable and needs
  `chmod g-w` on those directories.
- **Every directory above the granted one**, up to `/`, for the run to start and for each read and write: each belongs to
  the Host's user or root and is not writable by group or others, unless it is sticky, as `/tmp` is. The granted
  directory itself must belong to the Host's user or root then too.

Reads do not check the directories inside the root. The Host cannot guard against another process of its own user, which
can move a directory or a file name in the moment a file is written.

**Models and tools for a WASM Spirit.** A component built for the `spirit-agent` world asks the Host for inference and
tool calls. Its schema 10 manifest lists what it may ask for; importing an interface without its table is refused
before the component runs:

```toml
[capabilities.required.inference]
models = ["openai/gpt-5-mini"]     # provider/model
[capabilities.required.tool_call]
tools = ["lookup"]                 # each classified free, with a server, in [host.foreign_tools]
```

An inference request names its output limit. With a budget policy loaded, a model the policy does not price is refused
`unpriced`, and a budgeted Spirit is refused `budget_exhausted` when the call's worst-case cost does not fit in what is
left. With no budget policy the calls are unmetered. A tool that is not classified free refuses the Spirit at admission
(`tool_unpriced`), as does one with no server (`tool_unserved`). `maos run` reads no Host file, so it offers no tools.
Where policy asks for approval the call answers `approval-denied`, and the Spirit may ask once more after a yes. A yes
covers the next call of that tool, or to that provider, whatever its prompt or arguments. A call
that left and whose outcome is unknown answers `ambiguous` and is never sent again.

The limits are fixed:

- One export asks at most 64 times; the next request ends the session (`import budget exceeded`).
- A request carries at most 64 messages of 256 KiB in all, or 64 KiB of tool arguments. An answer or a tool result over
  256 KiB is not delivered (`result_too_large`); an inference is still charged.
- The Host waits for at most 64 calls at a time and refuses the next `host_busy`. A call that a turn gave up still
  counts until the provider or tool returns, and the provider transport sets no time limit of its own.
- The providers take one text. A single user message is sent as it is; a longer exchange is sent as a JSON array of
  `role` and `content`.
- A Host that holds a replay cassette only by its presence (`MAOS_REPLAY_CASSETTE` with no inference mode and no
  `--live`) serves no guest inference (`provider_unconfigured`).

A hot swap is refused `swap_capability_widened` when the successor lists a model or tool that the running Spirit does
not.

A root must be an existing directory. One that equals, contains or lies inside a protected path is refused
`host_config_foreign`: `/proc`, `/sys`, `/dev`, `/etc`, `/run`, `/var/lib/maos`, `/var/log/maos`, the credential and
state directories of the user's home, and this Host's own file, data root, archive, budget policy file and publisher
pins file. The directory `maos` runs from and the image lock are protected too, a root may not lie inside a writable
root, and a root that later resolves elsewhere is refused at admission. `HOME` must be set.

**What an absent key means.** Each key has one class in `host_config::HOST_SETTINGS`: `closed` (absent leaves the
guarded capability off or refusing: `door_bind`, `budget_policy_file`, `publisher_pins_file`, `outbound_private`, `foreign_agents`,
`foreign_operation_id_header`, `sso_issuers`, `sso_audience`, `sso_jwks_file`, `sso_discovery_issuer`), `default` (a documented default that opens no control: the rest) or
`warn` (only `budget_refusal`: absent, an unbudgeted Spirit starts with a logged warning; v1.2.0 only).

`maos verify --offline --config <host.toml>` resolves the same settings the way `maos serve` does (a set variable
over the key) and hands them, read-only, to every leg. Without `--config` the legs see the environment alone. A
Host file that fails loading (a missing file, a TOML error, an invalid setting) is refused with exit 78; the
older-file reconciliation (`operator.toml`, `<home>/config.toml`) runs only at `serve` boot.

A set environment variable overrides its key for the process; a key fills only a name that is unset. The
environment never stands in for a missing or invalid file. The cast is exactly the `[[host.spirits]]` list:
installed Spirits the file does not name, and Spirits added with `maosctl load`, do not boot. An entry takes
`manifest` (or `path`) or `installed`, never `host`. `maosctl agents` reads the running cast back.

A missing file, a TOML error, an unknown key, an invalid setting, a cast entry that cannot be admitted, an
invalid `[[host.a2a_peers]]` table, or an
older file that disagrees with a key the Host file sets (`operator.toml` `[region]`, the provider in
`<home>/config.toml`) refuses the boot with exit 78 and one of the kinds `host_config_missing`,
`host_config_parse`, `host_config_cast_entry`, `host_config_cast_host_key`, `host_config_setting`,
`host_config_older_file_disagrees`, `host_config_installed_missing`, `host_config_installed_refused` or
`host_config_a2a_peer`.

### Check that a cast will launch (`maos preflight`)

`maos preflight --config <host.toml>` evaluates the launch gate list that installed boot runs, over the Host file's
installed members, and prints the verdict without starting anything ([ADR-076](../adr/ADR-076-validation-and-launch-run-one-gate-list.md)).
It resolves the file the way `maos serve` does (a bad file exits 78 with the same `host_config_*` kind), opens every store
read-only (a running Host is not disturbed: no lock, no row, no file written), opens no connection and resolves no name. It
is a verb of the network build only.

```sh
maos preflight --config /srv/maos/host.toml                      # every installed member, in boot order
maos preflight --config host.toml --installed researcher         # judge this installed Spirit (last, if it is not in the cast)
maos preflight --config host.toml --package researcher.json      # a signed package, in its member's place or last
```

`--package` takes a `SignedPackage` JSON (`maos-spirit publish --dry-run --output <file>` writes one). It is installed
offline into a scratch registry root seeded from the Host's own, evaluated, and removed; the Host's registry root is not
touched. `maos-spirit validate --host <host.toml> --package <file>` runs exactly this and prints its JSON and exit code.

A `public-vetted` package is installed offline through the same install-time admission as `maosctl spirit install` and is refused (exit 2) without an attestation, even if the identical installed generation holds a valid `vetting.json` (`RELEASE-HOLDS.md` row 35-7.a (12)); preflight says unavailable, never accepted. The package file is read up to 128 MiB, its Spirit id must be one safe path segment, and the seed copy of the Host registry follows no symbolic link.

The document is `maos.preflight.v1`:

```json
{ "schema": "maos.preflight.v1", "host_file": "/srv/maos/host.toml",
  "members": [ { "name": "researcher", "version": "1.0.0", "source": "cast", "requested": false,
                 "outcome": "refused", "code": "installed_publisher_unanchored", "warnings": ["unbudgeted"],
                 "failures": [ { "gate": "publisher_pin", "code": "installed_publisher_unanchored" },
                               { "gate": "runner_compile", "code": "launch_compile_failed" } ],
                 "skipped": [] } ] }
```

`outcome` is `accepted`, `held` (an active quarantine hold: boot loads it fenced) or `refused`; `code` is the first failing
gate's code (`launch_held` for a hold); `failures` lists every failing gate in list order; `skipped` names gates that need a
manifest that did not pass. Warnings are `yanked` (a recorded `warn` yank outcome) and `unbudgeted`. The codes the list adds
are `launch_compile_failed`, `launch_revoked`, `launch_gate_unavailable` (a gate that cannot be evaluated refuses) and
`launch_held`.

Exit codes: **0** every requested member (every member, when none is requested) is accepted; **1** one is held or refused;
**2** an input cannot be read (a package, an unknown `--installed` name, the log, the encrypted-file credential store); **78**
the Host file or a setting it feeds is refused, as `maos serve` refuses it.

The guarantee is the Host file's cast at the time preflight ran: a yank the Host has not yet polled, a Spirit loaded later
with `maosctl load`, a file that changes before boot and the live runtime's own start are not judged (`RELEASE-HOLDS.md` row
35-7.a). The compile gate runs `maos-wasm-runner --compile-check` in a sandboxed child, so the runner must be installed beside
`maos`. `maos-spirit` finds `maos` through `MAOS_BIN_PATH`, then its own directory, never `PATH`.

### See every upgrade refusal before switching binaries (`maos preflight --upgrade`)

Run `maos preflight --config <host.toml> --upgrade` with the **new** release's `maos` before you switch a Host to it. It
reads the Host file as `maos serve` does and lists, with the line that fixes each, what the new release will refuse or warn
about for that Host. It writes nothing and opens no connection; the only network traffic is name resolution, through each
outbound class's own resolver. It takes neither `--installed` nor `--package` (exit 2: one question per run).

```sh
maos preflight --config /srv/maos/host.toml --upgrade
```

The document is `maos.preflight-upgrade.v1`: `members` (each cast member's launch disposition, in boot order: installed
members by the launch gate list above, members named by a manifest path by the gates that need no signed package),
`endpoints` (every endpoint the Host is configured to reach, admitted or refused), `workers` (each budgeted Worker's bound
models and whether their price rows exist and carry `max_output_tokens`), `subjects` (every subject the Host starts and
whether the budget policy names it) and `findings`. A finding is `{section, subject, code, severity, fix}`; `severity` is
`failure` (the new release refuses it), `held` or `warning`. A parse failure of an operator file (`operator.toml`, the
Host file) is reported as a fixed reason and a line and column, never the line itself: it may hold a credential.

| Finding | Code | Fix line |
|---|---|---|
| A configured endpoint answers a private or loopback address no flag or declaration admits | `outbound_private_refused`, `outbound_loopback_refused`, `outbound_http_refused` | the one `outbound_private` element `<class>=<scheme>://<host>:<port>` that admits exactly that endpoint |
| An endpoint no declaration can admit: plain `http` to a name (`MAOS_OLLAMA_URL=http://localhost:11434`) or a link-local or reserved answer | `outbound_http_refused`, `outbound_link_local_refused`, `outbound_reserved_refused` | what to change: the literal loopback address, or another endpoint |
| A name that does not resolve from this machine | `outbound_unresolved` | fix resolution or the endpoint; boot resolves again |
| The Ollama default is not declared (`MAOS_OLLAMA_URL` unset) | `provider_endpoint_undeclared` (warning; failure when a cast member names the `ollama` provider, `MAOS_DEFAULT_PROVIDER=ollama` selects it, or live inference mode has no other provider) | `provider=http://127.0.0.1:11434`, or `MAOS_OLLAMA_URL=skip` |
| The operator's registry is plain `http` to a loopback address without `[registry] development_http = true` (a declaration alone does not admit it) | `registry_configuration_refused` | add `development_http = true` to `[registry]` in `operator.toml`, or use an `https` registry |
| `[host.remote_door]` and `[host.a2a]` accept the same audience | `host_config_a2a` | give the door (`sso_audience`) and the A2A listener (`[host.a2a] audience`) different audiences |
| An MCP server's `MAOS_MCP_<S>_ALLOW_PRIVATE` is not `1`, `true`, `0` or `false` | `mcp_static_allow_private_invalid` (failure); an incomplete or invalid `MAOS_MCP_<S>_OAUTH_*` set gives `oauth_config_incomplete` or `oauth_config_invalid` (warning: the server is left unconfigured) | correct or unset the named setting |
| A cohort peer endpoint that is not `tls://<ip>:<port>`, or a `MAOS_SIEM_ENDPOINT` or `MAOS_LOOM_POSTGRES` boot cannot parse | `outbound_url_invalid` | correct the setting (its value is never printed) |
| `MAOS_SECRETS_BACKEND=encrypted-file` | `report_secrets_backend_unread` (failure: boot reads provider keys only through the encrypted store, which the report does not unlock, so provider registration and credential-dependent member checks are not judged); `secrets_backend_requires_kms` (failure) when neither `MAOS_KMS_MASTER_KEY` nor `MAOS_KMS_ENDPOINT` is set | judge with `MAOS_SECRETS_BACKEND=env` and the keys exported, or set a KMS source |
| `MAOS_INFERENCE_MODE=live` with no provider to answer it and Ollama switched off | `inference_live_provider_unavailable` | export a provider key or configure Ollama |
| An installed Spirit no publisher pin anchors | `installed_publisher_unanchored` | the `publisher_pins_file` entry for the key of the installed package (confirm the key with its publisher first) |
| A `provider_endpoint_pin` computed over `http://localhost:11434` | `endpoint_pin_mismatch` | the pin over the endpoint this Host registers: `http://127.0.0.1:11434`, or with an explicit `MAOS_OLLAMA_URL` the SHA-256 of that exact value (the value is not printed) |
| A budgeted Worker's grant binds no model for a provider it reaches | `budget_model_unbound` (warning) | bind one in `[grant.egress_models]` of the host grants file |
| A bound model with no price row | `budget_unpriced` (warning) | add the price row to the budget policy file |
| A price row without `max_output_tokens` | `budget_output_cap_unbounded` (warning) | add that field to the row |
| A subject with no budget entry | `unbudgeted` (warning under `budget_refusal = warn`), `budget_absent` (failure under `refuse`) | add a `budgets` entry for the subject; a schema-1 Worker (`cli_wrapper.schema1`) has no identity and is never matched by an entry, so move its manifest to `manifest_schema_version = 2` with a `class_name` and budget that name (or, under `refuse`, set `budget_refusal = "warn"`) |
| A file the report reads and cannot read (`MAOS_COHORT_DAEMON_CONFIG`, `MAOS_HOST_GRANTS`, the operator registry configuration, a Worker manifest) | `report_source_unreadable`, `worker_manifest_unusable` | make it readable: an unreadable source is never a clean report |

Exit codes: **0** warnings only (or nothing); **1** a member is held or refused, or an endpoint or source fails; **2** an
input cannot be read or the arguments are wrong; **78** the Host file or a setting it feeds is refused, as `maos serve`
refuses it. The four hosted vendors are always configured endpoints, so a machine with no name resolution reports
`outbound_unresolved` for them: that describes the machine running the report.

The report observes; **boot stays authoritative.** Names are resolved when the report runs and again at boot, the files may
change in between, and a Worker launched later through `maosctl load` or a delegation the Host file does not name is not
judged (`RELEASE-HOLDS.md` row 35-8.a). Do not switch a Host to v1.2.0 until this report is clean or its findings are ones you
accept.

### Direct the Host from another machine (`[host.remote_door]`)

The operator door listens on loopback only. To direct a Host from another machine, serve the door over TLS with
`[host.remote_door]` in the Host file. It is off by default: with no table nothing listens and no TLS file is read.

```toml
[host]
sso_issuers = ["https://idp.example"]
sso_audience = "https://door.example"   # must differ from every [host.a2a] audience
sso_jwks_file = "jwks.json"

[host.remote_door]
bind = "0.0.0.0:7601"             # any ip:port with a nonzero port
tls_cert = "tls/door.pem"         # relative to this file
tls_key = "tls/door.key"          # a private regular file: not a symlink, mode 0600
# [host.remote_door.limits]       # every key optional
# connections = 16                # 1..=1000 open connections
# handshake_secs = 5              # 1..=60
# request_secs = 5                # 1..=60
```

- **SSO is required.** A table with no `sso_*` key and no `MAOS_SSO_*` name refuses the boot `host_config_remote_door_sso`
  (exit 78). If SSO is configured but its identity provider or key set is down, the door still binds and answers 503
  `operator_unavailable` until it recovers.
- **The assertion is the only credential.** Each request carries `X-Maos-Operator-Assertion`. Any `Authorization` header is
  refused 400 `operator_bearer_offhost`; no assertion is 401 `operator_assertion_required`; an assertion that does not verify is
  401. The same per-verb Cedar decision as on loopback applies to the asserted principal. The door bearer never travels off-host.
- **Other refusals at boot** (exit 78): a malformed table or unreadable certificate or key, or a key file that is a symlink or
  readable by group or others (`host_config_remote_door`); a build without online adapters (`remote_door_unsupported_build`);
  a door `sso_audience` equal to an A2A audience (`host_config_a2a`).
- **Client.** `maosctl` reaches it with an https endpoint, the CA that signed the server certificate and an assertion; no
  bearer is read or sent, and a set `MAOS_OPERATOR_BEARER_TOKEN` is a configuration error:

  ```sh
  export MAOS_OPERATOR_HTTP_ENDPOINT=https://host.example:7601
  export MAOS_OPERATOR_CA_FILE=/etc/maos/door-ca.pem
  export MAOS_OPERATOR_ASSERTION_FILE=$HOME/.maos/assertion.jwt   # mode 0600
  maosctl status
  ```

  A certificate that does not chain to the CA fails the handshake before any request byte; an unreachable door exits 69 and
  never falls back to the local home. The host in the URL may be a DNS name or an IP address and must be named in the
  certificate.
- **What this does not claim** (`RELEASE-HOLDS.md` row 35-9.a): an assertion is valid for anyone who holds it until it expires;
  a certificate or key change needs a restart; refused handshakes and requests are counters and a rate-limited stderr line, not
  log rows; the door binds after the cast has registered; with SSO off the loopback door's principal is still the shared
  `single-bearer`.
- `maos verify --offline` leg `claim.hole2.operator` re-derives the refusals (bearer 400, no assertion 401) over a loopback
  scratch listener.

### Let an MCP client run a task (`[host.mcp]`)

An MCP client (protocol revision `2026-07-28`, with the `io.modelcontextprotocol/tasks` extension) can give one text task
to an exposed Spirit and poll it. Absent table: no listener.

```toml
[host.mcp]
bind = "0.0.0.0:8444"
public_url = "https://host.example:8444"     # an origin; the server is <public_url>/mcp
tls_cert = "tls/server.pem"                  # relative to the Host file
tls_key = "tls/server.key"                   # a private file (0600)

[[host.mcp.expose]]
alias = "writer"                             # what a caller names
spirit = "mira"

[[host.mcp.client]]                          # nobody else is admitted
name = "acme"                                # owns its tasks; not also an A2A peer name, never reused for another caller
issuer = "https://idp.example"
subject = "agent-7"
# client_id = "cli-1"                        # pins the token's `azp` or `client_id`
aliases = ["writer"]
intents = ["mcp-task:run", "mcp-task:read"]

[host.mcp.jwks]                              # optional; an issuer with no entry is read through OIDC discovery
"https://idp.example" = "idp.jwks.json"
```

- **Token.** A bearer whose `aud` is `<public_url>/mcp` (or `audience`), RS256 or ES256. Its scopes are the `scope`
  string, else `scp` (a string or an array): `maos.task.run` to run, `maos.task.read` to read. A right needs the scope
  and the grant. `GET <public_url>/.well-known/oauth-protected-resource/mcp` names the issuers.
- **Key files.** Every `kid` in a file under `[host.mcp.jwks]` must be there once; a repeated one refuses the boot.
- **`audience`** must name this server and nothing else. If it names another service, a token made for that service
  opens this one.
- **Client names.** A task belongs to the name of the client, not to its token. A name given to another client later lets
  that client read the old one's kept tasks, so give every client a name of its own. The same holds for A2A peers.
- **The tool** is `maos.run_task` (`agent`, `text`). The client's code, not the model, puts a key of 16 to 128 characters
  of `A-Za-z0-9._~:-` in `params._meta["maos.reach/idempotency-key"]`; a retry with the same key names the same task.
- **Held tasks** read `input_required`. Only the Host's operator releases them: `tasks/update` and `tasks/cancel` are
  acknowledged, recorded once per task (`task.<id>:caller_input_ignored`, `task.<id>:cancel_ignored`) and change nothing.
- **Browsers.** A request with an `Origin` header is refused unless `allowed_origins` lists it (default: none).
- **Limits** (`[host.mcp.limits]`): `connections`, `caller_in_flight`, `rate_per_sec`, `rate_burst`, `caller_queued`,
  `host_queued`. MCP callers and A2A peers share half of a Spirit's queue (16 of 32 by default); the other half stays
  yours. So two busy MCP callers can leave no room for an A2A peer.
- A shape error refuses the boot with `host_config_mcp`.
- **Not offered:** streams, notifications, `tasks/list`, resources, prompts, sampling, cancellation.

### When a peer's Agent Card is refused

Before every operation to an outbound peer (`[[host.a2a.outbound]]`), MAOS fetches the peer's Agent Card and checks it
against the keys you pinned. A refusal sends nothing, and each verdict leaves a log row `a2a.card.<peer>:<code>`:

| Code | Meaning | What to do |
|---|---|---|
| `card_fetch_failed`, `card_too_large` | the card cannot be read, or is over 64 KiB | check `card_url` and the peer |
| `card_malformed`, `card_unsigned`, `card_algorithm_refused`, `card_header_untrusted` | the card is no signed Agent Card MAOS reads (ES256, no key reference in its header) | the peer must fix its card |
| `card_key_unknown` | no pinned key signed it | get the peer's current public key over a channel you trust |
| `card_signature_invalid` | the card was changed after signing | do not use it; ask the peer |
| `card_key_retired` | only keys past their `retire_after` signed it | pin the peer's new key |
| `card_interface_missing`, `card_origin_mismatch` | no JSON-RPC 1.0 interface, or one at another origin than `card_url` | check `card_url` and the peer |
| `card_version_mismatch` | its `version` is not the `card_version` you configured | confirm the new card, then change the setting |
| `card_rolled_back` | its epoch is older than the newest one seen | wait or reset the floor, as below |
| `card_changed_without_epoch`, `card_epoch_malformed` | two different cards with one epoch, or an epoch that is no number | the peer must restart or fix its Host |
| `card_floor_unreadable`, `card_floor_unwritable` | `<data root>/a2a/card-floor/<peer>.json` cannot be read or written | repair the file or its directory; `maos a2a card-floor reset <peer>` starts again |
| `card_change_not_recorded`, `card_verdict_not_recorded` | the log did not take the row | see why the log cannot be written, then repeat the operation |

`maos a2a card-floor show <peer>` prints what was seen last.

### Keep and replace the key of this Host's Agent Card

A Host with `[host.a2a]` signs its Agent Cards with a key it makes at the first start, in `<data root>/a2a/`. Give every
peer operator `card-signing-key.pub.jwk` over a channel you trust: a peer believes the card only under a key it pinned.

Each start gives the cards a new, higher epoch (`card-epoch.json`, no lower than the clock), and a peer MAOS refuses a
card older than the newest it has seen. So:

- a restored data root needs no extra step once the clock has passed the highest epoch a peer saw. An epoch is a Unix
  time; starts within one second take epochs a few seconds ahead. Until then, or if the clock was set back, peers
  answer `card_rolled_back`; wait, or let their operator run `maos a2a card-floor reset <peer>`;
- a start that cannot write `card-epoch.json` refuses the boot with `host_config_a2a`.

Replace the key without a gap:

1. `maos a2a card-key stage` makes a second key beside the first and prints its id.
2. Restart. Every card now carries both signatures; one log row `a2a.card_key` per alias names the epoch and both keys.
3. Send `card-signing-key.next.pub.jwk` to every peer operator, who adds it to the keys it pins for this Host. Wait until
   all have done so, and at least as long as the `Cache-Control: max-age` the card is served with.
4. `maos a2a card-key promote` makes the staged key the card key and keeps the old one as
   `card-signing-key.p8.retired`. Restart. Peers may now remove the old key.

`maos a2a card-key abandon` removes a staged key. If `promote` reports that the public file is not in place, the new key
already signs: the next start writes the file. The key is a file the Host's account can read, no key service holds it,
and there is no revocation list: after a theft every peer must remove the pin.

### Anchor an installed Spirit's publisher

An installed Spirit boots only against a publisher key you anchor in the publisher pins file. The file lives
outside the registry root and is read once at boot through the protected installer-file reader, so a writer to
the registry root cannot move the anchor. `maosctl spirit install <name>@<version>` prints the entry to add
(`publisher_pin`, in its JSON summary); it writes nothing outside the registry root.

```json
{
  "version": 1,
  "pins": [
    { "kind": "spirit", "name": "researcher",
      "keys": [ { "algorithm": "ed25519", "public_key": "<64 hex digits>" } ] }
  ]
}
```

`kind` is `spirit`, `algorithm` is `ed25519`, `public_key` is 32 bytes of hex; unknown fields, a repeated entry or
key and an entry with no key are refused. To rotate a publisher key: add the new key to the entry, run
`maos-registry-server release-pin <name>`, reinstall the new version. Before upgrading, anchor every installed
Spirit: an installed Spirit with no entry is refused. A writer with root or installer authority, and a debug
build (which trusts the invoking user), are outside this guarantee.

### Let cast members hand each other evidence

`[[host.a2a_peers]]` declares the consent between cast members that the Host's in-process A2A router
enforces. It is a table, like `[[host.spirits]]`, so it has no environment name.

```toml
[[host.a2a_peers]]
spirit = "mira"                                            # a loaded member's [class].name
send_allowlist = ["diagnosis-handoff:read-only-evidence"]

[[host.a2a_peers]]
spirit = "nash"
accept_allowlist = ["diagnosis-handoff:read-only-evidence"]
```

A frame from one member to another is admitted only if the sender's `send_allowlist` and the recipient's
`accept_allowlist` both name its typed intent; a missing or empty list admits nothing. Unknown keys, a spirit
named twice and an empty intent refuse the file. With no `[[host.a2a_peers]]` no router is built. Mira hands
Nash her read-only advisory under `diagnosis-handoff:read-only-evidence`: Nash journals the admitted frame, then
proposes a fix. If Nash's list does not admit it, the router refuses the frame and journals a typed
`ConsentRupture` row (`maosctl audit query --kind consent.rupture`); Mira's answer then says
`advisory: "denied:intent_denied"`.

**A halt survives a restart.** Every Spirit termination writes a halt receipt, and the pending-halt list is in
memory. At each boot, once the Host file's cast is admitted, the Host re-admits the halts a cast member raised
and nobody resolved: one `halt.carried` row names the old boot and pid and the new pid, the halt id is the same,
and `maosctl halt resolve` works on it once. A halt you resolved is never carried; a Spirit that is not in the
file (or was added with `maosctl load`) carries nothing.

**Region is an integrity setting.** `MAOS_REGION_HOME` stamps every memory write. On a cohort host the daemon
refuses to boot when this tag disagrees with the `region` the signed cohort manifest declares for the host's
team, or when a region is set and the manifest declares no team for the host. The check compares what is
deployed with what the signed manifest says; it does not stop an operator who controls both the process and the
manifest from choosing a tag. Unset the tag to turn region pinning off.

### Bound the audit store

The Transparency Log no longer grows without limit. By policy the oldest rows move out of the live log into a
sealed, signed segment, `<audit dir>/segments/<seq>.sqlite` with a `<seq>.manifest.json` beside it
(`maos.audit-segment.v1`). The Host checks the policy at boot and every 60 seconds; `maosctl audit rotate`
asks for one now. Queries, recall and citation read across the live log and every segment as if nothing had
moved. Rotation needs the operator audit key (`MAOS_AUDIT_KEY`, then `~/.config/maos/audit-signing.key`), the
same key `sealed-export` uses, and is region-derived when the Host has a region. With no key, rotation is
refused with one `maos: audit rotation refused` line and the live log keeps growing: logging never fails
because of sealing.

A rotation never seals a row that something still needs: not the newest row, not an open forget intent, an
outstanding re-distillation request or the completed-forget marker the door re-checks, and not a row the
escape-anomaly tail or the Worker progress stamper has yet to read. A segment is deleted from the live log
only after it is sealed and every copied row has been re-verified against its live twin. Nothing else is
deleted unless you set `audit_keep_days`: then a whole segment older than that many days (never fewer than
184) is removed, and never one that holds a frame of a principal under legal hold or with an open erasure.
Each expiry is journaled as an `audit.segment.expired` row before the file is removed. A forget scrubs the
principal's frames in the segments too; each affected segment is re-sealed with a manifest that names the
digest it supersedes and the frames it scrubbed.

| Command | What it does | Exit codes |
|---|---|---|
| `maosctl audit rotate` | Seal the oldest prefix now, over the operator door; with no Host answering, offline. Prints the outcome as JSON, and says on standard error why each segment that is due by age stays. | 0 sealed or nothing to seal; 1 refused (no audit key, bad policy); 75 the door is busy |
| `maosctl audit status` | Bytes held (live log, segments, tree store), the oldest retained row, the floor, the `audit_keep_days` setting, the latest checkpoint and `retention_state` with every cause and its segment span. Asks the Host; with none answering it reads the files read-only. `bounded` appears only when nothing is degraded and everything could be read; an unset `audit_keep_days` reads `unbounded_unset`. A Host with no evidence key says in words that nothing expires. | 0 `bounded` or `unbounded_unset`; 1 any `degraded_*` state or `scrub_wal_pending`; 2 the log cannot be opened |
| `maosctl audit verify-bundle <manifest> --seed <key>` (or `--pubkey <hex>`, or `--trust <file>` alone: its eligible manifest pins, each tried) | Verify one segment from its manifest and the segment file beside it: the signature, the file digest, the content digest, the Merkle root and the claimed shape. Works on one segment copied alone. A manifest carries its signature twice, in `signature_block` and in the `signatures` list; the list decides when it is present and not empty, an empty list holds no valid signature. A signature or block naming an algorithm outside the accepted list (Ed25519, or the `accept_algorithms` of `--trust`) is refused; with `--trust` the key must be pinned there for use `manifest` and not retired. | 0 verified; 1 verification failed or algorithm refused; 2 input or key error |
| `maosctl audit verify-segments <dir> (--seed <key>, --pubkey <hex> or --trust <file> with a manifest pin) [--log <db>]` | Check the chain of a segment directory: a missing, reordered or forked segment, each file digest and each signature. A gap is explained only by an `audit.segment.expired` row in the log (`--log`, default `transparency.sqlite` beside the directory). With no key the chain is still checked, but the command exits 2 and says signatures were not checked: no key, no pass. | 0 intact and every signature verified; 1 broken or a signature refused; 2 input error, or no key to check signatures |
| `maosctl audit trust-file --log-id <32 hex> [--seed <key>] [--region <tag>] [--accept-algorithms <list>] [--required-signatures <n>] [--output <file>]` | Write the `maos.verifier-trust.v1` file of this Host: the evidence key (use `checkpoint` and `receipt`) and the base audit key (use `manifest`) under the origin `maos/tlog/v1/<log id>`, with the Host's signature policy (Ed25519 and one valid signature when no key or flag sets another). Prints the key id of every pinned key. | 0 written; 2 input or key error |
| `maosctl audit checkpoint` | Sign a head over everything leafed now. Offline: it takes `tlog.cycle.lock` itself, so with a Host running it answers `checkpoint_cycle_busy`. Prints `{"size", "root"}`. | 0 signed or nothing new; 1 refused (`checkpoint_cycle_busy`, `checkpoint_continuity_broken`, no key); 2 input error |
| `maosctl audit export-evidence --out <dir\|.tar\|.tar.gz> [--audit-bundle <file>] [--since <earlier.note>]` | Export an evidence bundle (see "Export an evidence bundle"). A door verb: a running Host forces a head over every row committed at the start and publishes by rename under the erasure lock; with no Host answering it takes `tlog.cycle.lock` itself and does the same offline. `--out` must not exist. Prints `{"path", "form", "head_size", "head_root", "members", "attempts", "warning"}`. | 0 written; 1 refused with a code from the table below; 2 input error |
| `maosctl audit resume --head <note> [--abandon-later-heads]` | Re-establish the signer at a signed head the database reproduces (see below). Needs the Host stopped. | 0 resumed; 1 refused (`checkpoint_resume_would_abandon`, `checkpoint_cycle_busy`, head not reproduced); 2 input error |
| `maosctl audit new-origin` | Start a new origin: the only way to a new `log_id`. Keeps the old signer state as a marked copy and runs the backfill under the new id. Continuity with every earlier head ends. Needs the Host stopped. | 0 done; 1 refused; 2 input error |

### Signed heads over the log

`maos serve` (not `maos run`) switches the evidence store on at its first start, in one step: the signer file `tlog-signer.state` (mode 0600, beside the audit key, outside the log database) is written first with the new `log_id`, then the tree store, then the writer-interlock triggers; the first head follows. A Host whose log has no row yet activates before this boot appends its first one, so its first head covers an empty log, `leaf_count_at_backfill` is 0 and the verifier can exit 0 on its bundle (a log that already holds rows is activated over them by the cycle task and the verifier exits 3, see "Export an evidence bundle"). A log with rows is backfilled first: windows of 1,024 rows, each at least 200 ms after the previous one ended (about 5,000 rows a second: 17 million rows take about an hour, 56 million about four hours), a head every 100 windows and one backfill receipt at the end. While it runs the typed state is `degraded_backfill` with its progress; rows appended meanwhile are signed after it ends. A steady cycle whose backlog exceeds 16 windows keeps the 200 ms gap until it is down to 16. After that a head is signed at least once per `audit_checkpoint_interval_secs`, computed outside the append transaction. With the audit key unavailable the Host keeps appending, writes one `checkpoint.failed` row and, when signing works again, one `checkpoint.recovered` row.

The signer remembers its own history: at every start it compares the file with the database. A database ahead of the file (a kill between a head and the file write) is settled by recomputation. A signer ahead of the database, the same size under another root, a missing, torn or corrupt file, or a tree store that vanished while the signer is active gives `checkpoint_continuity_broken` naming which; no head is signed until the operator runs `resume` or `new-origin`. A missing segment file, or one whose size differs from its header, is `degraded_segment_files` (export refuses, expiry waits) and does not end continuity. Back up the signer file first and the database second: a database restored alone breaks continuity, and restoring both together is a silent fork that only an auditor holding a later head can see. The database writer and the signer-file owner should be different OS principals; for a same-user writer an attacker with the database can also edit the file.

Replace the seed and restart to rotate the key: the file records the size at which the old key stopped, and `maosctl audit trust-file` then lists it with `valid_through_size` (a retired base key with `retired` and no size). `maosctl` reads the signature policy from its own environment, not the Host file.

`resume` takes a signed note (a head an auditor or an export gave you), checks its signature under this Host's keys and that the database's tree at that size has the same root, rewinds the tree store to it, stores a signed `maos.receipt.resume.v1` and moves every later checkpoint to an abandoned set (kept, never advertised; a request for proof from one answers `evidence_since_unavailable`, reason `abandoned`). The latest signed size counts the signer file's own last head as well as the database's: a database restored below the file's head needs the flag, and the receipt names the file's head as the one abandoned. A note of another origin than the database's is refused. Below the latest signed size it refuses with `checkpoint_resume_would_abandon` unless `--abandon-later-heads` is given. An auditor holding an abandoned head is never given a proof (`--since` answers `evidence_since_unavailable`; the verifier cannot decide it) and the resume receipt in every later bundle names it. `new-origin` is the last resort: it ends continuity with every earlier head. Before it drops the tree store it keeps the nodes, receipts, heads and expiry data of the origin it ends in `tlog-store.retired-<log id>.sqlite` beside the retired signer state, and it runs the backfill to its first head in the same command. A request for proof from a size that no table holds answers `unknown_or_pruned`: the store keeps no record of what it pruned. Both take `tlog.cycle.lock`, so they need the Host stopped.

### Outside witnesses

**Preview.** Do not rely on `externally witnessed` alone yet: it can be reported for a head no witness signed
(`RELEASE-HOLDS.md`, row 37.m). Check the exported evidence with the standalone verifier.

A witness is a server someone else runs that signs the Host's signed heads after checking that each one extends the head it signed before (the C2SP tlog-witness protocol). With `audit_witnesses` set, `maos serve` runs one worker per witness beside the checkpoint cycle. A witness that is slow, wrong or gone delays no append, head, export or other witness; the head then stays signed by the Host only.

- A witness is reached under the outbound class `witness`: https to a public address, or an endpoint declared in `outbound_private`. Redirects are refused.
- A head is externally witnessed by a witness exactly when its note carries a line of that witness that the Host verified. `maosctl audit status` and the export summary say `not externally witnessed` otherwise; a size a witness only claims is shown as its claim.
- A witness that does not answer is retried after 15 s, doubling to one hour. Its state is journaled once as `witness.unreachable` and once as `witness.recovered`.
- A Host that cannot reach a witness carries the exchange by hand: `maosctl audit witness export-request --witness <name> --out request.txt`; from a connected machine `curl --data-binary @request.txt <submission url>/add-checkpoint > answer.txt`; back on the Host `maosctl audit witness import --witness <name> --response answer.txt --request request.txt`. An answer that does not verify changes nothing. `maosctl audit witness status` shows each witness. These commands open no connection and exist in every build.
- `maosctl audit resume` refuses to abandon a witnessed head unless `--abandon-witnessed`; that witness will not cosign the origin again.

### Export an evidence bundle

`maosctl audit export-evidence --out <dir|file.tar|file.tar.gz>` writes the evidence a machine that is not this Host can verify
with `tools/verify-evidence/verify.py`, the bundle's trust file (`maosctl audit trust-file`) and nothing else. The order is
fixed: refuse while an erasure is open; capture `mutation_epoch`, `registry_generation` and the newest insertion id; catch up
and force a checkpoint, so the head is signed over every row committed when the export started; verify that head with the
Host's own key; stream the rows, gap and range records, receipts and signed manifests window by window and rebuild the root
from what is shipped (it must equal the head's); write `<out>.partial` (mode 0600, a directory 0700) and sign the index in
private; only then take the erasure lock `<audit dir>/tlog.erasure.lock` shared, re-read eligibility through a read-only
connection and rename into place. A scrub that starts after the check waits for the rename; an export whose check comes after
a scrub started waits for the scrub, fails the epoch comparison and discards the bundle, retries once and then refuses
`evidence_export_raced_erasure`. A refusal leaves no public file and no `.partial`; a killed exporter's `.partial` is removed by
the next export and by every Host start.

The bundle is `evidence.json` and `evidence.json.sig` (the signed index and its signature, outside the index's own inventory),
`checkpoint.note`, `rows.jsonl`, `receipts.jsonl`, `unreceipted.jsonl` when a keyless scrub left a hint, the signed
`manifests/<seq:010>.manifest.json` of the retained and expired segments and, with `--audit-bundle`, `audit-bundle.v1.json`. A
REAL value ships as `{"real_bits": "<16 hex digits>"}`. A row with a `tlog_shred` entry ships as a `pc` record: its five
committed columns are never read or shipped (a dimensional scrub does not create a shred entry, so that row ships them). A tar or tar.gz member holds at most 8 GiB - 1
bytes; a larger bundle is written as a directory. The index states `checkpoint_required: true` and, for each note, `not
externally witnessed`. Every resume receipt of the log ships in every later bundle.

**A bundle contains the payloads, the salts and the five committed columns (`from_spirit_id`, `to_spirit_id`,
`capability_token`, `intent`, `correlation_id`) of every row that has no shred entry, which includes a row that a dimensional
scrub changed before a head covered it. Among them are the forget rows: rows written before this change carry the forgotten
principal's id (the kernel's `principal.forget` and `principal.forget.held` rows readable, its intent row as hex), in every
later bundle, and rows written after it do not (they name the intent or the hold); the forget completion row's
`correlation_id` is an unsalted digest of the forgotten principal and the reason and, written before this change, its body also
holds the forget's report, with the id, as a byte array; a `principal.uninstall.scope` row written before this change names
the uninstalled Spirit's principals readable (new ones name the Spirit and a scope id). Keep it private.** The command prints
this warning.

| Code | Meaning | What to do |
|---|---|---|
| `checkpoint_key_unavailable` | The evidence key (the operator audit key) cannot sign the head or the index, or the head does not verify under it. | Restore the key (`MAOS_AUDIT_KEY` or the default location). |
| `checkpoint_backfill_incomplete` | The first backfill has not finished; the message names `leafed_through_id` of `backfill_target_id`. The door verb waits 10 seconds first. | Wait for `degraded_backfill` to end (hours for a very large log). |
| `evidence_export_no_head` | No head has been signed yet. | Wait for the first head (within about 25 seconds of activation). |
| `checkpoint_store_unreadable` | The store, a sealed segment or a manifest cannot be read. | Check `degraded_segment_files`; restore the file. |
| `evidence_store_diverged` | The rows the head covers do not rebuild its root: a covered row was replaced or removed. | Do not export; investigate the mutation; `resume` or `new-origin` ends the break. |
| `evidence_export_erasure_open` | A forget intent is open or a sealed operation is pending (the message names the operation). | Finish the forget or let recovery finish the operation (`degraded_erasure_recovery`), then export again. |
| `evidence_export_raced_erasure` | The log changed while the export ran, twice: an erasure, a rotation or an expiry moved `mutation_epoch` or `registry_generation`. | Export again. |
| `evidence_export_busy` | Another export of this Host is running (one at a time). | Wait for it and export again. |
| `evidence_export_no_space` | The output file system has fewer free bytes than the estimate (twice the log and its segments, four times for a tar form). | Free space or choose another `--out`. |
| `evidence_export_archive_member_too_large` | A tar or tar.gz member would exceed 8 GiB - 1 bytes; nothing was written. | Export to a directory. |
| `evidence_export_write_failed` | The output could not be written (the path exists, the directory is missing or full). | Fix the path; the export never replaces a file. |
| `evidence_since_unavailable` | `--since` named a note this Host cannot prove extension from; the message gives the reason: `abandoned` (a `resume` gave that head up), `unknown_or_pruned` (no retained checkpoint holds that size: pruned by the 7-day rule, never signed by this Host, above this bundle's head, or signed under another root), `origin_mismatch` (the note is under another origin) or `note_refused` (the note cannot be read or does not verify under this Host's keys). | Keep a note an auditor can still be given a proof from (a head of the last 7 days, or the last one of a UTC day); an abandoned head cannot be proved. |

#### Prove that this bundle extends an earlier head (`--since`)

`maosctl audit export-evidence --out <bundle> --since <earlier.note>` takes a signed note an auditor kept from an earlier
export (`checkpoint.note` of that bundle, or any head note this Host signed). The Host checks the note with its single head
verifier (grammar, origin before signature, signature under its own keys), finds its size among the retained checkpoints and
writes two informational members into the signed inventory: `earlier.note` and, when the earlier size is smaller than the
bundle's head, `consistency.json` (`earlier_size`, `head_size` and `proof`, the RFC 9162 section 2.1.4.1 consistency proof).
The proof is built from the tree store and from the nodes and tiles kept at expiry, so a head of size 3 inside an expired block
of 1,024 rows is answered from its tiles; the Host checks the proof against its own two roots before it ships it and refuses
the export (`evidence_store_diverged`) if its own check fails. An earlier head of the bundle head's size needs no proof file:
the verifier compares the two roots. A scrub changes no leaf and no head, so a head saved before a scrub still extends into a
bundle that shows the scrubbed row as erased.

The auditor checks extension with `python3 verify.py --trust <trust.json> --consistent-with <earlier.note> <bundle>`; the
note must come from the auditor, not from the bundle (a path inside the bundle is refused as `trust_inside_bundle`, and
without the flag the verifier prints `consistency with an auditor-held head not checked` and counts nothing). A tree that really differs
from the earlier head (rows changed and heads signed again under the same origin) gives `inconsistent_head`. A head a `resume`
abandoned is different: the Host answers `evidence_since_unavailable` (`abandoned`) and will never issue a proof from it, so
the verifier cannot decide (`evidence_required_missing`); the signed resume receipt in every later bundle names the abandoned head. **Extension shows that a later head contains an earlier one and
shows nothing about the present** (`freshness not established`; a truncated tail is E37's): a Host able to rewrite its own
history and every head it ever issued is outside this check.

An export that outlives the door's 30 s route budget exits 75 with `handler_still_running` and an `operation_id`: the Host keeps writing it and publishes the bundle under `--out` by one rename only when it is complete, so the public name never shows a partial bundle. Look for the bundle, or for the operation's row with `maosctl audit query --intent-contains <operation_id>`, and never read `--out` before the row or the file is there.

Checkpoints are kept for 7 days, then one per UTC day. Windows are also bounded by payload bytes (32 MiB), so a log of very large payloads leafs shorter windows.

Back up the signer state first, then the database: the order is signer state first, then the database, and `maosctl backup`
copies them in that order. Restoring both together is a silent fork under the same origin, which only an auditor holding a
later head sees.

Back up the segment directory with the log: `maosctl backup` and `maosctl migrate sqlite-to-postgres` cover the
live log only, and `maos purge` removes the segment directory it resolves at run time (`--keep-log` keeps it
with the log and discloses the segment count and bytes).

### Replay an evidence bundle

`maosctl audit replay <bundle> --trust <trust.json> [--accept-tail] [--accept-legacy] [--output <file>]` replays the entries of
a bundle as the deterministic trace shape of ADR-028 and says which rows were verified. For an evidence bundle (a directory,
`.tar` or `.tar.gz` that holds `evidence.json` and its signature) it first checks the index signature, the inventory digests,
the checkpoint note's grammar, origin and signature policy, and the head root recomputed from the shipped rows (it takes the
pinned trust file the way `verify-bundle` does; with no `--trust` it exits 2 and says signatures were not checked). It then
checks each entry (from the bundle's `audit-bundle.v1.json`, shipped with `--audit-bundle`) against its row by `frame_id` and
replays an entry only after that entry verified. An entry must equal its row's `timestamp_ns`, `spirit_pid` and `boot_nonce`
and, on a row that is `original` or `held_at_backfill`, its `intent` and payload. A row a scrub erased or replaced is
`payload_unverifiable`: time, pid and boot nonce are still compared. A row below `leaf_count_at_backfill` is labelled
`held_at_backfill`: its payload is bound to the bytes held at backfill, which may be a pre-upgrade redaction and not the
original. The labels and typed codes go on stderr, one line per entry with its row index; the trace shape on stdout or
`--output` is unchanged for entries that verify.

| Exit | Meaning |
|---|---|
| 0 | every entry verified and replayed |
| 1 | a typed failure: `evidence_signature_failed`, `evidence_root_mismatch`, `evidence_entry_mismatch` (replay stopped before that entry; earlier entries were replayed after they verified), or evidence missing before any entry: `evidence_row_missing`, `evidence_checkpoint_missing`, `evidence_index_unreadable`; a repeated or out-of-order entry list: `evidence_entry_duplicate`, `evidence_entry_order` |
| 2 | cannot read or run (an evidence bundle with no `--trust`, no `audit-bundle.v1.json` to replay) |
| 3 | a schema v1 bundle refused as legacy (no checkpoint marker) |
| 4 | entries beyond the signed head (`unverified_tail`) refused |
| 5 | legacy entries replayed under `--accept-legacy` |
| 6 | tail entries replayed under `--accept-tail` |

Replay's exit 3 means legacy refused; it is not the standalone verifier's exit 3 (a pass on the backfill attestation).
Missing evidence in a current-format bundle is never a tail: a bundle without `checkpoint.note`, `rows.jsonl` or its index
signature, or an entry whose row is not shipped (an expired range, a gap), is rejected before any entry with exit 1, and
`--accept-tail` changes nothing. Replay shares the tree and signature code with the Host and is not the audit: only
`tools/verify-evidence/verify.py` is independent. A schema v1 bundle that replayed with exit 0 before story 36.6 now needs
`--accept-legacy` (see `BREAKING.md`).

### Send the audit log to a SIEM

`MAOS_SIEM_FILE=<path>` appends the redacted log to a local file (the plain append of earlier releases: a
process-local watermark, so a restart appends the retained tail again, and no rotation or durability contract; a
durable file sink is a later story); `MAOS_SIEM_ENDPOINT=host:port` (default port
6514, IPv6 in brackets) streams it to a syslog-over-TLS collector (RFC 5425) in an `online-adapters` build. One
sink per Host: both variables together refuse the boot (`siem_config_conflict`, exit 78). The collector is
verified against `MAOS_SIEM_CA_FILE` only (required; no system roots). `MAOS_SIEM_CLIENT_CERT_FILE` plus
`MAOS_SIEM_CLIENT_KEY` (the PEM private key, read through the credential store like the other credentials and
removed by `maos purge`) add mutual TLS. A collector on a private or loopback address needs
`MAOS_SIEM_ALLOW_PRIVATE=1`.

The network sink sends redacted rows in insertion order with CEF `externalId`. It resumes after its valid,
database-scoped cursor beside the audit database. A crash before cursor persistence can replay the in-flight
batch, and a cursor reset can replay retained rows. Deduplicate on `externalId`. At-least-once applies to retained, sendable rows
and collectors that process the batch before replying to the TLS close. A crossed `close_notify` can be
accepted without application receipt. If segment expiry removes unsent rows, MAOS journals a `siem.gap`.

Each batch holds at most 512 messages and 1 MiB of projected syslog bytes. A row above 1 MiB stops export
with `siem_frame_too_large`; the cursor does not skip it. Collector I/O does not hold the audit writer or
pin a WAL snapshot. The legacy file append has no durable cursor: it can miss older-stamped late rows and
replay lines after a failed partial append or restart. See runbook ENT-1 and `RELEASE-HOLDS.md` 23-4.a–l.

### Where data lives

The private memory root, the registry store, the registry yank cursor and the migration plans share one
precedence: an explicitly set `MAOS_HOME`, then `$XDG_DATA_HOME/maos`, then the legacy
`$HOME/.local/share/maos`. A store lives under the highest root that already holds it, else under the highest
root, so data under a legacy location stays readable in place and a migration plan written under another root
is still consumed. `MAOS_MEMORY_ROOT` and `MAOS_REGISTRY_YANK_CURSOR_PATH` override all three. `maos purge`
names every location.

### A component with resource caps needs a delegated cgroup

A component whose manifest declares `cpu_max_pct` or `pids_max` (the `templates/spirit-ts` scaffold declares
`cpu_max_pct = 100`) is launched into a writable, delegated cgroup v2 subtree, and the launch fails closed without
one: the Spirit never reaches `Running` and the Host's stderr says why. Memory alone falls back to an address-space
limit with a warning. Start the Host under a delegated scope:

```sh
systemd-run --user --scope -p Delegate=yes -- maos serve --config host.toml
```

The packaged `maos.service` unit does not set `Delegate=yes`, so a capped component in that unit's cast is refused
at launch until the unit changes (`RELEASE-HOLDS.md`, K4). The authoring kit (`kit/spirit-author/AGENTS.md`) is the
whole path from a scaffold to a Spirit answering `maosctl ask` in such a Host.

## Hand a Spirit a task

`maosctl ask <spirit> "<text>"` hands a running, directable Spirit one task through the authenticated door and
prints its task id at once. `maosctl task show <id>` reads the Spirit's answer, or the reason it gave none.
The Host must be a `maos serve` (or `maos shell`, or `maos run <topology>`) root whose cast includes an
installed component, or Mira:

```sh
id=$(maosctl ask researcher "Summarise yesterday's incident log")   # exit 0, prints a 26-character task id
maosctl task show "$id"
maosctl ask researcher "Summarise it again" --wait                  # waits (default 120 s) and prints the task object
maosctl ask researcher "Summarise it" --key nightly-2026-11-23      # a retry with this key returns the same task
```

**Mira** is directable too. Her task text is an incident: an `AnomalySignal` JSON
(`{"subject","metric","observed","baseline"}`), or free text when the Host binds an inference provider
(`inference_mode` set; with it unset only JSON is accepted). She diagnoses it deterministically, keeps one record
per diagnosed subject in her private memory, raises her diagnostic-confidence scalar at her halt boundary (the
task then ends `halted`), hands the advisory to the cast's declared peers and answers one JSON object:

```sh
maosctl ask mira '{"subject":"payments-api","metric":"error_rate","observed":0.42,"baseline":0.02}' --wait
# result: {"subject":"payments-api","finding":"...","severity":1.0,"confidence":0.85,
#          "advisory":"delivered","prior_diagnoses":0}
```

`advisory` is `delivered`, `denied:<code>` (the router refused the frame, e.g. `denied:intent_denied`) or
`not_routed` (the Host declares no `[[host.a2a_peers]]`). `prior_diagnoses` counts her earlier diagnoses of the
subject, across restarts. Nash receives the advisory over A2A and is not directable.

`task show` prints one JSON object, `{task_id, spirit_id, origin, state, result?, halt?, reason?, accepted_ns,
ended_ns?}`. `maosctl audit query` finds the task's own rows by its id: the accept row `task.<id>:accepted` and the
terminal row `task.<id>:<state>`. The `TaskAssign` and reply rows carry the id of the attempt (below).

| `state` | Meaning |
|---|---|
| `queued`, `running` | Waiting in the Spirit's queue, or its turn is in progress. |
| `completed` | The Spirit answered. `result` is that answer with secrets redacted, stored sealed with the task and written in the same commit as the state, the same bytes after a restart. |
| `halted` | The kernel recorded a halt on the Spirit while the task ran; `halt` is `{halt_id, state}` and no answer is shown. The task stays `halted` after the halt is resolved; how it was resolved is logged as `task.<id>:halt_resolved`. |
| `failed` | No answer; `reason` is one of `deadline_exceeded`, `session_ended`, `session_changed`, `no_answer`, `dispatch_refused`, `spirit_unloaded`, `spirit_quarantined`, `reply_unavailable`, `accept_audit_unavailable` (the accept row could not be written; nothing was delivered), `interrupted_effect_unknown` (see below), or, for Mira, `invalid_task` (the text is not a signal and no provider is bound), `inference_refused`, `memory_refused`, `halt_refused` or `extraction_abstained`. The set is closed: the store also writes `retry_exhausted`, `dispatch_evidence_unavailable`, `assertion_not_replayable`, `legacy_interrupted`, `erased` and `peer_origin_unsupported`, and a reason outside the set is shown as `dispatch_refused`. |
| `orphaned` | The Spirit crashed during the task; the kernel's `task.orphaned` row names it. |

**Refusals mint no task id.** `ask` exits 1 for each of: `spirit_not_loaded` (404), `spirit_not_running` (409; the
Spirit is Loaded, Paused or quarantined), `spirit_not_directable` (409; Nash or another native class, a `cli_wrapper` Worker or
a `maos run` single session, the form named), `invalid_task` (400; empty text), `host_stopping` (409) and a body
over 64 KiB (413). `task_queue_full` (409) exits **75**, as does a `--wait` that runs out: nothing was accepted,
retry. Other exits are the door's: 2 for a local id check, 69 for no daemon, 77 for a rejected bearer and 78 for
an uninitialised home.

**What a restart does.** A task is committed to the task store (a sealed SQLite file under `$MAOS_HOME/tasks/`)
before `ask` answers, together with its idempotency key, so a task the Host acknowledged is still there after a crash.
At the next start, before any request is taken:

- a task that was **queued and never started** is queued again and runs once;
- a task that was **running** with no attempt yet marked as dispatched is given a new attempt;
- a task whose attempt **may have been dispatched** is ended `failed` `interrupted_effect_unknown` and is not delivered
  again, because the Host cannot know whether its turn had an effect. The exception is a class you list in
  `[host.tasks].replay_safe_classes` whose runner declares it side-effect free (today only
  `native.mira.peer_signal`): it runs again, and after `max_dispatches` dispatches it ends `failed` `retry_exhausted`;
- a task that needed an SSO assertion is ended `failed` `assertion_not_replayable` without being delivered;
- a waiting task whose Spirit the Host did not load is ended `failed` `spirit_unloaded`. Recovery never reports
  `completed`: an answer exists only if it was committed before the stop;
- a task an older binary accepted is imported from the audit trail (its recorded outcome, else `failed`
  `legacy_interrupted`), and a task such a binary accepts after the upgrade is imported at the next start.

If the store cannot be opened the Host still starts: every `ask` is refused at once with the typed code
(`task_store_fenced`, `task_store_unavailable` or `task_seal_unavailable`) and nothing is queued. A store fenced after
an uncertain commit stays refused until an operator reviews it and clears the fence: stop the Host, read the task by its key (the commit may have succeeded although the ask was refused), then overwrite `$MAOS_HOME/tasks/task-store.fence` **in place** (do not delete or replace the file) with the two lines `maos.task-store.fence.v1` and `state=clear`, and start the Host. Only a root that serves a door or an A2A listener opens the store; `maos serve` waits 10 s for a previous daemon to release it and then exits 75 naming `task_store_locked`, and a `maos run` or `maos shell` started beside a daemon of the same home refuses asks `task_store_locked`. The re-run rule above is

**The audit trail of a task.** Each task has one acceptance row `task.<id>:accepted` in the Transparency Log, written once
after the store commit and before the task can be delivered, and one terminal row `task.<id>:<state>` after it ends
(`completed` included); neither holds the task text or the answer. A task is queued only once its acceptance row is
logged, so a task whose row could not be written is not delivered: if the append fails, or the log cannot say whether the
row exists, the ask is refused and the task ends `failed` `accept_audit_unavailable`. A task left accepted without its row
(a kill, or an end that could not be committed) is settled by the next start, which writes the missing rows (acceptance
rows first) before any request is taken. A permanent claim
(table `transparency_log_task_events`) makes each row once even after its log segment is sealed and expired; the claim
is deleted after the task's replay window, leaving the row `task.<id>:claims_retired`. Each dispatch of a task is an
attempt with an id of its own: that id, not the task's, is the `TaskAssign` frame id and the reply's correlation, and the
store's `dispatch_possible` marker, committed before the Spirit is called, is what says a dispatch may have happened (the
log is never asked). `[host.tasks].replay_safe_classes` (default empty) and `max_dispatches` (default 2) are read by
boot recovery.

**Bounds.** Each Spirit holds one running task and up to 32 queued; the Host holds at most 512 queued and running.
The door never waits on a Spirit: a full queue is refused at once. `task show` reads every task from the task store, and answers 503 with the store's code when it cannot read it. A finished task and its stored result are removed `result_retention_days` (default 30) after it ended; `maosctl forget --principal <actor>` erases the content of that actor's tasks sooner (`operator:single-bearer`, or an A2A peer's name). At `max_store_bytes` every ask is `task_store_full`. Back the store up with the log: stop the Host, run `maosctl backup create --dest <file>`, and keep the sealing key separately; a Host whose store and log were not restored together refuses to start (`task_store_out_of_step`).

**Limits you should know.** Only the bearer holder can ask, from this machine (loopback); the task text reaches
the Spirit raw, and the audit trail keeps only its length (and the answer's), never the text; delivery is at most once per attempt (a task that may have been dispatched when the
Host stopped is failed unless its class is listed as replay-safe); a retry of an `ask` with the same `--key` and text returns the original task, and a retry
with other text is refused as a conflict; an `ask` without a key that lost its answer can create a second task; and
`task show` shows what the store holds, not the audit trail. The release's claim boundaries B1 to B7 are in `RELEASE-HOLDS.md`.

## Agents and sessions

`maosctl agents` lists every Spirit the running Host holds; `maosctl agents show <id>` reads one Spirit's session
from what the Host already journaled. Both are authenticated reads through the loopback door (`GET /v1/agents`,
`GET /v1/spirits/<id>/session`). They write nothing, and polling them never grows the audit log.

```sh
maosctl agents                       # one line per Spirit, sorted by id, no header
maosctl agents show researcher       # the newest 50 rows of this boot, oldest first
maosctl agents show researcher --limit 500 --follow --interval 1000
```

`agents` prints eight tab-separated columns, `-` for an empty value; the id is always the first:

| Column | Source |
|---|---|
| `id`, `pid` | The scheduler's control block (the pid the audit trail journals). |
| `state` | The Spirit's lifecycle state. |
| `form` | `in-process`, `wasm`, `native` or `worker`, recorded when the Spirit was admitted; `unknown` for a pid no admission recorded. |
| `originator` | The Spirit that handed over its current task; `-` when idle. For a Worker, the Orchestrator that assigned it. |
| `task` | The first in-flight task id, `+N` when more are in flight; `-` when none. |
| `age` | Whole seconds (`41s`) since the Spirit's first audit row of this boot; `-` before it has one. |
| `spend` | `in/out` tokens summed from this boot's cost frames. Tokens only, no money. |

`agents show` prints the Spirit's current-boot rows, oldest first: the frames it emitted, the frames it received
(for example its `task.assign`), and the halt resolutions recorded against it. A row is `<rowid>`
(`a<n>` for an approval row), time as `seconds.millis`, kind, intent (at most 64 characters), the 8-character
frame id, `from->to`, origin and a typed summary (halt: `record`, `halt_id`, `tag`; cost: the token counts;
approval: the decision and the resolution kind). **Never printed:** payload bytes, a halt's Spirit-supplied
`derived_from`, and the text an operator typed when resolving a halt. `maosctl audit query --spirit <id>` prints
full rows when you need them, and reads the store directly.

`--follow` polls with a cursor of what it printed (`--interval` is in milliseconds, default 1000, floor 100). It
exits 0, saying why on stderr, when the id stops resolving or its boot or pid changes (the Spirit was unloaded or
reloaded, or the Host restarted); it exits 69 when the daemon becomes unreachable. Other exits are the door's: 1
for an unknown id, 2 for a local id or `--limit` check, 75 for an unreadable audit store, 77 for a rejected
bearer and 78 for an uninitialised home. Rows of an earlier boot of the same id are not shown; use
`maosctl audit query --spirit <id> --all-boots`.

## Run as a service

The deb and the rpm install `/usr/lib/systemd/system/maos.service` and a `maos` system account (home
`/var/lib/maos`, created by `sysusers.d` on the deb and a `%pre` scriptlet on the rpm). Neither package enables
or starts the unit. They ship an example Host file at `/usr/share/doc/maos/examples/host.toml`, not at
`/etc/maos/host.toml`; you write that file:

```sh
sudo install -d /etc/maos
sudo cp /usr/share/doc/maos/examples/host.toml /etc/maos/host.toml   # then declare your cast
sudo systemctl enable --now maos
```

The unit runs as `maos` with `MAOS_HOME=/var/lib/maos`. Before each start it runs `maos init --plain`, the one
minter of the operator door config (`control.json`); `init` is idempotent. It then runs `maos serve --config
/etc/maos/host.toml`. A missing or invalid file is the typed refusal of the previous section (exit 78),
visible in `systemctl status maos`; the unit does not restart on 78, because restarting cannot fix the file,
and restarts on any other failure. `systemctl stop maos` sends SIGTERM and the Host drains; systemd waits up
to `TimeoutStopSec=30`.

**Known limit.** A local Worker that never exits is not joined with a bound at shutdown
(`RELEASE-HOLDS.md` row 11, open). systemd kills the Host at `TimeoutStopSec` and the unit ends `failed`.

### `maosctl status`

`maosctl status` is one authenticated read of `GET /v1/daemon` with the `control.json` bearer, and prints
one line: `pid=<pid> version=<version> spirits=<n> audit_store_writable=<true|false>`. It must run as the
Host's user, because `control.json` is refused when another uid owns it:

```sh
sudo -u maos env MAOS_HOME=/var/lib/maos maosctl status
```

| Exit | Meaning |
|---|---|
| 0 | The daemon answers and its audit store is writable. |
| 74 | The daemon answers and its audit store is not writable. |
| 69 | The daemon is unreachable. |
| 77 | The operator bearer was rejected. |
| 78 | The home is not initialised. |

Writable means a separate connection to the live audit store takes a write lock (`BEGIN IMMEDIATE`, then
rollback) within 3 seconds, and the capability audit channel is open. The probe writes no row. A held lock
reads as not writable, so a liveness probe should tolerate one 74 before restarting the Host. No route is
added and none is unauthenticated: `/v1/daemon` gains the key `audit_store_writable` and keeps every other key.

## Run in a container

The image holds `maos`, `maosctl`, `maos-wasm-runner`, the in-tree Spirit manifests and a default Host file
(`/usr/share/maos/host.toml`: nash and observer, no provider key needed). Pull a tagged image from the GitHub
registry and verify its signature first (see [Install](/install/#container)):

```sh
cosign verify --certificate-identity <release-workflow-identity> \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com ghcr.io/<owner>/maos@sha256:<digest>
```

**Compose.** `packaging/compose/compose.yaml` runs a one-shot `init` (`maos init --plain`) and then `maos serve
--config /etc/maos/host.toml` on the named volume `maos-home` at `/var/lib/maos`, with `restart:
unless-stopped`, a 30 s stop grace period and the healthcheck `maosctl status`:

```sh
MAOS_IMAGE=ghcr.io/<owner>/maos:<tag> docker compose -f packaging/compose/compose.yaml up -d
docker compose -f packaging/compose/compose.yaml exec maos /usr/local/bin/maosctl agents
```

After `docker compose restart maos` the same cast is read back, and the home survives `docker compose down`
(do not pass `-v`). Edit `packaging/compose/host.toml` to change the cast. Provider keys pass through from the
shell (`MAOS_ANTHROPIC_API_KEY`, ...) only when set.

**Helm.** `packaging/helm/maos` deploys a one-replica StatefulSet with a PersistentVolumeClaim at
`/var/lib/maos`, the Host file from `.Values.hostToml` (a ConfigMap mounted read-only at `/etc/maos`) and
secrets from `.Values.secrets` or `.Values.existingSecret` as `MAOS_*` environment variables. An init
container runs `maos init --plain`; readiness and liveness are `exec: maosctl status`:

```sh
helm install maos packaging/helm/maos --set image.tag=<tag>
kubectl exec maos-0 -c maos -- /usr/local/bin/maosctl status
```

The root filesystem is read-only, the pod runs as uid/gid 65532 with every capability dropped, and
`HOME=/var/lib/maos` puts every data root on the volume.

**The door never leaves loopback.** Neither deployment publishes a port or renders a Service. A `door_bind`
that is not loopback is the typed refusal (exit 78) of the previous section, and an HTTP probe cannot reach
the door, which is why the probe is an exec of `maosctl status`.

**Footprint (NFR-Ops-14, proposed bounds, operator unconfirmed).** The per-PR `container-build` job asserts the
amd64 image size <= 140,022,361 B and the default cast's idle memory <= 50,000,000 B (container cgroup
`memory.current`, 60 s after `maosctl status` = 0). Each run prints what it measured; the bounds are the
measurement plus 10 % and live in `tests/integration/image-size-limit` and `tests/integration/idle-memory-limit`.
The image-size bound was raised on 2026-12-20 from 140,022,361 B to 154,360,178 B (measured 140,327,435 B plus 10 %): the final-scope code growth of the MAOS initiative added about 305 KB; operator-approved.
It was raised again on 2026-12-23 to 179,721,549 B (measured 163,383,227 B plus 10 %): `maos verify --offline` now links the WebAssembly compiler into `maos` for its launch-parity exercise, plus the other epic-35 growth; operator-approved. The attribution is in `docs/release/binary-size-attribution.md`.

**T3 Workers are not supported in a container or pod.** They need a rootless container runtime (the detector
probes `/usr/bin/podman`), which neither provides by default; neither deployment mounts a container socket or
requests privilege to work around it. Run T3 Workers on a host install.

## Operate

The kernel composition root lives in `crates/maos-bin`. Operational surfaces — the transparency log, capability mediation, sandbox tiers, ComplianceClaim admission, the registry, and yank propagation — are documented in the reference guides:

- [Deployment Topology](/deploy/) — air-gap, backup/restore, release signing
- [Troubleshooting](/troubleshoot/) — every error code with cause and remediation
- [ABI Stability](https://github.com/lunarpulse/maos/blob/main/STABILITY.md) — the v1.0 ABI compatibility matrix

### Cost attribution

`maosctl audit cost-reconcile --month YYYY-MM --format ndjson --pricing xtask/provider-pricing.toml`
groups Inference Port token usage by task, principal, attribution source, Spirit,
provider and model. Plain output is also available. The report is observability,
not an invoice. Provider usage returned to a Worker through its egress proxy is
recorded per Worker (by PID and task) as raw token counts, priced at read time. When a
reply's usage cannot be read (missing, invalid, compressed, too large, interrupted or
refused by the provider) the row shows a `usage_unknown` count instead of tokens: that
spend is unknown, not zero, and is not in the totals. The report itself enforces nothing:
a Worker's budget is enforced at its egress proxy, as described next.

### Budgets on a CLI Worker

A CLI Worker is budgeted by its `[cli_wrapper] class_name`: when the budget policy has an
entry for that name (any limit, zero included), the Worker's proxy holds its provider spend to
that entry. A Worker with no entry (under the default `budget_refusal = warn`) and every
schema-1 Worker are metered as before and never held; under `refuse` a Worker with no entry
does not start. Enforcement covers `POST` requests to the provider endpoints the daemon meters
(`api.anthropic.com` and `api.openai.com` by default).

For each such request the proxy checks, before it connects to the provider: the route is a
priced inference route (`/v1/messages`, `/v1/chat/completions` or `/v1/responses`;
Anthropic's `/v1/messages/count_tokens` passes free), the request's `model` is exactly the
model the Worker's grant binds for that provider, the policy has a price row for it, the body
fits the row's `max_input_tokens`, the request carries an output cap (`max_tokens`,
`max_completion_tokens` or `max_output_tokens`, by route) or the row pins one, it asks for one
completion (`n` at most 1), and the worst case `price(max_input_tokens, cap)` is within
`max_attempt_micro_usd`. The attempt is then reserved in the same ledger, window and limits as
a router call. A refused request is answered **HTTP 503 with the code as the body**, no byte
reaches the provider, and a `sandbox.block.egress.<destination>` row records the code
(`budget_route_unpriced`, `budget_model_unbound`, `budget_unpriced`, `budget_liability`,
`budget_zero`, `budget_halted`, `budget_epoch_closed`, `budget_admissions`,
`budget_outstanding`, `budget_unavailable` and the other router codes); a journal failure is
answered 502. The proxy never rewrites a request.

- **`max_output_tokens`.** A price row may carry `"max_output_tokens": N` (1 to 100,000,000).
  A Worker request with no output cap is reserved at that ceiling and forwarded unchanged; a
  request with no cap and a row without the field is refused `budget_liability`. The field
  bounds new reservations only: it is not part of the price book identity, so adding it
  mid-month does not refuse the current window, and the router never reads it. Pin it at or
  above the provider's own default so a request with no cap cannot settle above its reservation.
- **`[grant.egress_models]` is required for a budgeted Worker.** The Worker's grant must bind
  its model for each provider it calls (one model per provider, and exactly one grant naming the
  Worker's command), and its requests must send exactly that model string: an alias or dated id
  differs, and a CLI that calls a second (for example a smaller) model has that call refused.
  Without a binding every call to that provider is refused `budget_model_unbound`, and the Host
  prints one `maos: warn:` line at the Worker's spawn naming the class and the provider.
- **Refused as unpriceable.** The reservation assumes the body bounds the input the provider
  bills, so a request is refused `budget_route_unpriced` when it names input the provider reads
  itself or a feature the provider runs and bills apart: `previous_response_id`, `conversation`,
  `file_id`, `file_url`, `container`, `mcp_servers`, `web_search_options`, Gemini `fileData`,
  `file_uri` and `fileUri`, an `image_url` that is not an inline `data:` URI, a `source` of
  `"type":"url"`, a stored-prompt object under `prompt`, and any entry of the top-level `tools`
  array that is not a plain function tool (OpenAI chat `function`; OpenAI responses `function`
  or `custom`; Anthropic no `type` or `custom`). These keys are refused at any depth outside
  `tools`, so a tool call's own arguments that happen to use such a key name are refused too.
  Inline base64 images and files are bounded by the body and stay allowed. A Worker that sends
  remote image URLs, chains by response id, or enables hosted web search or code execution is
  refused until it stops; a request that repeats any top-level key is refused `budget_liability`.
- **Settlement.** A completed call is settled at the usage its reply reports (Anthropic cache
  creation and cache read input at the row's input rate). A reply whose usage cannot be read
  stays charged at its reservation. Carry the dearest rate that can apply in the price row.
- **After a breach.** When a reconciliation tick finds a subject's spend above its limit, its
  Workers' calls are refused `budget_halted` at the proxy; no kernel deny is published for a
  Worker subject. A limit edit takes effect at the next boot.
- **Where it does not apply.** Worker CLI egress is not budget-enforced for a Worker the policy
  does not name (under `budget_refusal = warn`) or for a schema-1 Worker: its spend is metered
  and reported, never held. Nor for a non-`POST` request, a destination that is not a metered
  provider, or a provider the daemon did not bind. See
  `RELEASE-HOLDS.md` row 35-5.a. `maos verify --offline` leg `claim.hole3.metering` re-derives
  the refusals; on a Host left on `warn` its evidence says so.

`session_principal` means an operator-bound boot session principal, not an
authenticated end user; `write_target_proxy` is a pid-keyed, lifetime-cumulative
reverse lookup influenced by the Spirit's writes, not a session authority.
Ambiguous and unattributed results remain `host-unallocated`. An absent `task: none`
is displayed as `none (schema 1)` (legacy frame) or `none (schema 2)` (field
absent); the latter alone cannot prove whether a scope was bound. Plain output
escapes backslashes, control and bidirectional-format characters and truncates
each field to its first 256 input characters (escapes can make the printed field
longer); NDJSON is not escaped. A provider/model without a pricing entry is
priced at 0 with a Warnings line.
The root binds one task per shell turn (`shell.turn:<id>`), per Butler,
Orchestrator or Researcher seam pass (`<spirit>.pass:<id>`) and for the one-shot
hello run (`hello-spirit.run:<id>`), and, when `MAOS_SESSION_PRINCIPAL` is set at
boot, that session principal; such frames are schema 2 with `task_ref` and
`attribution_source: session_principal`. A malformed value (a `:`, a control,
invisible or bidirectional-format character, or more than 128 bytes) refuses the boot;
unset or blank binds none and the write-target proxy attributes, tagged
`write_target_proxy`. Identity text the Transparency Log redactor would rewrite (a
32-hex run or a credential-shaped prefix) or that needs a JSON escape is journaled as
`x:` plus colon-delimited hex; the report and `forget` read it by its decoded value.
Frames written before 20-14 stay schema 1.

In the JSON report, `per_spirit_attributable_fraction` has one entry per
boot-local Spirit, keyed `<boot_nonce>:<pid>` (both unsigned decimal, for example
`"12:7"`); entries from different boots never merge.

`maosctl forget <principal>` erases the principal from cost frames too: it
replaces matching principal, task, session-principal, provider and model values
with `[REDACTED]` (whole-token matches; keys, schema tags and token counts stay),
so a redacted model or provider is priced as unpriced afterwards. A principal id
equal to a real provider or model name therefore erases that value in every frame
that carries it. Kernel governance receipts that quote the principal are
value-scrubbed the same way, while governance event tags, ratification statuses
and manifest fingerprints are kept. Known limits: matching is exact and
case-sensitive (case variants such as `ALICE@x`, zero-width infixes and homoglyphs
of a principal id are not found, and the forget is still reported complete), and
Spirit-name columns (`from_spirit_id`, `to_spirit_id`, recipients) are not erased.

NFR-Cost-1's per-Spirit, task and principal dimensions concern token spend;
CPU time and storage I/O are planned for v1.1 (ADR-046 R6). The ≥98% aggregate
invoice reconciliation is an operational check, not a synthetic test or proof
of per-principal billing accuracy.

## Air-gapped install

For network-isolated environments, see the [Air-Gap Deployment Runbook](/deploy/air-gap-deployment) and the `maosctl install --source` offline import path.
