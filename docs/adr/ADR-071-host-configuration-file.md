---
Status: PROPOSED — Story 22-1 (`22-1-host-config-and-standing-cast`), decisions D-22-1-01…10 taken at the recommended answers, operator not yet confirmed. The branch merges only after the `v1.0.0` GA tag.
Gate: `cargo test -p maos-bin --test host_config_22_1 --test region_reconcile_22_1`; `cargo test -p maos-domain --test data_root_22_1`; `cargo test -p xtask check_env_contract`; `cargo run -p xtask -- check-env-contract`
Decided: 2026-11-23
Accepted-in-PR: pending — Story 22-1
Revisits: ADR-067 (adds locations to the purge enumeration; the legacy leg stays); ADR-062 (the door is unchanged; the `home`/`door_bind` keys feed the same `MAOS_HOME` and `MAOS_OPERATOR_HTTP_BIND` names)
Supersedes: nothing
---

# ADR-071 — The Host configuration file

## Context

A long-lived Host was started from the command line and the environment, plus two older files
(`~/.config/maos/operator.toml` and `<home>/config.toml`). The standing set of Spirits was whatever the
installed-registry inventory and a `maos run` topology happened to name. Four stores resolved their
root four ways (memory: XDG then `$HOME/.local/share`; registry and yank cursor: `$HOME/.local/share`
only; migration plans: `MAOS_HOME` only). The env gate `check-env-contract` read only `crates/maos-bin/src`
and saw no read made through a `const` name, so `MAOS_REGION_HOME` and `MAOS_OPERATOR_HTTP_ENDPOINT`
were unregistered.

## Decision

1. **One file, one verb.** `maos serve --config <host.toml>` boots a Host from one TOML file. `serve` is a
   row of `VERBS` (network build). `maos run` is unchanged: it reads no Host file and keeps its empty
   installed list.
2. **The cast is the file's list** (D-22-1-03 A). `[[host.spirits]]` entries take the keys of
   `[[topology.spirits]]` (`manifest`, with `path` as an alias) plus `installed = "<name>"` for a
   registry-installed Spirit. A `host` key is refused (a cross-host target is not a cast member).
   Manifest members are fed to the existing topology loader; installed members to `InstalledSpirits::boot`.
   There is no restore mechanism: a restart brings the same cast back because the file names it. Installed
   Spirits the file does not list, and Spirits added with `maosctl load`, do not boot.
3. **Keys, and the names they map to** (D-22-1-04 A): `home` → `MAOS_HOME`, `door_bind` →
   `MAOS_OPERATOR_HTTP_BIND`, `region` → `MAOS_REGION_HOME`, `crypto_provider` → `MAOS_CRYPTO_PROVIDER`,
   `inference_mode` → `MAOS_INFERENCE_MODE`. The table is `host_config::HOST_SETTINGS`; every name is
   registered in `env_contract.rs`. Other variables stay env-only. A set environment name overrides its key for
   the process; a key fills only an unset name; the environment never stands in for a missing or invalid
   file.
4. **Refusals are typed and stable** (AC3): `host_config_missing`, `host_config_parse` (a TOML error or an
   unknown key, via `deny_unknown_fields`), `host_config_cast_entry`, `host_config_cast_host_key`,
   `host_config_setting`, `host_config_older_file_disagrees`, `host_config_installed_missing` and
   `host_config_installed_refused`. Each exits 78 before any store opens and before any Spirit loads. A
   cast manifest that parses but fails admission later is refused by the topology loader's admission
   gates, which tear down the members already loaded.
5. **Older files** (D-22-1-05 A). `operator.toml` `[region]` and the provider recorded in
   `<home>/config.toml` (default `ring`) are still read for keys the Host file omits. If one disagrees
   with a key the Host file sets, the boot is refused: "Disagreement is a boot error, never a warning."
6. **Region axis** (D-22-1-09 A; closes `deferred-work.md:926-935` and register row D4a). The cohort boot
   (`reconcile_transport_identity_with_manifest`, axis (e)) compares the value that stamps rows — the one
   passed to `.with_home_region` via `host_config::stamped_home_region()`, the kernel reader's result,
   which `serve` feeds from the `region` key — with the signed `TeamEntry.region` of this host's team.
   Pinning off passes; a set region with no signed team, or a mismatch, refuses
   (`cross_team_crossing::reconcile_home_region_with_manifest`). The kernel reader is untouched.
