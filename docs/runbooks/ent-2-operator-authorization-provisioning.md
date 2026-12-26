# ENT-2 — Provisioning operator authorization (Story 24.1)

**Applies to:** the release that carries Story 24.1 and later.
**Decision record:** [ADR-062](../adr/ADR-062-mutating-operator-surface.md), "Amendment — Story 24.1".
**Related:** [ENT-1](ent-1-enterprise-daemon-posture.md) (the `MAOS_SSO_*` variables).

From this release every operator command is authenticated **and** authorized per request. The
daemon does nothing for an operator until you provision a Cedar policy for the operator
namespace. This runbook is the provisioning and upgrade checklist.

---

## 1. Provision the operator policy (daemon)

Set `MAOS_OPERATOR_POLICY_FILE` in the daemon's environment to the path of a Cedar policy file.

- **Unset (unprovisioned).** The daemon boots and serves reads, but **every command** (all
  mutating verbs, including `ask`) is refused `503 operator_unavailable`. Nothing is queued,
  started or changed. This is the safe state of a fresh or just-upgraded installation.
- **Set but unreadable, larger than 1 MiB, not a regular file, or not a valid Cedar policy set.**
  The boot is refused with a message naming `MAOS_OPERATOR_POLICY_FILE`; the policy text is never
  printed.
- **Set and valid.** A command is permitted only if a `permit` matches its actor, action and
  target, and no `forbid` does. No matching permit is `403 operator_forbidden`; the denial is
  journaled before the 403 is returned.

The policy uses its **own** namespace. A Spirit policy (`MAOS_PDP_POLICY_FILE`) is never consulted
for an operator request, and this file is never consulted for a Spirit.

| Cedar element | Value |
|---|---|
| principal | `Operator::Actor::"<actor key>"` — see below |
| action | `Operator::Action::"<action key>"` — the key of the verb, for example `spirit.pause` |
| resource | `Operator::Resource::"<kind>:<target id>"`, for example `spirit:hello-spirit` |
| context | `actor_kind` (`human_sso`, `single_bearer` or `policy_rule`) and `resource_kind` |

**Actor keys.** `operator:sso:<length of issuer in bytes>:<issuer>:<subject>` for a verified SSO
identity (the length prefix keeps an `(issuer, subject)` pair from colliding with another),
`operator:single-bearer` for the shared door bearer when SSO is explicitly off, and
`operator:policy:<rule>` for an installer-named internal rule. `https://idp.example.com` is 23
bytes long.

**Action keys** (`OperatorAction::key()`): `spirit.start`, `spirit.pause`, `spirit.resume`,
`spirit.unload`, `spirit.quarantine_release`, `spirit.posture`, `spirit.upgrade`,
`spirit.upgrade_plan`, `spirit.hot_swap_precheck`, `spirit.uninstall`, `spirit.load`,
`halt.resolve`, `orchestrator.enqueue`, `orchestrator.recall`, `butler.option_pick`, `task.ask`,
`token.revoke`, `revocations.import`, `memory.forget`, `legal_hold.release`, `collective.erase`,
`audit.rotate`, `skill.approve`, `skill.reject`, `governance_schema.admit`, `repin.approve`,
`repin.reject`, `a2a.send`, `collective.digest_read` (target `peer:<host id>`), `approval.approve`,
`approval.deny`, `budget.raise`, `budget.override`, `audit.export_evidence` (target `host:audit`;
the bundle it writes holds the payloads of unscrubbed rows).

`approval.approve`, `collective.digest_read`, `budget.raise` and `budget.override` are **human-only**: even an explicit
permit does not authorize the shared bearer or a policy rule for them; only a verified SSO
identity can take them.

### Interactive approval of a mediated capability (`approval.approve` / `approval.deny`)

