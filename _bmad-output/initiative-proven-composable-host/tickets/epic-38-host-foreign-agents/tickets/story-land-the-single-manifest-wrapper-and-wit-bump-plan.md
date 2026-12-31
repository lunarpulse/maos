---
title: "Land the single manifest, wrapper and WIT bump"
ticket: 1
status: in-review
---

## Decisions

- The model tables sit at `[capabilities.required.inference]` and `[capabilities.required.tool_call]`; the contract's
  wording allowed either that or a sibling of `required`. Confirmed by the operator, 2026-12-31.
- `CapabilitiesRequired` and `CliWrapperConfig` are unchanged, so the bump adds no kernel line: the raw parse
  accepts and validates the model tables, and the ACP keys are taken out before the strict wrapper parse.
- A component importing `inference` or `tool-call` is refused `incompatible_world` until 38.8 serves them.
- The planted-red list counts 14 malformed manifests; the verify line names 11. All 11 have their own test.

## Operator decisions

- 2026-12-31: the ABI bump `38.1-manifest-10-wrapper-3-wit-2.5.0` is ratified, on the condition that before the
  v1.2.0 tag story 38.8 exercises the `inference` and `tool-call` interfaces of `maos:spirit@2.5.0` with a real guest
  (`RELEASE-HOLDS.md` row 38-1.a). `infer-error` and `tool-error` are WIT variants, so adding a case after release
  breaks compatibility. Until the tag, a shape correction found by 38.8 is possible and needs a new ruling.
- 2026-12-31: the model tables stay under `[capabilities.required]`.
- 2026-12-31: the `[cli_wrapper]` schema 2 entry, shipped in v1.1.0 while `proposed`, is corrected to ratified
  (approved 2026-11-21).