7. **`MAOS_REGION_HOME` is registered** (D-22-1-06 A) as `UserFacing` with an integrity note in
   `run-maos.md` (D-22-1-07 B). `check-env-contract` now scans every product crate and spirit under
   `crates/` and `spirits/` (xtask is harness; D-22-1-08 B), derived from `--maos-bin-dir` so the CI
   invocation is unchanged, and detects `const`/`static` `&str` names shaped `MAOS_*`.
8. **One data-root precedence** (D-22-1-10 A), `maos_domain::data_root`: an explicitly set `MAOS_HOME`,
   then `$XDG_DATA_HOME/maos`, then the legacy `$HOME/.local/share/maos` (`/var/lib/maos` when neither XDG
   nor HOME is set). A store (`memory`, `registry`, `registry/yank_cursor.json`, `upgrade-plans`) lives
   under the highest root that already holds it, else under the highest root. Data in a lower root is read in
   place; nothing is moved. Per-store overrides (`MAOS_MEMORY_ROOT`, `MAOS_REGISTRY_YANK_CURSOR_PATH`) stay
   above all roots. Both memory resolvers move together. `maos purge` enumerates every location a resolver
   can return; ADR-067's legacy leg stays.
9. **Read-back** (D-22-1-02 B). `maosctl agents` prints `<spirit_id>\t<lifecycle_state>` from
   `GET /v1/daemon`; Story 22-5 extends it.

## Consequences

- The kernel is untouched; kernel-core and its envelope do not move.
- `std::env::set_var` applies the overlay once, at the top of `serve`, before the crypto provider, stores or any
  Spirit is selected.
- An existing home whose registry sits under `$HOME/.local/share/maos` keeps working without a move. A home that
  sets `MAOS_HOME` and has no data yet now keeps the registry and memory under `$MAOS_HOME`.

## Amendment — Story 22-8

Amended 2026-11-23 by Story `22-8-always-on-scene` (decision D-22-8-07 A), in the same change as the code it
governs.

- **`[[host.a2a_peers]]`** declares the operator's ADR-012 typed-intent consent between cast members:
  `spirit` (a loaded member's `[class].name`), `send_allowlist` and `accept_allowlist` (typed intents; absent
  or empty admits nothing). It is a table like `spirits`, so it carries no `MAOS_*` name (§2-§3); the Host
  forwards it verbatim as `[[topology.a2a_peers]]`, the same table a topology file declares, which refuses
  unknown keys, a spirit named twice and an empty intent (`host_config_a2a_peer`, exit 78, for a Host file;
  a peer that names no loaded member refuses the topology load).
- **Semantics.** A frame from `S` to `R` is admitted only if `S`'s `send_allowlist` and `R`'s
  `accept_allowlist` both name its typed intent. The loader builds one in-process router per Host with one
  pair of router peer entries per ordered pair of declared peers, so the two lists read as written; the
  router's full chain runs on every frame (TOFU pin over synthetic per-edge fingerprints, consent granter and
  expiry, accept allowlist) and the accept-allowlist deny writes a typed `ConsentRupture` row before it
  refuses. No `a2a_peers` builds no router.
- **Mira and Nash.** Mira routes her read-only advisory with the intent
  `diagnosis-handoff:read-only-evidence`; Nash's intake consumer journals each admitted frame at his pid
  before he architects, then journals the proposal row correlated to the advisory's frame id. Mira's task
  answer says `advisory: "delivered"` or `"denied:<code>"`.

## Amendment — Story 23-5

`[host.a2a]` enables the separate A2A v1.0 listener (ADR-073). Set `bind`,
`public_url`, `tls_cert`, and `tls_key`. Give each directable Spirit one public
alias via `[[host.a2a.expose]]` (`spirit`, `alias`). For each `[[host.a2a.peer]]`,
set `name`, either `issuer` plus `subject` or `cert_fingerprint`, and the
granted `intents` per alias. Bearers default to the individual interface URL
as audience; `audience` can pin a different one. The optional `jwks` map pins
a local static JWKS file per admitted issuer; otherwise discovery applies.

