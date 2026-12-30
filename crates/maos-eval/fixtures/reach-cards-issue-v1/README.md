# reach-cards-issue-v1: how this Host issues its Agent Card (E39 story 39.4)

Written from the design contract (`card.issue`, `card.canonical_form`) by an author who saw no implementation, committed before the issuing code. `scenarios.json` holds boot, rotation and failure scenarios with symbolic key labels (the Host generates its keys); `card_form.json` what every emitted card must satisfy. `generate.py --check` rebuilds both.

## Choices this version settles, where the contract leaves them open

- `issuedAt` is not part of the card set's hash and is kept while the epoch is kept (the Host derives it from the epoch).
- The card set's hash excludes signatures and key ids: stage, promote and abandon do not raise the epoch.
- A second stage while a key is staged, and promote or abandon with nothing staged, are refused and change nothing.
- An unwritable epoch store refuses the start only when a new epoch must be written.
- Signatures and the row's key ids are listed current key first.