When operator policy marks a capability `per_capability_approval`, a Spirit's first request is
refused exactly as before and the daemon records ONE pending approval for that exact request
(Spirit instance, scope, TTL, posture, intent class, approval class) with a fixed five-minute
deadline. List it with `GET /v1/approvals` (the links shown are the ones your identity may use),
then decide with `maosctl approve <id> --intent "<why>"` or `maosctl deny <id> --intent "<why>"`.
An approval authorizes one RETRY of that exact request, once, before the deadline (equality
counts as expired); it performs nothing for the Spirit and does not survive a daemon restart.
The deciding actor is always your verified identity. Permit by kind, for example:

```cedar
permit(
  principal == Operator::Actor::"operator:sso:23:https://idp.example.com:alice",
  action == Operator::Action::"approval.approve",
  resource
) when { context.resource_kind == "approval" };
```

### A minimal least-privilege policy

Alice may pause and resume one Spirit. Nothing else is permitted, so everything else is
`403 operator_forbidden`.

```cedar
permit(
  principal == Operator::Actor::"operator:sso:23:https://idp.example.com:alice",
  action == Operator::Action::"spirit.pause",
  resource == Operator::Resource::"spirit:hello-spirit"
);
permit(
  principal == Operator::Actor::"operator:sso:23:https://idp.example.com:alice",
  action == Operator::Action::"spirit.resume",
  resource == Operator::Resource::"spirit:hello-spirit"
);
```

Grow it one `(actor, action, resource)` at a time. Do not write a `permit` with an unconstrained
`principal` or `action`: it grants every operator every verb. Replace the policy by editing the
file and restarting the daemon.

---

## 2. SSO for the operator door

With `MAOS_SSO_*` set (ENT-1) **every** door request, reads included, carries one identity
assertion next to the bearer. Configured-but-down SSO never falls back to the bearer: it is
`503 operator_unavailable`.

- **A static key set verifies exactly one issuer.** `MAOS_SSO_JWKS` is one pooled key set, which
  cannot say which issuer owns which `kid`, so `MAOS_SSO_ISSUERS` must name exactly one issuer
  (the same value repeated still counts as one). Two distinct issuers leave SSO configured-down.
  Several issuers need one Host per issuer, or discovery with exactly one issuer.
- A token with no `kid`, or a `kid` the key set does not hold, is an invalid credential
  (`401`), not an outage. Only key material the verifier cannot use or reach is `503`.
- SSO explicitly off (no `MAOS_SSO_*`): the bearer alone authenticates, the actor is
  `single-bearer`, and an assertion header is refused rather than ignored.

### Client side

`maosctl` and `maos shell` read **one** assertion (a compact JWT) from a protected file and send it
as the `X-Maos-Operator-Assertion` request header on every door request. The value never enters
argv.

- `MAOS_OPERATOR_ASSERTION_FILE` names the file. `maosctl ask` also accepts `--assertion-file`;
  if both are given they must name the same assertion.
- The door answers `X-Maos-Operator` with the authenticated actor.
- Bound: the assertion is at most 12 KiB in the header (16 KiB on disk), with no CR or LF.
- The bearer is still `MAOS_OPERATOR_BEARER_TOKEN` (with `MAOS_OPERATOR_HTTP_ENDPOINT`) or the
  home `control.json`.

### Off-host door (`[host.remote_door]`, story 35.9)

With SSO configured, the Host file's `[host.remote_door]` table serves the door over TLS to other machines
(`docs/maos.dev/run-maos.md`, "Direct the Host from another machine"). That face takes the assertion as its **only**
credential: any `Authorization` header is `400 operator_bearer_offhost`, a missing assertion is `401
operator_assertion_required`, an invalid or expired one is `401`, and a verifier that is down is `503 operator_unavailable`.
The table is refused without SSO (`host_config_remote_door_sso`). `maosctl` reaches it with
`MAOS_OPERATOR_HTTP_ENDPOINT=https://<host>:<port>`, `MAOS_OPERATOR_CA_FILE` and the assertion file, and no
`MAOS_OPERATOR_BEARER_TOKEN`. The loopback door and its bearer are unchanged; with SSO explicitly off the loopback door's
principal is still `single-bearer`.

---

## 3. Offline commands: the installer-owned trust registry

