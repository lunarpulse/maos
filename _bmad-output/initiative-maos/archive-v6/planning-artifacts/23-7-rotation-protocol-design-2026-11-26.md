# 23-7 peer identity rotation: protocol and state-machine design, REVISION 2

Date: 2026-11-26. Author: Design237 (anthropic/claude-sonnet-5-5). Status: **Revision 2 retained for review history; not an implementation contract.** Independent review `agent://RevD237b` found it unsound as written. The approved scope below is binding; code remains paused until revision 3 passes independent review.

**Operator ruling, 2026-11-26 (supersedes conflicting text below):** 23-7 is **ALT-1 only, best-effort single-leaf cutover, `H = 0`** (D-R15/D-R16). Manual recovery is required; neither routine renewal nor compromise response has a zero-refusal or bounded-outage promise. ALT-2 is outside this story, unapproved for implementation, and requires a separate spike and ruling. v1.1.0 excludes 23-7.

**Ratified changes:** AC2(e) publishes under the authorizing guard with preparation off-lock; D-R05–D-R08 remove AC3's zero-refusal claim, make AC6 operator-mediated, name the restart-mid-window loss, and replace AC4/AC5's per-listen-refusal kind-22 row with a bounded cohort digest. AC10 release claims stay conditional; no hosted leg is waived. D-R13 replaces the version-only D-23-7-09 floor with a durable `{version, hash, schema}` tuple (independent schema/version checks and exact equal-version identity). D-R14 places old-binary/full-state restore outside the trust boundary and requires the documented one-way pin-file v2 upgrade; D-R23 refuses startup if the required floor cannot become durable. The revision-2 ALT-2 mechanisms and any other open policy rows are not ratified by this ruling.

**Revision 3 entry criteria:** resolve the shared safety P1s in RevD237b, including floor checks at every admission decision, runtime fail-closed after floor advance, serialized snapshot/fence publication and a mandatory writer permit, one observable own-identity snapshot, and an executable recovery procedure through nonce admission. Resolve the applicable typed-refusal/queue bounds and keep an assertion-level proof matrix. Use a fresh branch from then-current `main` only after independent design approval; the paused branch is not the landing base.

**Successor:** [Revision 3](23-7-rotation-protocol-design-revision-3.md) cleared its independent engineering re-review. The operator decisions and AC updates listed there still gate implementation.

Revision 1 of this document was reviewed by `agent://RevD237` (GPT family, independent): verdict **UNSOUND** (9 product P1 + P2s). Every P1 is accepted as correct. Revision 1's central idea (a TLS "probe" as a readiness oracle, plus a blind deadline swap and a bigger `G`) is **withdrawn**. What replaces it is not one patched protocol but a **real trade-off** with two alternatives written to the same depth (§3, §4). Revision 1 is summarised, short, in §14.

Binding and unchanged: story D-23-7-01 A, -02 C (manifest-driven reconcile, no door verb, ADR-062 intact), **-03 A (G is the candidate-manifest value; NOT redefined here)**, -04 A, -05 A, -06 A, -07 A, -08 A, -09 A, -10 A, -11 a. Where this design needs to go beyond one of them it says so and raises a D-row (§10). Operator rulings of 2026-11-26 apply (binary limit 41,943,040 B; no tag without explicit go; v1.1.0 is the Epic 22 release number).

Labels: **[UNVERIFIED]** = not read or run by me; **[INFERENCE]** = my reasoning or estimate, not measured. I ran nothing. Code cites: branch worktree `/home/lunarpulse/dev_ws-e237` (HEAD `0ecb87ee`, base `ceb3cc88`) unless "main". Main is `41e9cd61` or later; the branch is **not** based on it (§9 S0).

## 0. Summary

**What cannot be had.** With **one serving leaf** per host and peers that accept a new leaf only after they *apply* a signed reissue, there is a cutover instant at which some peer may not yet accept the new leaf. No oracle we can build removes that: a TLS handshake with the new leaf proves only a point-in-time verifier decision (the shipped listener does not even send a `close_notify` back, so a clean close is not a positive signal, `transport.rs:1348-1358`), not that a scheduled pull will pass the boot-nonce, admission and reply path, and a Byzantine peer can say yes once and refuse later. So any "all peers ready, then swap" or "blind swap at a deadline" claim is either unsound or conditional.

**Two honest ways out**, in order of size:

