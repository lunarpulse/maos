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