`legal-hold-release` and `collective-erase` can run directly, with no daemon. There is nothing to
ask, so the child admits itself against **installer-owned expected trust**, resolved from the
store it actually opened. The caller supplies credentials only.

Provision `/etc/maos/trust/registry.json` (JSON, unknown fields refused, `"version": 1`). Each
entry pins one store:

| Field | Meaning |
|---|---|
| `store` | canonical absolute path of the store directory |
| `device`, `inode` | **both required** device+inode pins of that directory; a bare path is not an identity |
| `bearer_sha256` | SHA-256 of the door bearer (64 hex digits), never the bearer |
| `policy_file` | a bare file **name** inside `/etc/maos/trust` holding the Cedar policy (section 1 syntax) |
| `sso` | `{"mode":"off"}`, or `{"mode":"on", "issuers":[…], "audience":…, "algorithms":[…]}` plus exactly one of `jwks_file` (a bare file name in the trust directory; one issuer, as in section 2) or `discovery_issuer` (with optional `jwks_ttl_secs`, `jwks_min_refresh_secs`) |
| backend identity pin | for `collective-erase`: the PostgreSQL backend the erase will write, pinned as (host, port, database); the erase refuses before any backend write when the backend it would use does not match |

Protection, for the registry, every policy file and every key file:

- the trust directory and every ancestor are real directories (no symlink component), owned by
  root, not group- or world-writable (a root-owned sticky directory such as `/tmp` is accepted);
- each file is a regular, single-link file owned by root, with no setuid, setgid or sticky bit
  and no group or world write bit (modes `0600` and `0644` pass; `0664` and `0666` do not);
- files are opened without following symlinks and read from the one descriptor that was checked.

Anything weaker is refused (`operator_trust_*`, exit code 78). A launching environment that sets
`MAOS_SSO_*`, `MAOS_PDP_POLICY*`, `MAOS_OPERATOR_TRUST_DIR` or `MAOS_OPERATOR_TRUST_REGISTRY` is
refused too: expected trust is never taken from the environment or the command line.

Exit codes of a refused direct child: 78 trust, 76 unauthenticated, 77 forbidden, 75 verifier or
policy unavailable, 74 decision row not durable (no effect ran), 65 malformed target, 73 the effect
ran and its result is known but the completion row is missing (the decision row stands; do not
assume it did not happen).

**The test seam is not an operator feature.** Debug builds read one extra variable to find a trust
directory other than `/etc/maos/trust`. It exists so a test can run a real child; it is absent from
release builds, and nothing in production may set or depend on it.

---

## 4. Upgrading an installed 23.x

What changes, in the order you will meet it:

1. **Commands stop working.** The upgraded daemon has no operator policy, so every mutating
   command is `503 operator_unavailable` until section 1 is done. Reads keep working. Provision
   the policy first; a bearer-holder was previously enough, and now needs a permit.
2. **SSO deployments: every request needs an assertion.** If `MAOS_SSO_*` is set, reads and
   commands without `X-Maos-Operator-Assertion` are `401`. Give each operator a protected
   assertion file and `MAOS_OPERATOR_ASSERTION_FILE` (section 2). `maos shell` reads the same file for
   its halt clarifications.
3. **Multi-issuer static SSO stops building.** A `MAOS_SSO_JWKS` with two or more distinct
   `MAOS_SSO_ISSUERS` leaves SSO configured-down (503 on every request). Reduce to one issuer.
4. **The offline commands refuse until the registry exists.** Create the registry, policy and key
   files (section 3), and remove any `MAOS_SSO_*`, `MAOS_PDP_POLICY*` or trust-override variable
   from the environment you launch them from.
5. **Approval and budget verbs are human-only** and cannot be taken with the shared bearer.
6. **Task retries are per actor.** A retried `ask` with an idempotency key answers only the actor
   that made it, and is re-authorized each time.

Verify before opening the door to operators: with the policy in place, a permitted command
succeeds, an unlisted one answers `403 operator_forbidden`, and a request with no assertion on an
SSO host answers `401`.
