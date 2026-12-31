# reach-v1: the card, MCP wire and authority golden set (E39 story 39.0)

Frozen before any E39 code. A correction is a new version directory and an explicit regrade (operator decision OD-1).

## Authors and second readers

Three authors wrote from the design contract and the specification texts at the pinned commits only, with no Rust source and without each other's work: the card cases (`generate.py`), the card verifier (`tools/verify-agent-card/verify_card.py`, standard library) and the wire, authority and structure cases (`generate_wire.py`).

- The card verifier agreed with the card cases on 32 of 33 at first run. The one difference was an ambiguity of the format (what `floor_after` reads when the stored floor is unreadable); the wording and that output line were fixed, no expected file.
- `a2a-sdk` 1.4.1 (`create_signature_verifier`) agrees on every card whose verdict is the signature's alone, except `spec_form_signed_ok`, `sdk_form_signed_differs_refused` and `spec_worked_example_canonical`: in those the specification's canonical bytes and the SDK's differ, which is what they test. The SDK accepts `jku`, `jwk`, `x5c` and unprotected headers; the Host refuses them.
- Every core MCP request body validates against `schema/2026-07-28/schema.json` of the pinned commit. The Tasks extension methods have no schema there.

## Two questions the story asks

1. **A card with `securitySchemes` and no `securityRequirements`:** the SDK client accepts it and builds, but its `AuthInterceptor` returns without attaching any credential. A caller using it sends no bearer. Under OD-3 B the outside caller of the case must set the `Authorization` header itself.
2. **Does a verified principal keep the `scope` claim:** yes when it is a string (`maos-sso` copies every string claim into `attributes`). An array `scp` is dropped until 39.6 joins it.

# Case format of `crates/maos-eval/fixtures/reach-v1/` (card cases)

cards/<case-id>.json  — one input, UTF-8 JSON object:
{"case": "<case-id>", "clause": "<where the rule comes from: 'contract card.<field>' or 'A2A specification.md:<lines>'>",
 "now": "2026-12-29T00:00:00Z",
 "peer": {"keys": [{"jwk": {"kty":"EC","crv":"P-256","x":"<b64url>","y":"<b64url>"}, "retire_after": "<ISO 8601 UTC>" | null}], "card_version": "<str>" | null, "origin": "https://peer.example:8443"},
 "floor": null | {"epoch": <int>, "card_sha256": "<hex>"} | "unreadable",
 "floor_writable": true | false,
 "etag": "<str>" | null,
 "card": "<the exact card bytes as fetched, as a JSON string>" }

expected/cards/<case-id>.json:
{"verdict": "verified" | "<code>", "floor_after": null | {"epoch": <int>, "card_sha256": "<hex>"}, "card_change_row": true | false}

Definitions (both authors use exactly these):
- Check order: size (more than 65536 bytes: card_too_large); strict JSON object, duplicate members refused (card_malformed); signatures; interface; epoch and floor; card_version.
- Signatures: `signatures` absent, empty, or more than 4 entries: card_unsigned. Before trying keys, drop pinned keys whose retire_after <= now; if none remain: card_key_retired. Then every entry in order must be an object with only `protected` and `signature`; an unprotected `header` member: card_header_untrusted; other members or a signature not 64 bytes after base64url: card_malformed; protected header must be strict JSON with members only from alg, kid, typ: any other (jku, jwk, x5u, x5c, crit, ...): card_header_untrusted; alg other than "ES256": card_algorithm_refused; typ present and not "JOSE": card_malformed. Each entry is tried against every remaining pinned key. kid never selects a key; if an entry whose kid equals a remaining key's RFC 7638 thumbprint verifies under no key: card_signature_invalid (even if another entry verifies). Otherwise if no entry verifies: card_key_unknown.
- The signed payload is the specification's canonical form (A2A §8.4.1: REQUIRED fields stay; explicitly set `optional` fields stay; default-valued plain fields and empty non-REQUIRED repeated/map fields are removed; `signatures` excluded; then RFC 8785 JCS). A signature made over any other form does not verify.
- Interface: `supportedInterfaces` must hold an entry with protocolBinding "JSONRPC" and protocolVersion "1.0" (else card_interface_missing) whose url has the same origin (scheme, host, port) as peer.origin (else card_origin_mismatch).
- Epoch: the extension is the entry of capabilities.extensions with uri "urn:maos:a2a:ext:card-epoch:v1"; params.epoch must be an integer 0..2^53-1 (else card_epoch_malformed). card_sha256 is the SHA-256 (hex) of the signed payload bytes.
  With an epoch: floor "unreadable": card_floor_unreadable; lower than floor.epoch: card_rolled_back; equal with a different card_sha256: card_changed_without_epoch; higher (or no floor): the floor becomes {epoch, card_sha256} unless every key that verified has a retire_after; if the floor must be raised and floor_writable is false: card_floor_unwritable.
  Without an epoch: no floor is kept or checked; floor_after equals floor.
