# reach-cards-issue-v2: how this Host issues its Agent Card (E39 story 39.4)

Replaces `reach-cards-issue-v1`, which stays frozen. Version 1 kept the epoch while the card set was unchanged. After a restore that brought back the earlier epoch file and the earlier configuration, it therefore expected an epoch below the floor of every peer that had seen the lost one. The contract says a restore cannot do that (`own_card_epoch`), and the Host cannot tell a restored data root from an unchanged one.

`scenarios.json` holds boot, rotation, restore and failure scenarios with symbolic key labels (the Host generates its keys); `card_form.json` what every emitted card must satisfy, as in version 1. `generate.py --check` rebuilds both. Written from the contract before the code it grades was changed, by the author of that change.

## Choices this version settles

- Every start takes a new epoch, `max(stored + 1, now)`, and stores it before a card is served.
- An unwritable epoch store therefore refuses every start.
- A second stage while a key is staged, and promote or abandon with nothing staged, are refused and change nothing.
- Signatures and the row's key ids are listed current key first.

## Stated limit

After a restore, a start whose clock has not passed the highest epoch a peer saw issues an epoch below it. This happens when the clock was set back, and also when several starts within one second took epochs ahead of the clock. One scenario records each; the generator refuses any other scenario in which an epoch does not rise.
