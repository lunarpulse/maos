# AG-1: Air-gap deployment

## Deployment model (20-2, D-20-2-01 A)

Deploy the **shipped default build** in a host-enforced network namespace with
no external interfaces. Transfer the signed release, Spirit bundles and replay
cassettes from a connected staging host. Verify them before installation; see
[install MAOS](../maos.dev/install.md). Network isolation, not a feature flag,
is the security boundary. A live remote inference provider cannot work offline.

`--no-default-features --features air-gap` is a **compile-shape control only**.
It is not a release artifact or a bootable offline runtime. Its `run` refuses
with `BuildShapeUnsupported` (exit 2), without writing a fake Transparency-Log
entry. Older binaries' `transparency.airgap-stub.log` is still removed by purge.
The closure includes `ureq`, `tokio-postgres`, rustls and Tokio networking.
At cbed4dad, the symbol scan also found `TcpListener` and `getaddrinfo`; therefore
`check-air-gap` is advisory under the operator's conditional D-20-2-02 C.
There is no claim of “zero networking code”.

## Behavioral witness

The blocking discipline job `air-gap-netns-witness` consumes the dev-signed
`release-dry-run` default binary. It calls:

```bash
bash tests/air-gap-netns-corroborate.sh "$PWD/dist/maos-linux-amd64" /tmp/maos-netns-proof
```

Prerequisites: Linux, `sudo -n`, util-linux (`unshare`, `setpriv`), `strace`,
Python 3, the default executable and the committed J0 shell-intro cassette.
Run as an ordinary user, **not by putting sudo around the entire script**.
Only namespace creation is privileged; `setpriv` drops uid/gid/groups before
strace or the workload runs. HOME and XDG roots are isolated.

The witness performs `maos init`, an actual `maos shell` replay session, checks
the expected hello-spirit response and increases in SQLite Transparency-Log
row count, and follows all children with `strace -f -yy -e trace=network`.
`connect`, `sendto` and `sendmsg` involving AF_INET/AF_INET6 (including annotated
connected TCP/UDP descriptors) must be zero. AF_UNIX and other families are
printed separately, not mistaken for outbound networking. A TCP canary in the
same namespace must be observed. An empty trace is a failure.

Declared CI fails on every missing prerequisite. A local missing prerequisite
returns 77 and prints `NOT RUN`; it is **not passing evidence**. Any real outbound
attempt by the final workload is a product defect: STOP and record a decision
with its trace, never add an allowlist. `--plant-outbound` as the third argument
injects a real TCP attempt into the traced session process tree and must fail.

After the replay session, the same script runs a second workload in the same
namespace under the same `strace` filter: `MAOS_ONE_SHOT=hello-spirit` with the
enterprise posture set from local material only (a static JWKS and an ES256
assertion generated for the run, a random master key, a SIEM file sink and
`MAOS_SECRETS_BACKEND=encrypted-file`). It requires the boot line
`sso=true, kms=true, siem=true`, the online-adapter posture line, one new kind-30
`identity.asserted` row and zero AF_INET/AF_INET6 attempts. The private key is
never written to disk, and the assertion and master key files are deleted before
the scratch directory is uploaded. The third argument also accepts
`--plant-endpoint` (a public literal KMS endpoint: the boot probe must attempt a
connect and the witness must fail) and `--plant-expired` (an expired assertion:
the kind-30 check must fail). The hosted status of this workload is recorded in
RELEASE-HOLDS row 23-6.b.

The operator-only branch recipe is
`_bmad-output/implementation-artifacts/20-2-deb-airgap-docker-and-formula-corrections-evidence/ci/ci-20-2-verify.yml`.
It belongs under `.github/workflows/` only on `ci/20-2-verify`, never on main.
The hosted netns result and plant remain **unverified** until its run artifacts
are recorded. Wiring a job is not evidence that the product passes it.

## Enterprise posture in the enclave

The namespace is the boundary. Inside it, the controls that need only local
material work in the shipped default build, and in the operator-built profile
below. The table says, for each control, what the enclave uses and what happens
if the online form is configured anyway.