- card_version: when peer.card_version is set and card.version differs: card_version_mismatch.
- card_change_row: true exactly when a stored floor exists, the card verified, the digest differs from floor.card_sha256 and the floor was not raised.
- floor_after is the floor after the operation: unchanged on every refusal; an "unreadable" floor is reported as null. For a card without an epoch and floor null it stays null.
- ETag and other HTTP cache data are never inputs to the verdict.

# Case format: wire, authority, structure


wire/mcp/<case-id>.json:
{"case": "<id>", "clause": "<spec file:lines or contract key>",
 "server": {"public_url": "https://host.example:8443", "exposed_aliases": ["writer","reader"], "origin_allow": []},
 "caller": null | {"name": "acme", "grants": ["writer"], "scopes": ["maos.task.run","maos.task.read"]},
 "setup": {"tasks": [{"taskId": "<id>", "owner": "<caller name>", "state": "working"|"input_required"|"completed"|"failed"}]},
 "request": {"method": "POST", "path": "/mcp", "headers": {..}, "body": {..JSON-RPC..} | null}}
expected/wire/mcp/<case-id>.json:
{"status": <int>, "headers": {"<name>": "<value or 'present' or 'absent'>"}, "body_subset": {..members that must be present with these values..} | null,
 "body_absent": ["<dotted member that must not appear>"], "tasks_created": 0|1}
authority/<case-id>.json and expected/authority/<case-id>.json use the same two shapes (with "face": "a2a"|"mcp" added to the input; "config" holds boot configuration for boot-refusal cases, expected {"boot": "refused", "code": "<code>"}).
structure/<case-id>.json: {"case","clause","assert": "crate_closure_excludes"|"tool_list_excludes"|"backend_trait_excludes", "crate": "maos-mcp-server" (for closure), "names": [..]}; no expected file is separate: expected/structure/<case-id>.json: {"holds": true}.

Extra input members used: `caller.token_claims` (mint the token from these) and `face`.

## How a runner compares

- `body_subset`: every member listed is present with that value, recursively; arrays have the same length.
- `tasks/get` of a held task: without the elicitation capability `inputRequests` equals `{}`; with it, `inputRequests` has exactly one key `halt-<n>` whose request is `elicitation/create`, mode `form`, `requestedSchema` `{"type":"object","properties":{}}`.
- A created task and a `tasks/get` result carry every member of `wire.mcp.task_fields` of the contract.
- `tasks_get_unknown_id` and `tasks_get_other_callers_task` answer with identical bodies.

## Choices this version settles, where the contract and the specification leave them open

- A refused `maos.run_task` argument (`idempotency_key_required`, a short key, `alias_not_granted`, `text_too_large`) is a tool execution error: HTTP 200, `result.isError` true.
- An unknown or foreign `taskId` is JSON-RPC -32602 with HTTP 200.
- The door's assertion header on a reach face is HTTP 403.
- A token with an array `scp` and no string `scope` succeeds once 39.6 joins the array.
- Both `tools/list` cases expect the same entry: the list does not differ by caller.