* **ALT-1, best-effort single-leaf cutover.** X swaps when the signed manifest declares the leaf **and** the configured PEM files hold it (the story's two-key rule), after at most one anchored hold `H`. No readiness is claimed. `G` stays the ratified candidate value (20 / 65 / 1,805 s for lease 30 / 120 / 3,600 s). Availability during rotation is **not guaranteed**; the guaranteed properties are safety ones (never serve or accept an undeclared leaf, durable floor, typed bounded refusals). A peer that is cut is repaired by a **tested manual runbook**. The operator's real readiness oracle is **ordering**: sign and push the reissue, watch peers apply, *then* write X's files.
* **ALT-2, recovery-preserving dual-leaf overlap.** X serves **both** leaves during an anchored overlap (the client names the leaf it wants in the TLS SNI; the server's `ResolvesServerCert` picks by `ClientHello::server_name()`; the old leaf is a second operator-configured identity). X dials with a per-peer leaf preference and one bounded retry on the other leaf. The old leaf is retired only after **authenticated acknowledgements** on the shipped framed path (`LeafPromoted`, carrying the negotiated identity and boot nonce) or an **anchored maximum overlap** `M`. A recovery route exists for the whole overlap, so a late, restarted or silent peer is not partitioned. Cost: +520…730 src lines over ALT-1, a listener/dial SNI contract, one new control variant, two optional config fields, a fleet-wide upgrade precondition.

**Recommendation: ALT-1 now, ALT-2 as the next increment if the operator wants zero-outage routine renewal.** ALT-2's code is ALT-1 plus increments (epoch machine, publication token, typed contracts, floor, binding are all shared), so no work is thrown away; ALT-2 adds wire-affecting contracts that deserve their own reviewable stage and their own proof, and v1.1.0 does not need 23-7. If the operator's product promise is "renewal without an outage guarantee the operator must babysit", ALT-2 is the only one that delivers it; ALT-1 must then not be described as outage-free anywhere (§6).

**v1.1.0 ships without 23-7** (both revisions' reviewers agree). §11 lists the RELEASE-HOLDS claims the release notes must keep.

## 1. Ground facts used (what I verified and what I did not)

| Fact | Basis |
|---|---|
| `ResolvesServerCert::resolve(ClientHello)` returns one `Arc<CertifiedKey>` or `None`; `ClientHello` exposes `server_name()`, `signature_schemes()`, `alpn()`, `cipher_suites()`, `certificate_authorities()`, `server_cert_types()`, `client_cert_types()`, `named_groups()` | read `rustls-0.23.46/src/server/server_conn.rs:124-135, 157-240` (the version pinned on main per RevD237, `Cargo.lock:4603`) |
| `ResolvesClientCert::resolve(root_hint_subjects, sigschemes)` receives **no peer name**; so leaf choice per peer needs a per-dial `ClientConfig` (the shipped dial already builds one per dial) | read `client_conn.rs:98-123`; per-dial config: RevD237 [UNVERIFIED by me] |
| The client sends an SNI only for `ServerName::DnsName`; `ServerName::IpAddress` sends none. The shipped dial uses `ServerName::IpAddress` (`transport.rs:893`); the custom verifier does not check the name | read `client/hs.rs:271-285`, `transport.rs:893`, `verifier.rs:354-369` (RevD237) |
| The server's `CertificateRequest` hints come from `ClientCertVerifier::root_hint_subjects()` (DN list). Both leaves come from one CA, so hints cannot distinguish them: **not usable as a selector** | read `verify.rs:153, 203`; `verifier.rs:397` |
| TLS 1.3: the client considers the handshake complete before the server verifies the client certificate; a rejection arrives as a fatal alert on the first read. `tokio-rustls` surfaces it as a read error; delivery is best effort | RevD237 read of `client/tls13.rs:1350-1468`, `server/tls13.rs:1121-1218`, `tokio-rustls common/mod.rs`; [UNVERIFIED by me] |
| The listener on EOF drops the socket without sending its own `close_notify` | `transport.rs:1348-1358` (read the loop; the EOF arm is `Ok(None) => return`) |
| A manifest refusal reaches the requester as `CODE_INTERNAL` → `A2AError::PeerInternalFailure` (string only); the distributor stringifies again | `router.rs:1291-1298`, `state.rs:1104-1121`, `distribution.rs:46-75` (RevD237) |
| A2A NACKs can carry structured data: `A2AJsonRpcResponse::nack_with_data` exists | grep `transport/json_rpc.rs:261,276` |
| `peer_configs_for` emits `tls://<host>:0` placeholders for every other signed member; `dial_addr` needs a real socket address; the boot courier uses configured peers | `manifest.rs:560-568`, `transport.rs:827-833`, `main.rs:14067-14073` (RevD237; I read the last two) |
| `raise_manifest_floor` returns `()`; `store_with` lifts the fence after any successful snapshot write; the nonce/restart invalidation narrows before its persist call | read `tofu.rs:505-511`; RevD237 `persistence/lib.rs:431-490`, `tofu.rs:1097-1110, 1238-1282` |
| Main's pin file reader rejects schema 2 outright; bind flushes the pin store before accepting, so the first start of a 23-7 build rewrites the file as v2 (one-way) | RevD237 `main persistence/lib.rs:198-225`, `transport.rs:555-567` [UNVERIFIED by me] |
| Stripped main = **39,035,352 B**; limit = **41,943,040 B**; headroom 2,907,688 B | operator ruling + RevD237 measurement |

## 2. Common substrate (both alternatives)

Everything in this section is required by **both** alternatives. It is also where most of the round-2 and RevD237 P1s are closed. Code that already exists on the branch is reused where §9 says so.

### 2.1 Actors and ownership

| Actor | Owns | Does not own |
|---|---|---|
| Operator / PKI | PEM files at the configured paths; daemon config (`[[tcp.peer_pins]]`, `file.peers`); the on-disk manifest `file.manifest_path`; the authority signing key (custody outside MAOS) | anything in the pin file |
| Authority (signs reissues) | the only inputs that widen trust (windows); the only party that may supersede an epoch (§2.10) | transport state |
| Host daemon | in-memory manifest cache, pin file `a2a-pins-<hex(host)>.json` + its `.lock` (single writer), own-identity publication, journal | PEMs, config, disk manifest (read-only) |
| Courier | pull/push schedule over configured routes | any trust decision |

Boundary statement used throughout: **a local writer with the operator's uid can rewrite PEMs, config, manifest and pin file; out of the threat model** (row 20 integrity half).

### 2.2 The persisted transaction (closes RevD237 floor/replay/fence P1s)

**Floor record** (D-R13): the pin file v2 carries a *high-water tuple* `manifest_floor = {version, canonical_hash, schema_version}`, not an integer. This is the minimum that makes same-version-different-hash and schema-downgrade protections survive a restart (RevD237 P1 "persist the replay identity"). D-23-7-09 A ruled "one integer"; widening it to the tuple needs the operator's re-ruling (D-R13); if refused, those two protections are **disclaimed across restart** and the runbook says so.

**Strict decode** (closes P2): version 1 must *reject* `manifest_floor`/`promoted` keys even when zero/false; version 2 must *require* both (the branch defaults them, `persistence/lib.rs:65-68, 254-261`). Decode is per version, not a union. Unknown versions refuse.

**Floor transaction** `commit_floor(t)`, the only way a floor becomes durable:

1. build the prospective record set including `t` and the current `promoted` bits; 2. snapshot write: temp → file sync → rename → **parent directory sync** (also for a freshly created lock/fence file's own entry; establish a durable parent at first boot); 3. only on `Ok`: `floor_durable ← t` (memory); 4. only then publish the manifest and send the ACK. Two counters exist: `floor_attempted` and `floor_durable`; **admission uses `floor_durable` only**. A failed or uncertain fsync/rename/dir-sync is `FloorNotDurable`: no publish, no ACK, retry re-runs the whole transaction (never skips it because "attempted" is set). A durable write followed by a failed projection/audit/publication leaves floor ahead of cache: the host is *behind-floor* (below) and the retry of the same artifact is accepted idempotently (tuple equal).

**Fence** (closes the fence-lift P1): replace the single fence bit with a monotone narrowing sequence. Each narrowing transition (promotion retirement, restart invalidation, re-pair) increments `narrow_seq` *before* it is observable and pre-fences. A snapshot write records the `narrow_seq` it covers (captured under the same lock that builds the record set). **The fence is lifted only by a durable snapshot whose covered `narrow_seq` equals the current `narrow_seq`**, i.e. by a complete snapshot of every outstanding narrowing. A floor-only or unrelated pin write never lifts it. Distinguish and test separately: pre-rename failure; rename with uncertain dir durability; failed fence create / partial non-empty fence / failed fence sync; crash between snapshot commit and lift (stale fence: conservative refusal at the next open); failed lift.

**Residual that cannot be closed (boundary B-fence):** if the pre-fence write fails and the process then crashes after a live retirement/invalidation but before the snapshot lands, the old pin file revives. **No second I/O error is needed** (RevD237 correction to Revision 1). D-23-7-08 A already accepts "degrade"; this wording replaces "needs both to fail". Nonce-invalidation and restart narrowing (`tofu.rs:1097-1110, 1238-1282`) narrow before persisting today; the design keeps that order and *adds* the pre-fence to them.

**Upgrade, downgrade, restore (D-R14):** the first start of the 23-7 build rewrites the pin file as v2 (bind flushes). That is a **one-way door**: an older binary fails closed on v2. Restoring an old **v1 pin file + config + manifest** boots, **resets the floor, `promoted` bits and fence, and can resurrect a retired pin**; this is local full-state restore, outside the stated trust boundary unless an independent high-water mark exists (not built; D-R14). The runbook states: "rolling back a rotation is **not** 'reboot with old PEMs and old manifest'"; a restored host is quarantined until a trusted current manifest, pins and nonce state are reconciled by the operator.

### 2.3 Manifest plane: boot modes and admission (closes F1 and the floor-as-invariant P1)

Boot modes, decided once at start from `(floor_durable, disk manifest M0)`:

| Mode | Condition | Behaviour |
|---|---|---|
| **Fresh** | pin file absent/empty floor and M0 present | `commit_floor(M0)` (fallible; **failure = daemon refuses to start**, D-R23) before `Ready` |
| **Normal** | `floor == (M0.version, M0.hash, M0.schema)` | `Ready` |
| **Upgrade** | `floor.version < M0.version` (v1→v2 file, or operator updated the disk manifest) | `commit_floor(M0)` before `Ready`; failure = refuse to start |
| **RepairOnly** | `floor.version > M0.version`, or equal version with different hash/schema (old disk snapshot) | the cache is marked **not fresh at boot** (`confirmed_at = never`, so consent/freshness deny; fixes "reboot freshly timestamps the old cache"); the manifest plane accepts only a `Push` whose tuple is `≥ floor` (higher version, or equal version with equal hash and not-lower schema); the courier may *pull*; every other admission path treats the manifest as stale until an apply raises `confirmed_at`. Leaves RepairOnly at the first applied manifest `≥ floor` |

Phase gate `Booting → {Ready, RepairOnly}`: while `Booting`, **both** `Push` and `Pull` dispatch, `issue_reissue` (local), and the rupture/consent paths return typed `Unavailable`; no audit fork rows; no ACK. `Ready` requires: floor installed **and durable**, rotation installed (`install_cert_rotation`), own-identity snapshot bound. The branch's ordering (listener and courier started before rotation install, `main.rs:14095-14186` vs `:13624`) stays, because transport and state construction are circular by design (`state.rs:218-237`); the gate makes the interval harmless. Equal-version confirmation (`Confirmed`) is an ACK too, so it passes the same rule: it ACKs only when `floor_durable ≥ tuple`.

### 2.4 Receiver pin state and promotion (closes P2 split-read, A3 residue)

Per peer one **pin entry** holds `{current, next?, promoted, generation, boot_nonce, invalidated?}` in **one map entry** (today `rotation_next` is a second map, so a verifier reads `current`, drops the guard, then reads `next`: promotion between the two reads refuses a leaf that was accepted both before and after, RevD237 P2). Every verifier decision, flat or scoped, is `pin_decision(subject?, fp) -> PinDecision{accept, class, promoted_at_decision, generation}`: one entry read, one class, no second read. [UNVERIFIED size of the refactor in `tofu.rs`; the story D-23-7-07 A join semantics are unchanged.]

| # | From | Event | Guard | Order (the contract) | To |
|---|---|---|---|---|---|
| R1 | `Pinned(F_old)` | apply moves fp to `F_new` | peer pinned, no collision | `floor ⊕` (§2.2) → open window `{F_old,F_new}` in the entry → plane A → arm closer with `G` (candidate-only, §3.2) | `Window` |
| R2 | `Window` | apply re-declares `F_old` | — | plane A back → window abort | `Pinned(F_old)` |
| R3 | `Window` | apply declares `F'` | collision-free | abort + reopen new instance | `Window(F_old→F')` |
| R4 | `Window` | closer fires, instance matches | — | `narrow_seq++` → **pre-fence ⊕** → entry `current=F_new, next=∅, promoted=true, generation+1` built as the *prospective disk record* → snapshot ⊕ → lift iff covered seq current | `Pinned(F_new,promoted)` |
| R5 | `Pinned` | restart (boot nonce changes) | — | `narrow_seq++` → pre-fence → invalidate (the 19-7 path) → persist | `Invalidated` |
| R6 | any | boot | — | pins from file reconciled with config (21-3 anchor rule; `PinPromotionNotCarried`); **windows are never persisted** | `Pinned` |

`promoted` is set only in the prospective record that is written, and the in-memory flag follows the *committed* write (not before it): a refusal never claims a durable join before the snapshot succeeded (RevD237 P2 on `tofu.rs:607-613`).

The retired-key class is typed data, `RefusalClass`, carried inside `SubjectRefusal` through both handshake error paths; the string marker `RETIRED_KEY_CANDIDATE` and `error.rs:84-86`'s `contains` parse are deleted (a valid peer id containing the marker cannot type a refusal). **Whether CA roots are required for the typed class is D-R20**: today the class needs `ChainToRoots` + a promoted subject (narrowing the confirmed story join "subject known and `promoted`"); with `ca_roots` unset any party can mint a self-anchored leaf naming the subject, so the class is only ever **claimed**.

### 2.5 Typed manifest-refusal contract (closes the courier/CODE_INTERNAL P1)

Producer → consumer, end to end (this is a *redesign of the contract*, not a return-type change):

| Hop | Today | Design |
|---|---|---|
| State (`apply_reissue`) | `ECohortManifestFork{reason}`, stringified in `control_rejection` | classify into `ManifestRefusalClass ∈ {Unavailable, FloorNotDurable, BelowFloor{floor_version}, Regression{seen}, Fork, SchemaDowngrade, WrongCohort, WrongSigner, Other}` (`#[non_exhaustive]`) |
| Gate trait | `CohortReissueRejection{reason:String, seen_version, rejected_version}` | adds `class` |
| Router NACK | every refusal as `CODE_INTERNAL` | new `CODE_MANIFEST_REFUSED` via `nack_with_data(id, code, message, {class, seen_version})` |
| Requester | `interpret_response` maps `CODE_INTERNAL` → `PeerInternalFailure(message)` | new `A2AError::ManifestRefused{peer, class, seen_version}`; an old responder's `CODE_INTERNAL` maps to class `Unclassified` (graceful in a mixed fleet) |
| Distributor | stringifies to `EDistributionFailed(String)` | `PushOutcome{Applied, Confirmed, Refused(class, seen), Unreachable, Timeout}`; `PeerAhead(v)` is `Refused(Regression{seen:v})` seen by the *sender* and triggers a pull, not an error |
| Courier | one shared task, `?` on the batch and on the digest service | **one in-flight job per peer** (bounded `JoinSet`); the digest service runs in its own task with its own error accounting; every outcome updates `pull_health`; **only cancellation exits** the loop |

`CODE_MANIFEST_REFUSED` is an addition to `maos-a2a-core`'s code table: whether the NACK code set is ratified (ABI table, `xtask/abi-ratifications.toml`) is **[UNVERIFIED]**; D-R18 asks the operator to rule on adding the code vs encoding the class in `data` under the existing `CODE_INTERNAL` (recommended: new code; `data` fallback if the table is frozen).

### 2.6 Scoped connection binding (closes F3)

The binding is **derived from the negotiated certificate**, not from a verifier side effect (rustls' `ClientCertVerifier` returns a marker only, so `VerifiedPeer` cannot be carried out of it): after the handshake, admission reads `peer_certificates()[0]` from the session, computes `fp`, and under `peer_san = "required"` the SAN subject via `san::peer_from_leaf`, then calls the **same** `pin_decision(subject, fp)` the verifier called. `None`/refuse drops the connection with a typed refusal, intake never entered. Scope: **once per connection at admission, plus again for every manifest-plane control frame**; every other frame keeps today's frame-level pin comparison [UNVERIFIED that it re-reads the pin per frame]. **No session revocation is claimed**: an established connection continues after a pin narrows until idle/closed (rotation hazard (g), `rotation.rs:106-111`). Server-side resumption stays disabled (kept from the branch, `transport.rs:1609-1620`).

### 2.7 Edges: roster vs route vs dialable

Three sets, joined explicitly:

* **Roster edges** = `peer_configs_for(local_host)` (signed matrix; endpoints are placeholders `tls://host:0`).
* **Routes** = peers in the host's configured transport (`peer_pins` + endpoint), the set the boot courier iterates (`main.rs:14067`).
* **Dialable** = routes with a parsable socket address (`dial_addr`).

`EligiblePeer = roster edge ∩ route`, `Dialable ⊆ Eligible`. Evidence/acknowledgement bookkeeping is keyed `(epoch id, route_gen)`, `route_gen` increasing on any manifest apply that changes the edge set or an endpoint; a change during a pass cancels the pass's outstanding items (fenced results are ignored). A roster edge with no route is `Unroutable`: it is never "probed", never counted as ready, and is reported by name in the journal row.

### 2.8 Refusal events: schema, consumer, bounds (closes F7 + the AC4/AC5 P2)

Pre-authentication refusals are **never journaled per connection**. Mechanism: a bounded counter table `(direction, class, subject_claimed_or_unknown)` with at most `K = 32` live buckets (the 33rd and later fold into `other`), a single writer task fed by a **bounded non-blocking handoff** (`try_send`; full ⇒ the sample is added to the counters only), and a digest flush **at most once per minute** (injected clock) **and** under a byte budget per day (default 4 MiB). Over budget the flush degrades to a `tracing` line, not a journal row. Sink failure increments `flush_failed` and never propagates to the connection supervisor (`transport.rs:1189`).

Event: `CohortAuditEvent::PeerIdentityRefusals { window_start, window_secs, buckets:[{direction, class, subject_claimed, authenticated:false, count}], suppressed_buckets, suppressed_count, flush_failed }`. `subject_claimed` is the SAN-derived name **clamped to configured peer ids** (else `unknown`); it is *claimed*, never authenticated, because `CertificateVerify` is checked after the verifier callback. Consumer: the cohort audit stream (`maos audit` event filter by event name [UNVERIFIED reader]); it is **not** a kind-22 rupture row, so `posture_delta` (`log_composition.rs:450-460`) is untouched and no consent posture is fabricated (this replaces Revision 1's "skip the intent" edit to `maos-audit`).

Dial-side refusals remain per-attempt kind-22 rows with `CertPostGraceReject`/`PeerIdentityUnverified` (they are bounded by our own dial schedule, one in-flight job per peer, and the subject is the dial target, i.e. known) [UNVERIFIED the per-peer dial-rate bound].

**AC4/AC5 amendments (D-R08):** AC4 (ii) "a listen-side client with the SAN of a promoted peer and its retired leaf → the typed variant on the kind-22 row" becomes "…appears in the next digest as a `class = RetiredKeyClaimed` bucket with `authenticated=false`; a per-refusal kind-22 row is **not** promised"; AC5 "each refusal is typed and journaled" becomes "typed and counted; journaled in the digest". A sampled summary is not one row per refusal: this is stated in the runbook and RELEASE-HOLDS 23-7.a.

### 2.9 Own-identity publication: one linearization point, all production callers (closes the declaration-invariant P1)

`IdentityGeneration{id, chain, key, certified, fp}` is built **entirely off every lock** by `prepare` (file read, chain check for both EKUs, exact host SAN under `required`, key match, validity at the prepare instant). Publication replaces the generation pointer(s) and plane C in **one critical section** and returns the old generation to the caller, which drops it **outside** the guards (RevD237: today's swap allocates the serving `Arc` and drops old material under the guards, `transport.rs:716-739`).

**Linearization point L** = the release of `swap_lock`/both write guards after the pointer swap. Observable consequences, stated and tested: a TLS handshake whose `ClientHello` resolved before L keeps the old generation (it was authorised by the declaration that held then); a dial config built before L presents the old generation; handshakes resolving after L get the new one; plane C moves inside the section; established connections are unaffected.

**Authorisation (replaces Revision 1's literal I10).** Publication requires an `OwnLeafPublishToken`, a non-constructible capability minted only inside `CohortManifestState::commit_own_leaf` **under `cached`** after it re-reads (a) the declared fingerprint for this host == `prepared.fp`, (b) the epoch id is current and not superseded, (c) the route generation unchanged (ALT-2 also the ack set). `serving ≠ declared` is **allowed** between an apply and L (that is what a pending epoch is) and after a newer apply until reconcile; it is bounded by the epoch expiry (§2.10) and visible in `GET /v1/cohort/self-identity`. What is *guaranteed* is the *authorisation* invariant: **a generation is published only at an instant when it equals the declaration in force.**

All production callers:

| Caller | Path | Rule |
|---|---|---|
| **Boot** | `bind` loads the identity paths into generation 0, once; the **same owned snapshot** is what boot check (c) compares to the disk manifest's declaration, and what plane C is set from | no token; precondition is the existing check (c); a mismatch refuses to start |
| **Reconciler: commit and deadline** | `commit_own_leaf(prepared, …)` | the **only** runtime caller; the deadline wake runs the same function with the same re-reads, never a shortcut |
| **Operator** | none: no door verb, no SIGHUP (ADR-062, D-23-7-02 C) | — |
| **Tests** | `swap_serving_cert` stays public for the legacy scenes (`t_14_2_rotation_scene.rs:210`, `t_10_4b…:539,1241`) but is documented unauthenticated-by-manifest; a unit test asserts the count of non-test `commit_identity` call sites is exactly the two above (grep-based, fails if it grows) | — |

Lock order: `cached → swap_lock → serving/dial guards`. `swap_serving_cert` takes `swap_lock` only, so there is no inversion. The commit's hold of `cached` is a **bounded in-memory pointer swap with no I/O, no await, no callback, and no drop of old material** (D-R04 A with these exact semantics; wait-free reads are *not* claimed: a reader of `cached` blocks for that hold).

### 2.10 One pending epoch, global expiry

Each host has at most one **pending epoch**: `Epoch{id, declared_fp, anchored_at, timer_at, expired:bool}`.

* Created when a plane-`Ready` apply (or a boot with `declared ≠ serving`, treated as a fresh anchor) first shows `declared ≠ serving`; **insert-if-absent** per `declared_fp`, never overwritten by an unrelated reissue, an equal-version confirmation, a wake, or a pass.
* A change of the declared fingerprint to a **different** value, or back to `serving`, closes the epoch (typed `Superseded`) and opens a new one with a new id. Only the **authority** can cause this (a signed reissue); **F2→F3→F2 churn by the authority can postpone a deadline indefinitely** and the guarantees of a single epoch are the only ones claimed.
* `timer_at` is scheduled with the injected `DeadlineTimer` (no polling tick). When it fires `expired ← true` **exactly once**, and the flag is read by **every** phase (WaitFiles, Refused, Held, Prepared, any in-flight pass): there is no phase in which expiry is ignored. Results of a pass started under an older epoch id or route generation are **fenced** (dropped).
* A restart loses the epoch (anchors are not persisted); a restart extends rather than resets-to-zero any deadline because boot re-anchors; this is a named boundary (B-restart-anchor).

### 2.11 Work limits (per host / per peer)

| Limit | Default | Notes |
|---|---|---|
| Outbound manifest jobs in flight | 1 per peer, ≤ 4 per host | `JoinSet`; digest service separate |
| Pass work (ALT-2 dial retry) | ≤ 2 handshakes per dial | no other retry |
| Passes | one pass budget per epoch wake; failure backoff `1,2,4,… ≤ cold_t_grace` s; reissue-triggered wakes **share** that budget (a flood of wakes coalesces) | |
| Acknowledgement sends (ALT-2) | ≤ 1 per `(peer, epoch, state)` + 1 re-send per pull tick | |
| Pre-auth refusal journal | ≤ 1 digest/min, ≤ 32 buckets, ≤ 4 MiB/day | §2.8 |
| Inbound handshakes | a **new** global in-flight cap `max_inflight_handshakes` (config, default 64) and per-source-IP cap 8; excess accepts are closed before the handshake and counted | today `active_connections` is a gauge, not admission control (`transport.rs:1218-1230`); no existing cap is credited. D-R22 |
| Audit growth | `last_row` dedup is by *key*, so alternating states can re-append; add a per-`(outcome, peer)` minimum interval of one pull tick; authenticated stale/fork replays are rate-limited the same way | |
| Timers | one closer per window **instance**, cancellable (the instance check stays); stale timer tasks are dropped on supersede | the uncancellable-timer pattern is not a resource bound |

## 3. ALT-1: best-effort single-leaf cutover

### 3.1 Claim

X has one serving leaf. It publishes the new generation when **(declaration current) ∧ (PEM files hold exactly that leaf, validated) ∧ (the epoch hold has elapsed)**, once. Nothing about any peer is read, probed or inferred. **No readiness oracle is claimed.** (Revision 1's probe, the self-reported `Pull` gate, the `max(prev,new)` grace and the blind deadline are all deleted.)

### 3.2 `G` and the hold

* **Receiver grace `G` = candidate-manifest value, exactly D-23-7-03 A**: `cold_deployment_t_grace() + confirmation_interval()` of the manifest being applied: **20 s / 65 s / 1,805 s** for `t_stale_secs` 30 / 120 / 3,600 (`cold = 5 s`, `I = (t+1)/2`: 15 / 60 / 1,800). 14-2d §4 AC3's `max(I_prev, I_now)` is a *feasibility check*, not a redefinition (RevD237); it is **not** adopted. `2 × I` is not restored. Enlarging `G` changes retired-key exposure and needs its own ruling (D-R02).
* **Hold `H`** (D-R16): anchor + `confirmation_interval()` of the **candidate** manifest, a *heuristic* lag cover for peers that pull within one interval. It is not a guarantee: with lease 3,600 → 30 → rotation, a peer's armed pull is up to +1,800 s away while `H = 15 s` (the counter-example RevD237 gave); ALT-1 does not claim to handle it. `H = 0` (swap on the first prepared pass) is the literal story behaviour.

### 3.3 State machine (own leaf at X)

| # | From | Event | Guard | Action | To | Persisted |
|---|---|---|---|---|---|---|
| A0 | `Idle` | apply makes `declared ≠ serving` | plane `Ready` | open epoch (insert-if-absent), schedule `timer_at = anchored_at + H`, wake | `Pending` | — |
| A1 | `Pending` | wake / backoff tick / files changed | epoch current | `prepare(declared)`: `Current`→`Idle`; `Pending(files hold serving)`→journal `self_leaf_swap_pending` (once per key); `Undeclared`→journal typed refusal (once per key); `Unusable`→journal; `Ready(gen)`→A2 | `Pending` | — |
| A2 | `Pending` | `Ready(gen)` | `expired` or `H = 0` | mint token under `cached` (re-read declaration, epoch id, route_gen) → publish gen → journal `self_leaf_swapped` (names **no** peer state) → close epoch | `Idle` | — |
| A3 | `Pending` | `Ready(gen)` | `not expired` | hold; the timer will wake | `Pending(held)` | — |
| A4 | `Pending` | `timer_at` fires | — | `expired ← true`; run A1 immediately (no tick wait) | same | — |
| A5 | any | apply re-declares `serving` or a different fp | — | close epoch `Superseded`, drop prepared/results, open new epoch if `declared ≠ serving` | `Idle`/`Pending` | — |
| A6 | any | restart | — | boot snapshot vs disk manifest (check (c)); re-anchor | `Idle`/refuse | — |

Crash points: after prepare / after publish ⇒ the publication is memory-only; restart re-reads the disk manifest; if it still declares the old leaf and the PEM holds the new leaf, **boot check (c) refuses to start** (existing, documented); if the operator updated the disk manifest first, X boots on the new leaf **without any peer evidence** (boundary B-boot-cutover).

### 3.4 Flows

```mermaid
sequenceDiagram
  autonumber
  participant Op as Operator
  participant A as Authority
  participant P as Peer P
  participant X
  Op->>A: sign reissue v2 (X: F_old to F_new)
  A->>P: Push(v2) / P pulls
  Note over P: floor durable, window {F_old,F_new} for G=65s (candidate)
  Op->>P: observe peer-convergence/rotation-windows: v2 applied (advisory)
  A->>X: Push(v2)
  Note over X: epoch opens, files absent: self_leaf_swap_pending
  Op->>X: write F_new PEM + key (ONLY NOW)
  X->>X: prepare ok, hold H elapsed, token, publish F_new
  X->>P: handshakes present F_new, accepted (P's window or promoted)
  Note over P: window closes after G: F_old refused, CertPostGraceReject claimed in digest
```

The operator's readiness oracle is **ordering**: files after peers applied and inside `G`. Writing the files before the reissue (the story's clause (c.7) order) makes X swap at the first prepared pass after its own apply, which cuts any peer that has not applied. The runbook must prefer **reissue first, files second** for ALT-1 and must state the cost: files written later than `G` after the earliest peer's apply partitions X from every already-promoted peer until they land.

```mermaid
sequenceDiagram
  participant X
  participant P as P (not yet applied)
  Note over X,P: X published F_new before P applied
  P->>X: dial: P pins F_old, X presents F_new: REFUSED
  X->>P: dial: X presents F_new, P pins F_old: REFUSED
  Note over P: P can learn v2 only from a third holder Y that P can authenticate both ways and whose pull passes the boot-nonce gate
  Note over X,P: no Y (two-member): permanent until the operator repairs (section 7 runbook)
```

### 3.5 What ALT-1 cannot guarantee

* Any X↔P handshake succeeds during or after the rotation (no "no-refusal" promise anywhere).
* A **time bound** on a partition: an unready peer with no usable third holder is cut **indefinitely**, including after the network heals.
* That a peer that missed the apply recovers without operator action.
* That late files do not cut X off from promoted peers (fail-closed, self-healing once files land, but unbounded in time).
* That X's swap precedes or follows any peer's apply.
* Anything about a Byzantine peer; wall-clock jumps invalidating a certificate between prepare and publish (X.509 uses `UnixTime`, leases use `Instant`; not unified).

What ALT-1 **does** guarantee (safety, all tested): X never publishes a leaf the signed declaration did not name at the publication instant; a PKI auto-renew that writes the paths without a matching reissue changes nothing (declaration guard); trust widens only through verified signed reissues; the floor and promotion marks are durable before they are claimed; refusals are typed, bounded and never kill the courier.

## 4. ALT-2: protocol that preserves a recovery route (dual-leaf overlap)

### 4.1 Idea

During an overlap X serves and can dial with **both** leaves. A peer reaches X with whichever leaf *that peer* pins, so there is **no cutover instant that depends on a peer's state**; recovery for a late, silent or restarted peer is the continued availability of the old leaf. The old leaf is retired by **coordinated** criteria (acknowledgements) or an **anchored maximum**. This removes the readiness oracle problem rather than solving it.

### 4.2 What the client presents and how the server picks (exact)

**Server (X as listener).** `ResolvesServerCert` gets `ClientHello`. Selection uses **only** `server_name()`:

* The client sends `ServerName::DnsName(hint)` with `hint = "l-" + hex(SHA-256(leaf_der))[0..32] + ".maos-peer.invalid"` (a valid DNS name; label 34 ≤ 63 bytes). `enable_sni` stays true. The verifier already ignores the name, so authentication is unchanged; the name is a **selector, not a credential**.
* `hint` matches `retiring.fp` prefix → retiring leaf; matches `primary.fp` prefix → primary; **absent** (the shipped dial uses `ServerName::IpAddress`, which sends no SNI, and a legacy peer sends none) or unknown → **default = `retiring` while an overlap is open, else `primary`**.
* The resolver also checks `signature_schemes()`: if the chosen key cannot sign with any offered scheme, it tries the other identity, else returns `None` (handshake aborted, counted as a refusal class `NoUsableKey`). ALPN, `certificate_authorities()` and `root_hint_subjects()` are **not** used: the two leaves share one CA, so those cannot distinguish them.
* SNI is cleartext in the ClientHello: it reveals a 128-bit prefix of a certificate fingerprint, a public value [INFERENCE: low sensitivity; ECH is not used].

**Client (a peer P dialing X).** P builds the per-dial `ClientConfig` with `ServerName::DnsName(hint_P)`, `hint_P` = `pin.next` if a window is open, else `pin.current`. P presents its **own** (unrotated) leaf. Unknown hint at X falls to the default, which P accepts during its window or before it applies.

**Client (X dialing P): leaf selection.** The `ClientConfig` carries **one** client cert, so X chooses per dial from `LeafPref[P] ∈ {Old, New}`: initial `Old` while an overlap is open, `New` once `P` acked or a `New` dial succeeded. A dial that fails with a client-certificate alert (the late-alert class, §1) retries **once** with the other leaf and records the winner; ≤ 2 handshakes per dial (§2.11). **Safe from duplicate delivery** because a server that rejects the client cert never surfaces the application bytes the client already wrote [INFERENCE from `server/tls13.rs:1121-1218`; **prototype and prove in stage S6 before any ALT-2 code depends on it**; if false the retry must be moved before the first frame, i.e. a zero-byte hello frame on the framed path].

### 4.3 The second identity

The overlap needs the old key. Two sources were considered: memory retention across the swap (lost on X's restart) and **operator-configured retiring paths** (chosen, D-R17): new optional `TcpA2AConfig` fields `retiring_cert_chain`, `retiring_private_key` (not environment variables, so the env-contract count stays 165; `deny_unknown_fields` schema delta). At boot, if both are set and the declared leaf equals the primary PEM, the old identity loads as `retiring` with a fresh anchor (journaled `overlap_started_at_boot`). Retirement drops it from memory; the **operator removes the two config fields and the files** (runbook); a forgotten config re-opens an overlap at each boot, bounded by `M` each time (B-restart-anchor). A restart mid-overlap is therefore safe.

### 4.4 Acknowledgement on the shipped framed path

New control variant under the existing reserved manifest intent: `LeafPromoted{ subject: HostId, leaf_fp, manifest_hash }`, sent **by P to X** over the normal frame router (so it carries the TLS-negotiated client identity, the scoped binding of §2.6, and passes the **21-3 boot-nonce admission before the gate sees it**). P sends it when R4 persisted `promoted=true` for `subject` (durable), and re-sends on each pull tick until X's reply is an ACK. X's gate accepts it only if `verified_peer == P`, `peer_boot_nonce ≠ 0`, `subject == local_host`, `leaf_fp == declared_fp(epoch)`, and `manifest_hash` ≥ the epoch's manifest. State: `acks[P] = {fp, hash, pin_generation(P) at X, epoch id}`; **invalidated** when the epoch id changes, `pin_generation(P)` changes (P restarted), or the route generation changes. A mixed-fleet peer answers an unknown variant with `Unclassified` NACK; X counts it as `NoAck` and holds until `M`. **Ack is evidence for retirement and dial preference only; it is never needed for safety**, because the old leaf is still served and the fallback covers a wrong preference. A lying P can only make X retire the old leaf early for P, i.e. isolate P, which a Byzantine P can do anyway.

### 4.5 State machine (own identity at X)

| # | From | Event | Guard | Action | To | Persisted |
|---|---|---|---|---|---|---|
| B0 | `Idle` | apply makes `declared ≠ serving` | plane `Ready` | open epoch; anchor; `M_at = anchor + M` | `Pending` | — |
| B1 | `Pending` | prepare ok **and** retiring identity configured | declaration current | **L1: publish `IdentitySet{primary=new, retiring=old}`** under token; serving == declared holds from here; no peer state is read | `Overlap` | — |
| B2 | `Pending` | prepare ok, **no** retiring configured | — | degrade to ALT-1 A2 semantics; journal `overlap_unavailable` | `Idle` | — |
| B3 | `Overlap` | `LeafPromoted` accepted from P | §4.4 guards | `acks[P] ←` | `Overlap` | — |
| B4 | `Overlap` | all eligible peers have a valid ack | route_gen/epoch current | **L2: publish `IdentitySet{primary=new}`** under token; journal `self_leaf_retired` | `Retired→Idle` | — |
| B5 | `Overlap` | `now ≥ M_at` (timer) | — | **L2** with `unacked = [peers]` journaled by name; this is the **named loss**: peers that still pin only the old leaf are cut | `Idle` | — |
| B6 | any | supersede (`declared` changes) | — | close epoch; acks discarded; if `declared == retiring.fp` the identities swap roles only through a new epoch | `Idle`/`Pending` | — |
| B7 | `Overlap` | restart | retiring configured | boot as `Overlap` with a fresh anchor | `Overlap` | config only |
| B8 | `Overlap` | restart | retiring **not** configured | `primary=new` only; peers that pin only old are cut: the ALT-1 failure, explicitly | `Idle` | — |

Eligible set = `EligiblePeer` (§2.7) of the manifest **in force at the evaluation instant** (membership removal drops a peer from the requirement). `Unroutable` peers and peers with no ack by `M` are the unacked list.

```mermaid
sequenceDiagram
  autonumber
  participant X as X (primary F_new, retiring F_old)
  participant Pa as P_a applied
  participant Pb as P_b not applied / restarted
  Note over X: L1 published at files-ready (no peer state needed)
  Pa->>X: dial, SNI hint = F_new prefix
  X-->>Pa: serves F_new (accepted in Pa's window or promoted)
  Pb->>X: dial, no/unknown/F_old hint
  X-->>Pb: default = retiring: serves F_old (Pb still pins F_old)
  Pb->>X: Pull (needs 19-7 nonce consent at X if Pb restarted)
  X->>Pb: Push(v2) -> Pb applies, opens window
  Pa->>X: LeafPromoted(F_new, hash) after durable promotion
  Pb->>X: LeafPromoted later
  Note over X: all acked (nonce-fresh) -> L2 retire F_old; or M expires: retire, journal unacked names
```

### 4.6 What ALT-2 cannot guarantee

* A peer that restarts **after** L2 and pins only the old leaf is cut (route gone); a peer that never acks before `M` is cut at `M` (named loss, journaled).
* A **mixed fleet**: a legacy (pre-hint) peer sends no SNI, is served the default (`retiring`) and, once it promotes, refuses it. ALT-2 **requires every cohort member to run the hint-capable build before the first rotation** (precondition, runbook; no automatic detector exists [UNVERIFIED]).
* That a **restarted peer's nonce** is re-admitted without the operator: the 19-7 consent gate stays; ALT-2 preserves the *route*, not automatic admission (AC6 downgrade, §6).
* X's own restart without configured retiring paths (B8).
* Byzantine acks, wall-clock jumps, restore (§2.2).
* Zero refused handshakes: a wrong initial `LeafPref` costs one refused attempt and one retry (AC3 amendment).
* Increased retired-key exposure: **none at peers** (they retire the old leaf on their own `G`); X serving the old leaf extends nothing a peer trusts, but X holds the old private key available for `M` (it is the configured file; in a key-compromise rotation the operator may set `M` small, D-R17).

## 5. Side by side: what 23-7 can and cannot guarantee

| Property | ALT-1 | ALT-2 |
|---|---|---|
| Authorisation: published leaf == declaration at publication | yes | yes |
| Unready peer partitioned | **possible, unbounded, no automatic recovery** | no, during the overlap; after L2 as ALT-1 |
| Late/missing files | X cut off from promoted peers until files land (unbounded) | same until files land; peers not yet promoted still reach X on old |
| Healthy-schedule no-cut | **not claimed** (ordering by operator) | holds while overlap is open (zero cut, ≤ 1 retry) |
| Bound on unavailability | none | none after L2; none for peers that never ack before `M`; zero during overlap for peers that pin either leaf |
| Restart of a peer mid-window | operator repair (§7) | route preserved; nonce consent still operator |
| Mixed fleet | works (no new wire) | **needs fleet upgrade first** |
| Wire/listener contract change | typed NACK code only | + SNI hint selector, + `LeafPromoted` control variant, + 2 config fields |
| Byzantine peer | no protection | no protection (acks only shorten retirement for that peer) |
| Clock/restore | boundary | boundary |

## 6. Acceptance criteria: explicit downgrades and the exact guarantee lost

| AC | ALT-1 | ALT-2 |
|---|---|---|
| AC2(a) own leaf swaps on declaration + files | conditional: at anchor + `H`, not "as soon as"; with `H = 0` literal. **Lost:** the story's "swap as soon as the manifest declares the leaf and the files carry it" when `H > 0` | holds (L1 at files-ready) |
| AC2(b) files-late heals on the next tick, no reissue | holds as an epoch rule (A1 after expiry commits at once). **Lost:** "no peer is cut meanwhile" (never promised) | holds |
| AC2(e) off-`cached` commit | **re-cut** (D-R04 A): prepare/probe-free file and TLS work off every lock; the commit holds `cached` for a bounded in-memory pointer swap, no I/O/await/callback/old-material drop. **Lost:** the literal "off the `cached` lock" | same |
| AC3 `G` and "no handshake refused before `fire()`" | `G` candidate-only; **the no-refusal promise is withdrawn**. **Lost:** any promise about X↔P during rotation | `G` candidate-only; **lost:** zero refusals; **kept:** bounded (≤ 1 retry) completion while the overlap is open |
| AC4 typed refusal | dial side per-attempt typed rows; listen side digest buckets. **Lost:** one kind-22 row per listen-side refusal | same |
| AC5 SAN scoping | holds at the handshake; "each refusal journaled" → counted + digest. **Lost:** per-refusal rows | same |
| AC6 missed-peer recovery | **operator-mediated** (§7). **Lost:** automatic next-pull recovery after restart; and recovery is **impossible without surgery** if no usable holder | route preserved during overlap; nonce consent still operator. **Lost:** automatic re-admission |
| AC7 replay floor | holds; old-disk start is a **repair mode**, not a claim the cache is current | same |
| AC8 pin file | + power-loss ordering, older-reader refusal, nonce-invalidation path, fence only by complete snapshot | same |
| AC9 hosted legs | unchanged list; 5 AC1 build commands (§8) | + SNI/ack contract tests |
| AC10 records | states conditional overlap, exposure, recovery; a disclaimer does not restore a lost AC (RevD237) | states the overlap bound `M`, the named loss at L2, the fleet precondition |

## 7. Manual recovery runbook (mandatory for ALT-1; the fallback for ALT-2 after L2)

Symptom: P cannot complete a handshake with X, or P's pulls are refused, after a rotation. Pin facts: P's boot nonce changes on restart; every holder's 21-3 check invalidates P's pin on the first frame; a 19-7 same-fingerprint `repin approve` repairs only a pin that is **not** carrying an open window (`tofu.rs:1132-1170, 1248-1269`: a window removed by invalidation sets `pending.rotating` and the store refuses the approval).

| Case | Precondition | Repair (operator) | Verify |
|---|---|---|---|
| **Usable Y** (Y holds v2, has not opened a window for P, P→Y pinned) | P pulls Y | (1) at Y: `maosctl a2a repin approve <P>` for the nonce leg; (2) P pulls Y; Y pushes v2; P applies, opens the window for X | P↔X handshake accepted; `rotation-windows` shows the window |
| **No Y** (two-member cohort, X sole holder) | X published F_new, P pins F_old | (1) stop P; (2) copy the signed v2 to P's `file.manifest_path`; (3) **update both** `[[tcp.peer_pins]]` for X **and** `file.peers` to `F_new` (boot reconciliation (a)/(b) requires both; copying the manifest alone fails boot, `main.rs:13862-13891`); (4) clear P's carried pin conflict: P's pin file may hold X→`F_old` [UNVERIFIED: whether file-vs-config reseed or `PinPromotionNotCarried` applies; the runbook test determines the step]; (5) start P; (6) at X: `repin approve <P>` for P's new nonce | P↔X accepted |
| **Y rotating P's neighbour / Y's own pending epoch** | Y has an open window **for P** (restart removed it, `pending.rotating`) | the approval is **refused**; do the **No Y** surgery on P, or wait for Y's closer then re-pair via a fingerprint-changing approval | as above |
| **Y already promoted P** | Y retired P's old leaf; P restarted on its old leaf (TLS fails before any approval request can exist) | P's **own** leaf must be the declared one: restore P's PEMs to the declared leaf (or rotate P first); then **No Y** surgery | P↔Y TLS completes, then nonce approval |

Rules: (a) never "roll back" by rebooting with old PEMs and old manifest (§2.2 restore boundary); (b) after any rotation, **copy the current signed manifest to every host's `file.manifest_path` and carry the promoted pins into config** (else the next restart hits `PinPromotionNotCarried` or boot check (c)); (c) a restored host is quarantined (§2.2). Every case is a **daemon-level witness test** (§8, rows W1-W4) because the cases include boot reconciliation and the 19-7 control that no model can show.

## 8. Proof plan: coverage matrix

Legend: **M** = deterministic model/explorer (virtual clock, scripted transport; no sockets); **L** = production loopback (real TLS, real router, real courier loop, injected clock and gates only); **D** = daemon process witness (`MAOS_ONE_SHOT=cohort-a2a-daemon`); **T** = real-time leg (sleeps/`Instant`; fail-closed watchdog; *not* claimed virtual). Every plant is paired with a **decision witness**: the unplanted run asserts the targeted branch was *entered* (a trace counter), so a plant that cannot reach its decision fails the test design (RevD237: the old-cadence plant stayed green if the successful branch always won; a no-re-pin negative test did not prove recovery).

| # | Claim | Positive oracle | Independent falsifier (plant, one at a time, marker `E237-PLANT-<id>`) | Crash boundary | Layer |
|---|---|---|---|---|---|
| C1 | floor durable before ACK | ordered port log `[snapshot_ok, publish, ack]` | ACK before snapshot; swallow floor error | between snapshot rename and ACK; failed fsync/dir-sync; durable-then-failed-projection retry | M+L |
| C2 | boot modes (Fresh/Upgrade/Normal/RepairOnly) | boot with floor>disk: cache not fresh, consent denies, push ≥ floor accepted | stamp freshness at boot; accept lower push | kill between floor raise and `Ready` | D |
| C3 | replay identity survives restart | same version/different hash after restart refused; schema downgrade refused | tuple → integer | restart at CP after ACK | L |
| C4 | fence lifted only by a complete snapshot | two outstanding narrowings, snapshot covers one: fence stays | lift on any successful write | between snapshot commit and lift; failed lift; partial fence; new-lock dir entry | persistence unit + M |
| C5 | strict v1/v2 decode | v1+v2 key refused; v2 missing key refused | defaulting decode | — | unit |
| C6 | promotion order | ordered port: pre-fence → map move → snapshot → lift; `promoted` after commit | set `promoted` before write | each of 4 steps; **B-fence** documented (pre-fence fails + crash revives old pin, test asserts the revival is observable and recorded) | unit + M |
| C7 | one pin decision | reader thread racing a promotion never refuses a leaf accepted before and after | split reads | — | unit (gate between reads on the old code; absent in the new) + M |
| C8 | typed refusal end to end | real router: requester below floor → courier outcome `Refused(BelowFloor)` | route class as `CODE_INTERNAL` | — | L |
| C9 | courier isolation | peers `[ok, BelowFloor, ok, Unreachable]` + failing digest service: round 1 services 2, loop alive for round 2 | `?` back | — | L |
| C10 | scoped binding | gate between handshake and admission reassigns fp ownership; connection dropped; `intake_entered()==0` | flat lookup at admission | — | L |
| C11 | refusal bounds | 10,000 refusals, sink failing: appends ≤ budget, counters exact, supervisor alive | per-connection insert | — | M+L |
| C12 | attribution | typed class + claimed subject; clamped | trust SAN as authenticated | — | L |
| C13 | linearization & callers | handshake straddling L keeps old; callers count == 2; token non-constructible | second publisher | crash after L (memory only) | L+unit |
| C14 | expiry in every phase | epoch with files arriving after expiry commits at once; expiry while a pass is in flight is consumed | expiry checked only in Held | restart re-anchor | M+L |
| C15 | declaration current at commit (also on the deadline path) | v3 between prepare and commit → `Superseded` on both normal and deadline wakes | skip re-read on deadline | — | M+L |
| C16 | **ALT-1** authorisation + PKI auto-renew no-op | files change without reissue: no publish | drop the declaration guard | — | L+D |
| W1-W4 | **ALT-1/2** recovery runbook cases (§7) | each case repaired by the written steps, handshake + nonce + manifest all verified | omit step (3) or (6): boot or admission must fail | — | D |
| C17 | **ALT-2** dual-serve selection | hint→leaf; absent/unknown→default; signature-scheme fallback | ignore SNI | — | L |
| C18 | **ALT-2** dial retry | wrong initial pref refused once then succeeds; ≤ 2 handshakes; no duplicate frame | retry forever; retry after first frame | — | L |
| C19 | **ALT-2** retirement | all acks → L2; `M` → L2 with names; supersede discards acks; nonce change invalidates ack | retire on first ack | restart mid-overlap with/without retiring config | M+L+D |
| C20 | scenes over the real courier | three hosts, real Y, lease 3,600→30→rotation; both directions at every step | the shortened-cadence plant that reaches the decision | — | L |
| C21 | legacy timing legs | `t_14_2_rotation_scene`, `t_10_4b_rotation_real_timing`, daemon closer: 3 runs each | — | — | T |

Model explorer scope (replaces Revision 1's "5,040 permutations"): events include **repeated** failures, overlapping passes, **two and three concurrent rotators**, delayed replies, durable stages (each persisted step as its own event with a crash variant), and restarts; bounded-depth exhaustive search with a recorded seed/budget; it checks I-AUTH (publication only at declaration), I-FLOOR (monotone, durable-before-ack), I-EPOCH (one expiry consumed in every phase), and for ALT-2 I-ROUTE (an unready peer reaches X while `retiring` exists). It is a model layer and claims nothing about sockets.

Clock handling: the epoch/deadline/closer/refusal-flush clocks are injected; **X.509 validity uses `UnixTime` and 19-7 uses `Instant`/`SystemTime`, so they are separate injection points**; tests cover expiry, clock disagreement, restart and stale timer delivery separately. Build commands (AC1, five): default; `--features network`; `--features wasm-host`; `--no-default-features`; `--no-default-features --features network,wasm-host`, each `cargo check --locked -p maos-bin --lib --bins --tests`, **run first on the real landing base**, plus `check-composition-root-completeness`. Gates: env-contract stays 165; `cargo deny`; standalone lockfiles re-grepped; macOS compile of all tests (no Linux-only call without `cfg(target_os = "linux")`); random 0600 hex `MAOS_AUDIT_KEY`; 10× under 16 busy loops for new concurrent tests.

## 9. Reordered stage plan, real landing base, reconciled size

**Landing base.** Start a **new branch from current main (`41e9cd61` or later)** and port retained pieces file by file; do not merge the paused branch (`ceb3cc88` base; main's persistence still rejects v2; the branch edited legacy tests mechanically). Keep: `CertPostGraceReject` + WIT mapping, `san.rs`, `peer_san`/`peer_trust_domain` config, `build_server_config_with_san` (resumption off), `validate_own_identity`/`check_own_chain`/`check_own_leaf_san`, persistence v2 *skeleton* and tests, `fence_before_retirement`, the 14-2a hazards/instance checks. Rewrite: floor transaction, fence sequence, strict decode, pin entry/decision, courier and typed contract, reconciler, gate, refusal path, tests listed in §8. Delete: `unconfirmed_peers`, the `Pull`-driven reconcile gate, the string classifier, `reload_own_identity`, `window_lag` doubling.

| Stage | Content | Claims | Depends |
|---|---|---|---|
| S0 | new branch from main; 5 build shapes + gates on the base; record `39,035,352 B` base and the attribution table row | AC1 base | — |
| S1 | persistence: tuple floor, strict decode, floor transaction, fence sequence, dir sync of new lock | C1(part) C3 C4 C5 | S0 |
| S2 | core: pin entry + `pin_decision`, promotion transaction, invalidation pre-fence, typed `RefusalClass` | C6 C7 C12(part) | S1 |
| S3 | typed manifest-refusal contract: state class, gate trait, router `CODE_MANIFEST_REFUSED`, requester, distributor, courier isolation | C8 C9 | S0 (parallel to S2; **coordinate** with S2's classes) |
| S4 | manifest plane: boot modes, `Booting`/`RepairOnly`, floor-before-ACK for Push/Pull/Confirmed/`issue_reissue` | C1 C2 | S1 S3 |
| S5 | refusal digest + aggregator, scoped binding, single owned identity snapshot, bind argument | C10 C11 C12 | S2 S4 |
| S6 | **TLS contract spike** (ALT-2 only): SNI-hint resolver, late-alert retry safety, signature-scheme fallback; ALT-1: skipped | C17 C18 precondition | S5 |
| S7 | epoch machine + publication token + reconciler (ALT-1: A-table; ALT-2: B-table, `LeafPromoted`, retirement); **recovery witnesses W1-W4 land in this stage** (first stage that claims recovery) | C13-C20 | S4 S5 (S6) |
| S8 | records (ADR-063 amendment, RELEASE-HOLDS 23-7.a, runbook), AC/ADR changes **already ruled before S1**, three legacy runs, hosted run, size attribution | AC1 AC9 AC10 | S7 |

S8 records approved decisions; it is not where decisions are made (RevD237).

**Source lines (tokei `src`, includes in-src tests; integration tests under `tests/` are not in kloc-check and are **not measured here**).** All [INFERENCE].

| Component | ALT-1 | ALT-2 |
|---|---|---|
| Reused from the paused branch (already written) | +560…640 (of which in-src tests ≈ 120…160) | same |
| Discarded from the branch (gate, probe-free reconcile polling, string classifier, ungated reload) | −150…−230 | same |
| New/rewritten: floor txn + boot modes | +120…170 | same |
| typed refusal contract (state, core router/code, distribution, courier isolation) | +180…260 | same |
| fence seq + strict decode increments | +60…90 | same |
| refusal digest, aggregator, event, scoped binding | +220…330 (prod ≈ 150…230) | same |
| epoch/deadline reconciler, token, publication | +130…190 | +130…190 |
| ALT-2 only: IdentitySet + SNI resolver + dial fallback | — | +180…260 |
| ALT-2 only: retiring identity config + `LeafPromoted` + acks + retirement | — | +340…470 |
| **Gross additions over main** | **≈ +1,330…1,780** | **≈ +1,850…2,500** |
| Deletions of main code (courier loop, distributor error mapping, split pin read) | −40…−80 | −40…−80 |
| **Net over main** | **≈ +1,290…1,700** | **≈ +1,810…2,420** |
| of which production src / in-src tests | ≈ 65% / 35% | ≈ 65% / 35% |

This reconciles with RevD237's check: the stage rows of Revision 1 (+770…1,120) plus the branch's +788 give +1,558…1,908 **before** removal credits; removing 150…230 gives ≈ 1,330…1,680, the ALT-1 range. **Kernel (`maos-kernel-core`) delta: 0; credible, not verified** (no kernel file is touched; no non-kernel ceiling applies, ruling decision 11).

**Binary** (stripped; limit 41,943,040 B; main 39,035,352 B; headroom 2,907,688 B). The paused branch measured +182,848 B over its older main (x509-cert, der_derive, flagset already included). Forecast, decimal kB: **ALT-1 +170…260 KB → 39,205,352…39,295,352 B (headroom 2,647,688…2,737,688 B)**; **ALT-2 +260…400 KB → 39,295,352…39,435,352 B (headroom 2,507,688…2,647,688 B)**. Comfortable forecast headroom, **not a build result**, and not additive across stacked stories: record a same-base stripped comparison and a per-stage attribution row at landing (operator ruling: one-time waiver, follow-up key `later-binary-size-attribution`).

## 10. D-rows

**Restated D-R01..D-R12 (RevD237 recommendations adopted):**

| ID | Question | Ruling recommended |
|---|---|---|
| D-R01 | Readiness evidence by TLS probe | **Reject A as written** and the self-reported variants as sufficient evidence. ALT-1 claims no oracle; ALT-2 needs none for safety (acks drive retirement only). Any future oracle must be an authenticated positive result on the shipped control path, tested as strict-close and real-admission separately |
| D-R02 | `G` | **Re-ruled:** candidate-only, D-23-7-03 A unchanged (20/65/1,805 s). Max-predecessor, `2×I`, or any larger window needs its own story/ADR ruling on retired-key exposure |
| D-R03 | Silent-peer policy | **Reject automatic blind swap as a universal guarantee** (and "hold forever" likewise). Choose between the two alternatives in D-R15; silence is never read as readiness, reachability or health |
| D-R04 | AC2(e) | **Accept A with the exact semantics of §2.9** (original off-`cached` commit is lost; wait-free reads not claimed; no timer-callback swap) |
| D-R05 | AC3 re-cut | **Re-cut honestly:** ALT-1 withdraws the no-refusal promise; ALT-2 promises ≤ 1 retry completion while the overlap is open; changing `G` also cuts the literal AC |
| D-R06 | AC6 re-cut | **Accept only as an explicit AC6 downgrade** (§6, §7): operator-mediated recovery under the existing nonce gate |
| D-R07 | Restart-mid-window | **A only as a named loss** (ALT-1: indefinite outage possible; ALT-2: route preserved until L2); not "exposure ≤ G". A durable manifest cache does not repair nonce or route admission, so it is not the fix either |
| D-R08 | Pre-auth refusal journaling | **A with AC4/AC5 amendments, a defined consumer (cohort audit digest) and byte budget** (§2.8) |
| D-R09 | Dual-leaf serving | **If ALT-1: later story `later-dual-leaf-overlap`. If ALT-2: in scope** (it is the alternative) |
| D-R10 | Push-on-apply | **A for bounded propagation only** (queue once per changed artifact per eligible peer; no equal-version echo; isolated retries); it is **not** a bound on skew; if the accepted healthy-path guarantee needs it, it ships before that guarantee's sign-off |
| D-R11 | Topology | **Document observed topology; reject a full-mesh bound.** A roster is not a live mesh; scheduling jitter, serialized service and partitions are unbounded |
| D-R12 | Floor failure | **A:** no durable floor, no success ACK; retry re-runs the transaction; durable-then-failed-projection is idempotent on retry |

**New D-rows demanded by the review:**

| ID | Question | Options | Recommendation |
|---|---|---|---|
| **D-R13** | Replay identity across restart (re-rules D-23-7-09 A "one integer") | A persist the tuple `{version, hash, schema}` in the same atomic write · B keep the integer and **disclaim** same-version-fork and schema-downgrade protection across restart | **A** |
| **D-R14** | Recovery from old disk snapshots, restored v1 files and older binaries | A out of the trust boundary; one-way v2 door recorded; runbook quarantine · B independent high-water mark (external counter/witness) | **A**; record the one-way door in the release that ships 23-7 |
| **D-R15** | **Alternative** | **ALT-1** best-effort (§3) · **ALT-2** recovery-preserving overlap (§4) · ALT-1 now then ALT-2 | **ALT-1 now, ALT-2 as the next increment**; if the product promise is outage-free routine renewal, ALT-2 directly |
| D-R16 | ALT-1 swap timing | A `H = 0` (literal story, maximal cut risk) · B `H =` candidate `confirmation_interval()` (heuristic, §3.2) | **B**, stated as a heuristic |
| D-R17 | ALT-2 second identity, `M`, fleet precondition | operator-configured `retiring_*` paths; `M` default 24 h (config) vs memory retention; fleet-wide upgrade first | configured paths; `M` default 24 h, shorter for compromise; precondition recorded |
| D-R18 | `CODE_MANIFEST_REFUSED` | new code · class in `data` under `CODE_INTERNAL` | new code (`data` if the table is frozen) |
| D-R19 | Refusal event placement | cohort audit digest (recommended) · kind-22 per refusal | digest; dial side keeps kind-22 |
| D-R20 | CA roots required for the typed `CertPostGraceReject` | A required (narrows the story join, claim becomes honest) · B typed whenever promoted subject (over-claims with `ca_roots` unset) | **A**, recorded as an amendment of the join |
| D-R21 | Pin entry refactor (one map entry) | A one entry · B seqlock around two maps | A |
| D-R22 | Handshake admission limits | `max_inflight_handshakes` 64, per-IP 8 (config) | A |
| D-R23 | Boot floor raise fails | refuse to start · start in RepairOnly | **refuse to start** |

## 11. v1.1.0 position

Ship **v1.1.0 without 23-7** (operator approval stands; no tag without an explicit go). The release notes/RELEASE-HOLDS must keep, verbatim in claim:

1. **Row 2 / clause (c.2):** a signed reissue can change a **peer's declared pin** with the existing overlap; **the daemon cannot hot-rotate its own serving and dialing leaf in production**; `swap_serving_cert` has no production caller. No claim that "certificate rotation covers this host's own leaf".
2. **Row 12 clause (iii):** the **listener accepts any active pin** (flat, not SAN-scoped); dialing is peer-scoped. No `CertPostGraceReject`, no SAN/PKI-profile migration claim.
3. **Row 20 fence half stays open:** pins are durable only **once the write succeeds**; a failed fence write can leave a restart unprotected, and the pre-23-7 crash gap before the fence is written remains.
4. **The separate local-writer integrity boundary** (a uid-level writer can rewrite PEMs, config, manifest and pin file).
5. The shipped 14-2a behaviour is unchanged and must not be over-described: peer windows use the shipped `T_grace` (5 s cold floor) and there is **no durable manifest replay floor** (a restarted member's floor is its on-disk version).

[UNVERIFIED] exact wording of these rows on current main; the scribe confirms at release-notes time.

## 12. Review checklist for the next independent review

1. No code path publishes an identity without the token; callers == boot + reconciler (grep test).
2. The deadline wake and the normal wake are the same function with the same re-reads; expiry consumed once and read by every phase; results of a stale epoch/route generation fenced.
3. Floor: `floor_durable` only in admission; Confirmed and `issue_reissue` covered; tuple compare at equal version; RepairOnly cache not fresh; failure injected at each persisted step.
4. Fence lifted only by a snapshot covering the current `narrow_seq`; B-fence documented as no-second-error.
5. Typed class survives every hop (state → gate → NACK data → `A2AError` → `PushOutcome` → courier); old-responder `Unclassified`; no string parsing.
6. Courier: one job per peer; digest service separate; only cancel exits.
7. `pin_decision` is a single entry read; no second map read anywhere in a verifier path.
8. Scoped binding derived from the negotiated cert; same function as the verifier; control frames re-checked; no session-revocation claim.
9. Pre-auth path: zero per-connection appends, byte budget, claimed vs authenticated labelled, sink failure non-fatal, work limits enforced and *tested*, not credited from existing gauges.
10. ALT-2 only: hint grammar, default rule, signature-scheme fallback, retry safety proved by the S6 spike, ack guards (identity, nonce, epoch, route_gen), retirement criteria, restart cases, fleet precondition recorded.
11. Every plant has a decision witness; model vs loopback vs daemon vs real-time layers named per claim; legacy timing legs not called virtual.
12. Records: every AC downgrade in §6 appears verbatim in the story/ADR/RELEASE-HOLDS before S1.

## 13. Open questions and what I could not verify

* Ruling on D-R15 (the alternative) and D-R13/D-R14/D-R16..D-R23.
* [UNVERIFIED by me, taken from RevD237]: the pinned rustls/tokio-rustls behaviour on late client-cert alerts (needs the S6 spike), per-dial client-config construction, `router.rs:1371-1409` nonce path, the `tofu.rs:1132-1170, 1248-1269` `pending.rotating` refusal of re-pin approval, `main.rs:13862-13891` boot reconciliation demanding both pins and `file.peers`.
* [UNVERIFIED]: whether the A2A NACK code table is ABI-ratified; whether an established connection's frames re-read the pin; the audit reader that will consume the digest; per-peer dial rate bound; whether file-vs-config pin conflict at P's boot is `PinPromotionNotCarried` or reseed (runbook test decides step 4); the main binary size after PRs #65-#68 beyond the given 39,035,352 B; the paused branch's integration-test line count; mixed-fleet detection.
* Not done: any build, test, plant, or git operation.

## 14. Revision 1 (superseded) and why

Revision 1 (same file, earlier today) proposed: a TLS **probe** as a per-leaf readiness oracle; X commits only after every edge peer's verifier accepted the prepared leaf; a **blind deadline swap** at `anchor + max(t_stale_prev, t_stale_new)`; `G = cold + max(I_in_force, I_new)`; floor-before-ACK with a `Booting` gate; per-peer courier outcomes; a refusal aggregator with a global token bucket; and "unavailability ≤ `max(0, D_fb + I_prev − G)`".

Why it was withdrawn (RevD237, all accepted): the shipped listener drops the socket without `close_notify`, so clean EOF is not a positive signal and bare EOF proves nothing about client auth or scoped admission; a no-frame leaf probe is not scheduled-pull readiness (nonce invalidation removes the window, flat listen scope, EKUs); the 3,600→30→rotation sequence defeats the cadence fix; a blind swap can permanently strand an unready peer and cut an already-ready one, so the published bound was false; probe evidence was not invalidated on supersession and concurrent rotators deadlocked on each other's *server* verifier; the floor was a push predicate, not a boot/ACK invariant; a bare version integer lost replay identity; the fence was lifted by any successful write; rejection classes did not survive the real `CODE_INTERNAL` reply path; recovery assumed "another holder exists" suffices; the declaration invariant was unenforceable. Pieces that survive: the floor-before-publish ordering, the epoch anchor idea (now one global epoch), per-peer courier isolation, the aggregator idea (now a digest with a byte budget), single owned identity snapshot, SAN rechecking at admission, and the model-explorer idea (now widened and separated from real-path tests).