| Control | Enclave form | Online form (needs a route, usually a public CA) | In the enclave |
|---|---|---|---|
| SSO | `MAOS_SSO_JWKS` static key set, with `MAOS_SSO_ISSUERS`, `MAOS_SSO_AUDIENCE`, `MAOS_SSO_ASSERTION` | `MAOS_SSO_DISCOVERY_ISSUER`: public `https` only; a private-address IdP is not supported | Static key set; see rotation below |
| At-rest seal | `MAOS_KMS_MASTER_KEY` (a local key) | `MAOS_KMS_ENDPOINT`: `https`, or `http` to a literal loopback address only when `kms=` declares it in `outbound_private` or `MAOS_KMS_ALLOW_PRIVATE` is set; private names need the same; public CA roots only | Local key, or a sidecar on literal-loopback `http` under the conditions of [ENT-1](ent-1-enterprise-daemon-posture.md) |
| SIEM | `MAOS_SIEM_FILE` | none in this build | File sink |
| Registry and yank | `MAOS_REGISTRY_URI` unset: registry fetch is disabled | an `http(s)` URI makes the yank poller dial it; governed by the outbound policy since story 35.2 (a private or loopback registry needs `registry=` in `outbound_private`; RELEASE-HOLDS 35-2.a) | Unset; import with `maosctl install --source` |
| Revocation | the local CRL directory | none | Unchanged, no network |
| Inference | `MAOS_INFERENCE_MODE=replay` | providers, `MAOS_OLLAMA_URL` (default `http://127.0.0.1:11434`); governed by the outbound policy since story 35.2: an in-enclave Ollama is reached only when `provider=http://127.0.0.1:11434` is declared in `outbound_private` (RELEASE-HOLDS 35-2.a) | Replay, or an in-enclave Ollama; a remote provider cannot work |
| Cohort A2A | mTLS TCP to operator-pinned peers | none beyond the pinned peers; a raw stream dialed through `VettedAddrs` (a private or loopback peer needs a `cohort=tls://addr:port` declaration, RELEASE-HOLDS 35-3.a) | In-enclave peers only |
| MCP | a static `MAOS_MCP_<S>_BEARER` to an in-enclave server (stdio, or a server inside the namespace) | OAuth client credentials to an authorization server (not in this build; added by the story that lands it) | Static bearer to an in-enclave server (a private or loopback server needs `mcp=` in `outbound_private`, RELEASE-HOLDS 35-2.a) |
| OpenTelemetry | none in this build | OTLP export (not in this build; added by the story that lands it) | Leave unset |
| Time | the host clock, for the Transparency Log and JWT `exp`/`nbf` with **zero leeway** | discovery uses a monotonic clock | An in-enclave time source is required; clock skew denies SSO issuance |
| CA trust | public (webpki) roots only | n/a | A private-CA `https` endpoint fails; the gap is held (RELEASE-HOLDS 23-6.c) |
| DNS | none needed when every endpoint is unset or a literal address | the bounded resolver and the KMS resolver send DNS to the configured nameserver | **A host name in an enterprise endpoint variable (`MAOS_KMS_ENDPOINT`, `MAOS_SSO_DISCOVERY_ISSUER`) makes the Host attempt DNS**; the witness counts it |

Adapters that land in later stories (MCP OAuth, OTLP export, the TLS SIEM sink,
the A2A listener) replace the "not in this build" cells and add their own rows to
the removability matrix in the story that lands them.

**If an online variable is set anyway.** In the default build inside the
namespace the adapter tries and fails closed. A KMS endpoint that is a literal
public address passes the outbound policy; the boot probe's `connect` fails
(`ENETUNREACH`; not verified under a namespace), the boot continues, and sealed writes are refused until a probe
succeeds. A discovery issuer boots SSO unhealthy and denies issuance. A host name
attempts DNS first. Documentation address ranges are refused by the policy before
any socket.