`[[host.a2a.outbound]]` names an operator-only outgoing peer (`name`,
`card_url`, public JWK table `key`, and optional `bearer_file`). Private
outbound addresses require `outbound_allow_private = true`. Credential paths
resolve relative to the Host file. A2A introduces no environment variables.

A `[host.a2a]` table that holds only `[[host.a2a.outbound]]` entries (and, optionally,
`outbound_allow_private`) is valid and opens no listener: the operator door sends and polls, and
the Host binds no A2A socket and writes no card key. Any inbound key (`bind`, `public_url`,
`tls_cert`, `tls_key`, `audience`, `expose`, `peer`, `jwks`) makes it a listener table, and then
every listener rule above applies.

Every effective listener audience must differ from the operator door's SSO audience (`MAOS_SSO_AUDIENCE`,
a trailing `/` ignored): the configured `audience`, else the interface URL of every exposed alias.
Equal values are refused at boot with `host_config_a2a`, since with a
shared identity provider a door assertion would otherwise authenticate at the A2A port.

A `bearer_file` must be a regular file, not a symlink, with no group or other mode bit (`0600`),
and at most 4,096 bytes of UTF-8 text; its trailing newline is trimmed and an empty file is
refused. Any other shape is refused at boot with `host_config_a2a`, naming the path and never the
content.

`[host.a2a.limits]` is optional, and so is every key in it. A key that is absent takes its
default; an unknown key is refused. Every count is an integer from 1 to 1,000,000 (0 and larger
values are refused at boot with `host_config_a2a`), except where a row says otherwise.

