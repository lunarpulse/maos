---
title: "Land the single manifest, wrapper and WIT bump"
ticket: 1
status: in-review
---

## Decisions

- The model tables sit at `[capabilities.required.inference]` and `[capabilities.required.tool_call]`; the contract's
  wording allowed either that or a sibling of `required`. Publisher-visible: confirm at ratification.
- `CapabilitiesRequired` and `CliWrapperConfig` are unchanged, so the bump adds no kernel line: the raw parse
  accepts and validates the model tables, and the ACP keys are taken out before the strict wrapper parse.
- A component importing `inference` or `tool-call` is refused `incompatible_world` until 38.8 serves them.
- The planted-red list counts 14 malformed manifests; the verify line names 11. All 11 have their own test.

## Open

- The ABI ratification entry is `proposed`. The story does not land until the operator ratifies it, and
  `maos-wasm-host::wit_corpus wit_package_version_has_one_ratified_entry` fails until then.