**In the profile without `online-adapters`**, the variables of the compiled-out
adapters never reach a socket. Each adapter answers as ruled (D-23-6-06 A):

| Variable | Outcome in the profile |
|---|---|
| `MAOS_KMS_ENDPOINT` | boot refused, exit 78, `kms_endpoint_unsupported_build` |
| `MAOS_SSO_DISCOVERY_ISSUER` | SSO configured down, `sso_discovery_needs_online_adapters`; issuance denied |

`every_online_adapter_is_absent_in_the_profile_and_dials_nothing` in
`crates/maos-bin/tests/airgap_posture_23_6.rs` asserts each row's outcome and
posture line, and that a loopback listener sees no connection. The connection
count is meaningful for the KMS row (a control test in the default build shows
the listener does see the KMS probe); the discovery row is refused before any
socket in every build, so it is proved by its reason and posture line. The test
`unset_adapter_variables_start_no_adapter` shows that with the variables unset
no adapter is started; that no socket is opened is the witness's claim.

**Reading the posture.** Every boot of the Host that reaches the composition
root, including one that then refuses its configuration, prints
`maos: online adapters compiled: <list|none>; configured: <list|none>` (a
variable's presence only, never its value), and `maos --version` prints
`features: <comma list>` on its second line. A build without `online-adapters`
prints `compiled: none`; the compile-shape build prints `features: none`.

**Static-key rotation.** Publish the old and the new key in one `MAOS_SSO_JWKS`
document, restart the Host through the service manager, and retire the old key
after the identity provider stops signing with it. Rotation without a restart
is not available. Assertion `exp` and `nbf` are checked with zero leeway.

**Operator-built profile.** An enclave operator who wants the online adapters
absent from the binary may build
`cargo build --locked --release -p maos-bin --no-default-features --features network,wasm-host`.
It is built and tested in CI, and it is **not** a release artifact: it is not
signed by the release key, not packaged and not namespace-witnessed. The
deployment boundary stays the namespace.

**What the witness proves and what it does not.** Once it has run, it shows that the traced
process tree of the two workloads made no AF_INET/AF_INET6 attempt, loopback
included, with the posture set. It does not prove that the default build never
dials out, that an operator-configured endpoint is safe, or anything about
`maos serve`, the operator door or a loopback sidecar (RELEASE-HOLDS 23-6.b,
23-6.e, 23-6.f). The seal round trip and the SIEM file forward are proved in
process by the profile tests, not under the namespace. The hosted status of the
witness is recorded in RELEASE-HOLDS row 23-6.b.

## Spirit-author capability guidance

The default build does not stop issuing networking scopes merely because the
host is isolated. Use the actual scopes in
`crates/maos-domain/src/invariants/i1.rs`: `NetHttps { domain }`,
`ProviderInfer { provider }`, `FsRead { subtree }`, `FsWrite { subtree }`,
`MemRead { scope }`, `MemWrite { scope }` and `McpCall { server, tool }`.
There are no `NetworkOutbound` or `RegistryPoll` variants. Declare only needed
capabilities. Omit `net.https` and remote MCP transports for offline Spirits;
`provider.complete`/`ProviderInfer` can still be issued to the replay provider
(the shell host issues its selected provider token). A token is authorization,
not a transport or a promise that the network exists. Never put provider secrets
into replay fixtures. Import signed Spirit bundles offline using the documented
`maosctl install --source <bundle>` flow; do not attempt registry polling.

## Journaling and limitations

The default build records real session, lifecycle and governance entries in
`$MAOS_HOME/audit/transparency.sqlite`. Preserve the log for external review;
`maos purge --keep-log --yes` is the explicit retention option. The compile-shape
build's `run` does not boot and does not provide TL parity.

Namespace isolation blocks external communication, not filesystem/IPC abuse.
Retain capability checks and sandbox policy. Live registry sync, remote LLMs,
MCP servers outside the enclave, cross-host A2A and mobile push are unavailable offline; local replay
and local-only activities are the witnessed deployment model, not replacements
for those online services.
