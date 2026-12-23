---
description: "Publish an offer: lock the collateral and fix the principal, fee, and deadline in a new lending output."
---

# Create an offer

The borrower publishes an offer and locks the collateral that backs it. The collateral stays in the [lending](../contracts/lending.md) output until a repayment or a cancellation releases it, or a liquidation takes it. The principal is paid out only after a lender funds the offer.

The fields fixed by this transaction are the ones in [Offer parameters](../protocol/offer-parameters.md): the collateral amount, the principal, the fee rate, the protocol fee rate, and the deadline. The deadline is the current block height plus the chosen term.

The transaction also issues the two role tokens. One wallet input issues the borrower NFT and another issues the lender NFT. Each is a new asset with a single unit and no reissuance token, so a second unit can never be made.

The outputs come in a fixed order:

| Output | What it holds |
| --- | --- |
| 0 | The borrower NFT, paid to the borrower's wallet. |
| 1 | The lender NFT, paid to a [script auth](../contracts/script-auth.md) output bound to this offer. Only a transaction that also spends the offer can spend it. |
| 2 | An `OP_RETURN` with the program ID, the principal asset, the principal amount, the deadline height, the fee rate, and the protocol fee rate. |
| 3 | The collateral, paid into the new lending output. |

The inputs are tL-BTC from the wallet. They cover the collateral and the network fee. Whatever is left after both comes back to the wallet.

:::note[Two tL-BTC outputs are needed]

An input can issue only one new asset, so the wallet needs at least two tL-BTC outputs, even when one of them covers the whole collateral. A wallet that holds a single output has to split it first, and the app offers to do that by sending the output back to the same wallet as two. The app also returns the change from an offer as two outputs, so the next offer usually needs no split.

:::

<TxDiagram>

![Offer creation transaction](../schemas/borrower/create-offer.svg)

</TxDiagram>