| Key | Unit | Default | Bound |
| --- | --- | --- | --- |
| `connections` | TLS connections open at once, Host-wide; the next is closed unanswered | 64 | 1..=1,000,000 |
| `peer_in_flight` | requests of one authenticated peer being served at once; the next is refused 429 (`-31002`, `Retry-After: 1`) | 4 | 1..=1,000,000 |
| `rate_per_sec` | sustained requests per second per authenticated peer (token bucket refill) | 10 | 1..=1,000,000 |
| `rate_burst` | token-bucket capacity per peer, in requests | 20 | 1..=1,000,000 |
| `blocking_wait_secs` | seconds a blocking `SendMessage` waits for its task before answering with the task in its current state | 60 | 1..=3,600 |
| `peer_blocking` | blocking `SendMessage` calls one peer may hold at once; the next is refused `-31002` | 2 | 1..=1,000,000 |
| `peer_queued` | queued and running directed tasks one peer may hold | 8 | 1..=16 (half of one Spirit's 32 queue slots), and not above `host_queued` |
| `host_queued` | queued and running directed tasks of origin `a2a`, Host-wide | 128 | 1..=256 (half of the Host's 512 task slots, so the operator's door always has room) |

A value outside its bound, or `peer_queued` above `host_queued`, is refused at boot with
`host_config_a2a`, naming the key and never a secret.

## Amendment — Epic 35, story 35.1 (the shape)

Amended 2026-12-20 by `pch/35.1` (E35 C-2, AD-17), in the same change as the code it governs.

- **Every setting declares what its absence means.** `HOST_SETTINGS` rows are `(key, env name, absent class)`.
  The classes are `closed` (a security setting whose absence leaves the guarded capability off or refusing),
  `default(<value>)` (an operational setting with a documented default that opens no control) and `warn`. `warn`
  is allowed only for `budget_refusal` (the v1.2.0 budget exception, added by the story that adds that key).
  A unit test in `host_config.rs` fails when a key has no class, when any key other than `budget_refusal` is
  `warn`, and when a key named by a `switch` in `docs/controls/failure-modes.toml` is neither `closed` nor
  `budget_refusal`. Existing keys: `home`, `region`, `crypto_provider`, `inference_mode` and the three
  `audit_*` keys are `default`; `door_bind` is `closed` (absent, the door takes its loopback default).
- **List values** are TOML arrays of strings. An element containing `,` (the environment form splits on commas)
  is refused at load with `host_config_setting`, as are an empty array and an empty element; the array is then
  joined with `,` into its environment name. Tables carry no environment name and apply to `maos serve` only.
- **One effective view.** `HostConfig::effective_settings` resolves every `MAOS_*` name once: a set variable,
  else the key. `maos serve` applies the overlay it is built from; `maos verify --offline --config <host.toml>`
  hands the view, read-only, to the legs. `maos verify` without `--config` sees the environment alone. A Host
  file that fails `HostConfig::load` is refused there with exit 78; the older-file reconciliation
  (`reconcile_older_files`) runs only at `serve` boot.
- **`budget_policy_file`** (path, `closed`) → `MAOS_BUDGET_POLICY_FILE`. Absent: no policy, so no Spirit has a
  budget entry. An empty path is refused at load. The policy stays a JSON file read through
  `read_installer_file`, so its protection (trusted owner, no symlink, no group or world write, size bound) is
  unchanged; a relative path resolves from the Host file's directory.
- **`sso_issuers`** (list, `closed`) → `MAOS_SSO_ISSUERS`; **`sso_audience`** (`closed`) → `MAOS_SSO_AUDIENCE`.
  Required whenever any `sso_*` key is set.
- **`sso_jwks_file`** (path, `closed`) → `MAOS_SSO_JWKS`. The file is read at load (at most 64 KiB, UTF-8, valid
  JSON) and its JSON is placed in `MAOS_SSO_JWKS`; a set `MAOS_SSO_JWKS` wins. The verifier's own rules stay
  the authority on the key set.
- **`sso_discovery_issuer`** (`closed`) → `MAOS_SSO_DISCOVERY_ISSUER`. Exclusive with `sso_jwks_file`.
- **`sso_algs`** (list, `default(RS256,ES256)`) → `MAOS_SSO_ALGS`.
- **`sso_jwks_ttl_secs`** and **`sso_jwks_min_refresh_secs`** (`default`: the verifier's existing values) →
  `MAOS_SSO_JWKS_TTL_SECS` and `MAOS_SSO_JWKS_MIN_REFRESH_SECS`; whole seconds, discovery only.
- **SSO modes.** No `sso_*` key set: SSO is off and the Host file says nothing about it. Otherwise, over the
  effective values (a set variable counts as its key), exactly one of static (`sso_jwks_file`, issuers,
  audience) or discovery (`sso_discovery_issuer`, issuers, audience); a tuning knob without discovery, both
  key sources, or a missing issuers/audience/key source refuses the boot with `host_config_setting`, exit 78,
  before any store opens.
- **Unchanged.** Every existing `MAOS_*` name keeps its meaning; `maos run` reads no Host file; a set variable
  beats its key.

## Amendment — Epic 35, story 35.4 (`budget_refusal`)

Amended 2026-12-21 by `pch/35.4` (E35 C-2, C-4, SQ-4), in the same change as the code it governs.

- **`budget_refusal`** (`warn` or `refuse`; absent class `warn`) → `MAOS_BUDGET_REFUSAL`. It is the one setting whose
  absence means `warn` (the exception AD-17 reserves for it): in v1.2.0 a Spirit or Worker with no budget policy
  entry starts with one `budget.<subject>:unbudgeted` log row and one stderr line; the release after v1.2.0 makes the
  absent class `closed` (refuse by default) and re-pins the unit test in `host_config.rs` that holds `warn` as the
  v1.2.0 default. `refuse` makes the same Spirit or Worker refused `budget_absent` at start and at a router
  attempt. [ADR-074](ADR-074-budget-precondition-to-start.md) carries the decision.
- **Refusals at boot.** A value other than `warn` or `refuse`, an empty string (key or variable), or `refuse` with
  no budget policy file refuses `maos serve` with `host_config_setting`, exit 78, before any store opens. `maos run`
  reads no Host file: it reaches the switch through `MAOS_BUDGET_REFUSAL` and refuses the same values before any
  Spirit starts. A set variable beats the key.

## Amendment — Epic 35, story 35.6 (`publisher_pins_file`)

Amended 2026-12-21 by `pch/35.6` (E35 C-2, C-6, AD-22), in the same change as the code it governs.

- **`publisher_pins_file`** (path, `closed`) → `MAOS_PUBLISHER_PINS_FILE`. Absent: no installed Spirit is
  anchored, so each is refused `installed_publisher_unanchored` at boot. An empty path is refused at load with
  `host_config_setting`; a relative path resolves from the Host file's directory; a set variable beats the key.
  `failure-modes.toml` carries it as the `switch` of the `installed_publisher_pin` row.
- **Reader and protection.** The file is read once per boot, before any store or installed Spirit, through
  `operator_trust::read_installer_file` with a 262,144-byte bound (trusted owner and ancestors, no symlink, no
  group or world write). `maos serve` and `maos shell` resolve it in the same place as the budget gate.
- **Codes.** `publisher_pins_unprotected` (not protected, or over the bound) and `publisher_pins_invalid` (missing,
  unreadable, bad JSON, an unknown field, `version` other than 1, `kind` other than `spirit`, `algorithm` other
  than `ed25519`, a `public_key` that is not 32 bytes of hex, a repeated entry or key, an entry with no key). Under
  `maos serve` the refusal is `host_config_setting`, exit 78, the `publisher_pins_*` code first in the text; under
  `maos shell` the boot error carries the same code. Per Spirit: `installed_publisher_unanchored` (no entry) and
  `installed_publisher_mismatch` (key not in the entry); under `serve` a refused cast member refuses the Host
  (`host_config_installed_refused`).
- **Port.** `maos_domain::publisher_trust::PublisherTrustPort` (`keys`, `check`); `maos-bin/src/publisher_trust.rs`
  implements it from the file. The registry-root ledger `installed-pins.json` keeps its install-time role and is no
  longer read at boot.
- **Unchanged.** Every existing `MAOS_*` name keeps its meaning; `maos run` boots no installed Spirit.

## Amendment — Epic 35, story 35.2 (`outbound_private`)

Amended 2026-12-21 by `pch/35.2` (E35 C-2, C-3, AD-18), in the same change as the code it governs.

- **`outbound_private`** (list, `closed`) → `MAOS_OUTBOUND_PRIVATE`. Each element is
  `<class>=<scheme>://<host>:<port>` and declares that this one endpoint of this one class may answer a private or
  loopback address. Absent: nothing is declared and every outbound HTTP class admits public https only. A set
  variable beats the key (the environment form is the same elements joined with `,`).
- **Form.** The class is one of `provider`, `registry`, `mcp`, `kms`, `push`, `otlp`, `a2a`, `oidc`, `siem`,
  `cohort`, `worker_egress`. The scheme is `http` or `https`; the port is explicit (a scheme default written out
  counts); a path, query, userinfo or fragment is refused. `http` is declarable only to a literal loopback address
  (`127.0.0.1`, `[::1]`); `localhost` is a name, so `http://localhost:11434` is refused and
  `http://127.0.0.1:11434` is the form. A repeated element is one declaration.
- **What it admits.** Exactly that scheme, host and port in exactly that class: private and loopback answers (a
  mixed public-and-private answer included) and, for a loopback literal, plain `http`. A declaration for another
  port, scheme, host or class admits nothing. A link-local or reserved answer stays refused when declared. The
  `siem`, `cohort` and `worker_egress` declarations parse now and take effect when story 35.3 moves those raw
  streams under the same policy.
- **Equivalent flags.** `MAOS_MCP_<S>_ALLOW_PRIVATE`, `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE`, `MAOS_OTLP_ALLOW_PRIVATE`,
  `MAOS_KMS_ALLOW_PRIVATE`, `[host.a2a] outbound_allow_private` and the registry's `development_http` keep what
  they admit. A flag and a declaration add up; neither narrows the other.
- **Refusals at boot.** An unknown class, a missing port, a path, query, userinfo or fragment, another scheme,
  `http` to a name or a non-loopback address, an empty element, or an empty value refuses `maos serve` with
  `host_config_setting`, exit 78, before any store opens, in the Host file (`outbound_private: element N: <rule>`)
  and in `MAOS_OUTBOUND_PRIVATE` alike. `maos run` reads no Host file: it reaches the declarations through the
  variable and refuses the same values with an error naming `MAOS_OUTBOUND_PRIVATE` before any Spirit starts. The
  text names the element's position and the rule and never the element, because a URL may carry credentials.
- **Resolved once.** The declarations are read once per boot, in the place the budget gate and the publisher pins
  are, and handed to the outbound factory (`crates/maos-bin/src/outbound_io.rs`).
- **Providers.** Every provider request (Anthropic, OpenAI, Gemini, Kimi, Ollama) goes through the factory in class
  `provider`; a private or loopback provider endpoint answers only when declared. **The Ollama default changes from
  `http://localhost:11434` to `http://127.0.0.1:11434`** (a name over plain `http` is never admitted). It is reachable
  only with `provider=http://127.0.0.1:11434` declared; undeclared, the default Ollama driver is not registered and
  the boot writes one `provider_endpoint_undeclared` row and one stderr line naming the declaration. An explicit
  `MAOS_OLLAMA_URL` is registered as before and judged per request (`http://localhost:11434` is refused
  `outbound_http_refused`). A `provider_endpoint_pin` is the SHA-256 of the exact base-URL bytes, so a pin computed
  from the old default no longer matches (`endpoint_pin_mismatch`); recompute it from the new URL.
  `maos eval collect` builds its providers through the same factory and reads `MAOS_OUTBOUND_PRIVATE`: its Ollama
  endpoint must be declared as well as equal to the literal default.
- **MCP.** Every MCP server's HTTP goes through the factory in class `mcp`, the Researcher's servers (`web`,
  `arxiv`, `github`, `citation-graph`) as well as Butler's (`calendar`, `slack`, `linear`, `figma`). **The
  Researcher's servers were not policed before: a private or loopback address literal in `MAOS_MCP_<S>_URI` now
  refuses the boot (`mcp_static_uri_refused`), and a name that resolves to one is refused on each request
  (`outbound_private_refused`, `outbound_loopback_refused`), unless the endpoint is declared** (`mcp=<scheme>://<host>:<port>`)
  **or `MAOS_MCP_<S>_ALLOW_PRIVATE=1` is set.** An OAuth server's issuer, its resource-metadata document and its token endpoint are class `mcp` too, each
  judged on its own endpoint. **Plain `http` to a loopback literal is no longer admitted without the flag or a
  declaration** (it was, for a static server's resource and for an OAuth pair of loopback literals, whatever was
  set); with `MAOS_MCP_<S>_ALLOW_PRIVATE` or `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE` set the same endpoints answer as before.
  The OAuth endpoints and `MAOS_MCP_<S>_URI` values are listed by `configured_endpoints`.
- **Registry.** The Host's registry client (`MAOS_REGISTRY_URI`, the yank poller) goes through the factory in class
  `registry`, on the registry's own adapter (its operator CA, 64 MiB responses and signed, nonce-bound replies
  unchanged). **A registry URI that answers a private or loopback address is refused on each request
  (`outbound_private_refused`, `outbound_loopback_refused`) unless `registry=<scheme>://<host>:<port>` is declared**;
  a host name is bound to the addresses it was vetted against, and link-local or reserved answers stay refused when
  declared. `development_http` keeps what it admitted: plain `http` to a literal loopback with the development
  opt-in, and nothing else (a declaration never lifts the adapter's own rule that `http` needs `development_http`).
  The operator verbs (`maosctl spirit install`, publish, yank) are not the Host: they build the same client in the
  registry crate (an `operator_tool`), with the operator's own URI and key, and refuse link-local and reserved
  answers.
- **KMS.** The external KMS adapter (`MAOS_KMS_ENDPOINT`) goes through the factory in class `kms`; its URL is vetted
  at boot (`kms_endpoint_refused`, the `outbound_*` code) and every request is vetted again. **Plain `http` to a
  loopback literal is no longer admitted without `MAOS_KMS_ALLOW_PRIVATE` or `kms=<scheme>://<host>:<port>`**; with
  the flag the endpoint answers as before.
- **Push.** `maos-notify-push` posts through a factory port (class `push`) and no longer carries its own HTTP client.
  No Host composition builds a push channel at this commit, so `configured_endpoints` has no push pair; a
  composition that adds one takes `for_class(Push, ..)`, the 2 s bound `DEFAULT_TIMEOUT` and the same declarations.
- **OTLP.** The exporter (`MAOS_OTLP_ENDPOINT`) takes a factory port in class `otlp` (`OtlpHttpSpanExporter::new`
  accepts nothing else); the URL is vetted at boot (`otlp_endpoint_refused`, the `outbound_*` code). **Plain `http` to
  a loopback literal is no longer admitted without `MAOS_OTLP_ALLOW_PRIVATE` or `otlp=<scheme>://<host>:<port>`**;
  with the flag the endpoint answers as before. A 3xx answer now reaches the exporter as the policy's
  `outbound_redirect_refused` (counted as a refused redirect, without the status number).
- **A2A.** The outbound client (`[[host.a2a.outbound]]` peers) takes a factory port in class `a2a`
  (`a2a_outbound::outbound_port`). **Plain `http` to a loopback literal, and private answers, need
  `a2a=<scheme>://<host>:<port>` for the peer's card origin, or `outbound_allow_private`** (which admits what it
  admitted before, for every peer). The peers' card URLs are `configured_endpoints` pairs of class `a2a`.
- **OIDC.** Key discovery for the operator door's SSO verifier (kernel adapter) and for the A2A listener's issuers
  (`TimedHttp`) goes through the factory in class `oidc`; each keeps its adapter. Both stay strict (public https, no
  redirect), and an `oidc=https://<issuer-host>:<port>` declaration admits exactly that issuer's endpoint; there is
  no flag for this class.
- **Unchanged.** Every existing `MAOS_*` name keeps its meaning; a set variable beats its key.

## Amendment — Epic 35, story 35.3 (`outbound_private` for raw streams)

Amended 2026-12-21 by `pch/35.3` (E35 C-3, AD-18), in the same change as the code it governs.

- **The twelfth class and the stream schemes.** `outbound_private` takes one more class, `postgres` (the collective
  store's pool, `MAOS_LOOM_POSTGRES`), and the raw-stream classes declare in their own scheme: `siem=tls://host:port`,
  `cohort=tls://addr:port`, `postgres=tcp://host:port`. `worker_egress` keeps `http` and `https`
  (`worker_egress=http://127.0.0.1:8080`, `worker_egress=https://api.corp.example:8443`). A scheme the class does not take is
  refused at boot like any other bad element (`outbound_private: element N: the scheme must be the class's own`), in the
  Host file and in `MAOS_OUTBOUND_PRIVATE` alike. The grammar is otherwise story 35.2's, and a name over plain `http` is
  still refused.
- **What they take effect on.** The declarations no longer only parse (35.2 said they would take effect in story 35.3):
  a cohort peer whose `tls://` endpoint is a private or loopback address is dialed only when `cohort=tls://addr:port` is
  declared; the SIEM sink connects to a private or loopback collector only with `siem=tls://host:port` or
  `MAOS_SIEM_ALLOW_PRIVATE` (a declaration alone suffices, the flag alone keeps its meaning); a Worker's literal loopback
  upstream (`127.0.0.1:<port>` in its grant) needs `worker_egress=http://127.0.0.1:<port>`, and a granted name whose answer
  is private needs `worker_egress=https://<host>:<port>` (the grant authorizes the destination, only the declaration admits
  a private answer); a TCP `MAOS_LOOM_POSTGRES` host that answers a private or loopback address needs
  `postgres=tcp://host:port`. A Unix-socket Postgres host is unchanged. A link-local or reserved answer is refused whatever
  is declared. **Add these lines to the Host file when an endpoint above is private or loopback**; there is no warning
  release.
- **Unchanged.** Every existing `MAOS_*` name keeps its meaning; a set variable beats its key.


## Amendment — Epic 35, story 35.7 (`maos preflight --config`)

Amended 2026-12-21 by `pch/35.7` (E35 C-7, AD-23; [ADR-076](ADR-076-validation-and-launch-run-one-gate-list.md)), in the same
change as the code it governs.

- **A second read-only reader of the Host file.** `maos preflight --config <host.toml>` resolves the file the way `maos serve`
  does: `host_config::resolve_for_serve` holds what `boot_host_config` held (load, environment overlay, the `operator.toml` and
  `config.toml` reconciliation, the installed inventory and `select_installed`), and `boot_host_config` calls it, so `serve`
  and `preflight` cannot resolve a file differently. A bad file is refused with the same `host_config_*` kind and exit 78. Like
  `verify --config` (35.1) it only reads: it takes no store lock, writes no row and starts no cast member.
- **No key is added** and no absent class changes. Preflight reads the keys that already decide a launch (`publisher_pins_file`,
  `budget_policy_file`, `budget_refusal`, `outbound_private`, the provider and inference-mode settings) through the same
  resolvers boot uses.
- **Cast order is the boot order.** The cast's installed members are evaluated in `select_installed` order; under `serve` the
  first refused member refuses the Host `host_config_installed_refused`, naming that member's code, and preflight reports every
  member so the whole cast can be fixed in one pass.
- **Unchanged.** Every existing `MAOS_*` name keeps its meaning; a set variable beats its key.

## Amendment — Epic 35, story 35.9 (`[host.remote_door]`)

Amended 2026-12-22 by `pch/35.9` (E35 C-2 and C-5, AD-21; [ADR-077](ADR-077-one-tls-endpoint-and-the-off-host-operator-door.md)), in
the same change as the code it governs.

- **One new table, no scalar key.** `[host.remote_door]` opens the operator door off-host over TLS: `bind` (`ip:port`, nonzero
  port, loopback allowed), `tls_cert`, `tls_key` (relative paths resolve from the Host file's directory) and optional
  `[host.remote_door.limits]` (`connections` 16, `handshake_secs` 5, `request_secs` 5; bounds 1..=1,000 and 1..=60). It is
  `serve`-only; `maos run` opens no off-host door. No `MAOS_*` Host name is added (a table carries none).
- **Absent class `closed`.** Absent, nothing listens and no TLS file is read. The declaration is `HOST_TABLES` in
  `host_config.rs` (with `[host.a2a]`), and a unit test fails when it changes.
- **Refusal codes, exit 78, before any store.** A malformed table, an unreadable certificate or key, or a `tls_key` that is a
  symlink, not a regular file, or readable by group or others: `host_config_remote_door` (the message names the key and the path,
  never the content). SSO required: no `sso_*` key in the file and no `MAOS_SSO_*` name in the environment is
  `host_config_remote_door_sso`; SSO configured but down binds and answers 503. A build without online adapters:
  `remote_door_unsupported_build`.
- **Audiences.** The door's `sso_audience` must differ from every effective A2A audience (a trailing `/` ignored); an equal pair
  refuses the boot `host_config_a2a`, through the shared audience registry in `tls_listener.rs`.
- **Unchanged.** Every existing `MAOS_*` name keeps its meaning; a set variable beats its key. The loopback door's bind rule is
  unchanged.


## Amendment — Epic 38, story 38.2 (foreign agents)

- **`foreign_agents`** (boolean, `closed`) → `MAOS_FOREIGN_AGENTS`. Only `true` is accepted. Absent: the
  `container` form and the ACP Worker are refused admission.
- **`[host.foreign_fs_roots]`** (table, `closed`): `name = { path = "/abs/dir", mode = "ro" | "rw" }`. The names are
  what an ACP manifest lists. A path that is missing, is not a directory, or equals, contains or lies inside a
  protected path is refused `host_config_foreign`, and the same rule runs again at use. Protected: `/proc`, `/sys`,
  `/dev`, `/etc`, `/run`, `/var/run`, `/var/lib/maos`, `/var/log/maos`; the credential and state locations under
  the user's home; and this Host's file, data root, archive, budget policy file and publisher pins file.
- **`[host.foreign_tools]`** (table, `closed`): `name = { cost = "free" }`. No other cost class exists, so a tool
  whose cost cannot be proven cannot be listed.

## Amendment — Epic 38, story 38.4 (`foreign_approval_hold_ms`)

- **`foreign_approval_hold_ms`** (whole number, default 30000) → `MAOS_FOREIGN_APPROVAL_HOLD_MS`. 1 to 300000, the
  approval store's own window; anything else refuses the boot.

## Amendment — Epic 38, story 38.3 (`foreign_operation_id_header`)

- **`foreign_operation_id_header`** (boolean, `closed`) → `MAOS_FOREIGN_OPERATION_ID_HEADER`. Only `true` is accepted.
  Absent: no request carries the Host's operation id. With it, only a declared loopback endpoint is told.
- **`[host.foreign_providers]`** names an endpoint once: two spellings of one endpoint are refused `host_config_foreign`.

## Amendment — Epic 38, story 38.8 (`[host.foreign_tools]` routes)

- An entry may also carry `server` and `tool`, given together: the MCP server (`calendar`, `slack`, `linear`, `figma`,
  `web`, `arxiv`, `github` or `citation-graph`, at its `MAOS_MCP_<SERVER>_URI`) and that server's own tool name. They
  serve the `tool-call` import of a WASM Spirit. Any other server, or one of the two alone, is refused
  `host_config_foreign`.
- `cost` may be absent. Such an entry classifies nothing: a manifest that lists its tool is refused `tool_unpriced`.
