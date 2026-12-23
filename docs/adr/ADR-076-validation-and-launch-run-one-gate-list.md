---
id: ADR-076
title: Validation and launch run one gate list
status: Accepted
date: 2026-12-21
---

# ADR-076 — Validation and launch run one gate list

## Decision

**A validation verdict is the launch verdict, by construction** (spine AD-23, epic 35 C-7 and C-8, story 35.7, lane A4;
operator rulings D-35.7-01 to -20 at their recommended options, plan Questions 1 to 8). One ordered gate list in
`crates/maos-bin/src/launch_preflight.rs` calls the function installed boot already calls for each gate, without a side
effect, and returns one disposition `{outcome: accepted | held | refused, code, warnings, failures: [{gate, code}], skipped,
effects}`. Installed boot evaluates it once per member in cast order and loads through `admission::admit_launched`, which
skips the gates the list ran; `maos preflight --config <host.toml>` evaluates it over the same cast; `maos-spirit validate
--host <host.toml> --package <file>` runs `maos preflight` and relays its JSON and exit code.

- **The list (D-35.7-02 A).** In order: the package verifies (`verify_installed_launch`: signature, vetting, compliance
  envelope, held component); the anchored publisher pin (`installed_spirits::anchored_pin`); the manifest
  (`gate_manifest`); the launch artifact (the installed name is the signed manifest's, the Host has an engine, the held
  component matches the signed receipt); provider pins (`check_gated_pins`); declared skills; consent recipients; the
  promotion bus; the archived-predecessor migrator (`refuse_without_migrator`); model provenance
  (`check_model_provenance`); budget standing (`BudgetGate::standing`); the recorded yank, hold and revocation; and the
  runner compile. Every failing gate is listed; a failed verification skips gates 2 to 13, a failed manifest skips 4 to 13.
  `resolve_launch` and `prepare_spawned` need the live runtime and stay boot-only.
- **Precedence.** `refused` (the first failing gate's code) over `held` (`launch_held`) over `accepted`. A held member
  whose component does not compile is `refused`.
- **Data, not rows.** The list writes nothing. What boot used to journal inside a gate (the model-provenance row, the
  `unbudgeted` warning row) comes back as `effects` and boot applies them for accepted and held members only, so the log is
  the one boot always wrote; `maos preflight` discards them (D-35.7-01 A).
- **Codes (D-35.7-07 A).** A new family `launch_`: `launch_compile_failed` (both runner refusals, the detail names an
  unsupported import: Q3), `launch_revoked`, `launch_gate_unavailable` (a gate that cannot be evaluated refuses, never admits)
  and the hold code `launch_held`; warnings `yanked` and `unbudgeted`. Existing gate codes are unchanged.
- **The compile gate (D-35.7-10 B).** `maos_wasm_host::compile` holds the runner's engine configuration, its timeout and
  both late refusals; the runner calls it and so does `maos-wasm-runner --compile-check`, which the list starts in a T2
  child (`launch_compile.rs`, `spawn_wasm_t2_and_bridge`) so untrusted bytes are not compiled in the daemon. Exit 0 accepts,
  2 and 3 are `launch_compile_failed`, anything else is `launch_gate_unavailable`.
- **Readers (D-35.7-04 A, -05 A).** The hold file, the `registry-yank-policy` rows (latest per `(spirit_id, version)`,
  through a read-only log) and the CRL file (`latest.signed.json`, parsed with the kernel's public parser against the trust
  anchor) are read; none is written. Boot reads the CRL file before installed boot with the same reader.
- **The catalog (D-35.7-09 A).** `provider_catalog::build` constructs the provider catalog and drivers for `serve` and for
  preflight; no request is sent.
- **The Host file.** `host_config::resolve_for_serve` is the one function that loads, overlays and reconciles the file and
  selects the cast; `boot_host_config` and `maos preflight` both call it, so a bad file is refused with the same
  `host_config_*` code, exit 78 (ADR-071, amended).
- **The verb and the document (D-35.7-12, -13, -18, -20).** `maos preflight --config <host.toml> [--installed <name> |
  --package <signed-package.json>]`, a network-build verb; the document `maos.preflight.v1` lists the cast's installed members
  in boot order (`--installed` outside the cast and `--package` outside the cast are evaluated last). Exit 0 when every
  requested member (every member when none is requested) is accepted, 1 held or refused, 2 an input it cannot read, 78 a Host
  file `maos serve` would refuse. `--package` installs the signed package offline into a scratch registry root
  (`install_signed_package_offline`), evaluates it in its cast member's place, and leaves the Host's registry root
  byte-identical.
- **`validate --host` (D-35.7-14 C).** `maos-spirit validate --host <host.toml> --package <file>` finds `maos` through
  `MAOS_BIN_PATH`, then the sibling of its own executable, never `PATH`. `--host` with the unsigned `--manifest/--artifact`
  pair is refused exit 2 naming the publisher pin as a launch gate. `validate` without `--host` keeps its checks and prints that
  its result does not guarantee launch.
- **Observability (D-35.7-08 C).** Boot keeps each member's disposition (`InstalledSpirits::dispositions`) and writes one
  `launch.<name>:<outcome>` row, ids and codes only.
- **The proof (D-35.7-15 A, -16 A).** `tests/launch_parity_35_7.rs` boots a real `maos serve` and runs the real `maos
  preflight` over one Host file per case (one refusal per gate the Host file can reach, a recorded `warn` yank, a revoked
  identity, a held member, the two-failure order, an unbudgeted member under `refuse`, the runner's own compile of the same
  bytes) and requires `(outcome, code, warnings)` equal. The leg `claim.hole5.launch_parity` re-derives the same agreement in
  process on every build shape and OKR-1 hole 5 is `closed` with it.

## Boundaries

What stays, and is named, is `RELEASE-HOLDS.md` row 35-7.a: `validate` without `--host`; a yank the Host has not yet
observed; Spirits loaded through `maosctl load`, `maos run`, the spawned lifecycle or a workflow; Host state that changes
between preflight and boot; boot steps that need the live runtime; the compile proved once, in a separate child (K6's cold
start is doubled, not measured); `known_recipient` judged with an empty loaded set; the encrypted-file credential store,
which preflight cannot read; `registered` as a mirror of two boot insertions; and the gates the corpus cannot drive from a Host
file. The claim is the Host file's cast at the time preflight ran, never that a Spirit will launch.

## Consequences

- A gate E38 or E41 adds joins `launch_preflight::evaluate` and the corpus, and boot gains it with no second edit.
- `BREAKING.md` records the earlier compile refusal and the CRL boot order.
- `maos preflight --upgrade` (story 35.8) runs this list over the whole cast.

## Amendment — story 35.8 (`maos preflight --upgrade`)

Amended 2026-12-21 by `pch/35.8`, in the same change as the code it governs. It supersedes the last Consequences line above
(`--upgrade` is built) and adds one mode to the verb; the gate list, the `maos.preflight.v1` document and the exit rule of the
verb without `--upgrade` are unchanged.

- **`--upgrade` (D-35.8-17 A).** `maos preflight --config <host.toml> --upgrade` reads the Host file through the same
  `host_config::resolve_for_serve` and prints one document, `maos.preflight-upgrade.v1` (D-35.8-11 A): `members`, `endpoints`,
  `workers`, `subjects` and `findings` `{section, subject, code, severity, fix}`. With `--installed` or `--package` it is a
  usage error (exit 2): one question per run.
- **One rule per question.** An installed member's disposition is `launch_preflight::evaluate`; a manifest member's
  (D-35.8-19 A) is `launch_preflight::evaluate_manifest`, the manifest gate and gates 5 to 11 through the same
  `admission_gates` function, with no signed package; a configured endpoint is judged by `outbound_io::Judge`, which builds the
  allowance boot builds for the class (the flag rule of each class is one library function, `flag_policy`,
  `registry_flags`, `allow_private_flag`, `otlp_allow_private`, and the boot builders call them: the OTLP rule moved out of the
  binary-only `otel_wiring`) and resolves names with the class's own resolver (D-35.8-03 A, -04 A); a Worker's bindings come
  from `worker_spawn::worker_view`, built from the readers launch uses (`take_worker_section`, `parse_worker_config`,
  `grant_signing_key`, `bound_models`, `unbound_providers`) (D-35.8-07 A).
- **Exit rule (D-35.8-02 B).** Story 7's: 1 when a member is held or refused or an endpoint or source fails, 0 with warnings
  only, 2 for an input it cannot read, 78 for a Host file `serve` refuses. A source the report cannot read is a failure, never a
  clean report.
- **Authority.** The report decides nothing: boot's own decision stays authoritative, and the document says so. The control
  row is `upgrade_report` (`closed`, D-35.8-12 B); what the report does not claim is `RELEASE-HOLDS.md` row 35-8.a.
