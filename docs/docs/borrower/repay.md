---
description: Pay back the principal and the fee, in parts or all at once, and release the collateral locked in the offer.
---

# Repay

Once the loan is active and the principal has been [claimed](./claim-principal.md), the borrower pays back the debt: the principal and the fee together. It can be paid in one transaction or in several, and the total is the same either way. The app asks for an amount, up to the debt that is left, and shows how much collateral it releases.

The fee is settled before the principal. The offer's protocol fee rate sets the share of the fee that goes to the protocol fee vault, and the rest of the payment, including the principal, goes to the lender's vault. With a zero protocol fee rate there is no protocol fee vault, and the whole payment goes to the lender's vault. [Offer parameters](../protocol/offer-parameters.md) defines the fee, and [asset auth vault](../contracts/asset-auth-vault.md) is the output that holds each share.

## Repay a part

Any payment below the remaining debt is a partial repayment. The loan stays active, the debt goes down by the amount paid, and a share of the collateral comes back, in proportion to the payment against the whole debt. Take a loan of 1000 TEST with a fee of 50 TEST. A payment of 210 TEST is a fifth of the 1050 TEST owed, so it releases a fifth of the collateral and leaves 840 TEST to repay. With a protocol fee rate of 10%, 5 TEST of it go to the protocol fee vault and 205 TEST to the lender's vault.

Every payment has to leave something for the lender. The contract rejects one so small that all of it would go to the protocol fee.

The transaction spends the borrower NFT and the active [lending](../contracts/lending.md) output, plus enough of the principal asset to cover the payment. The borrower NFT is returned, because the next payment needs it. The remaining collateral goes back into the lending output, which now stores the reduced debt, and the released collateral is paid to the borrower. The first payment creates the lender's vault, and every later one spends that vault and adds to it. The protocol fee vault is created and extended in the same way, but only by payments that include a share of the protocol fee. The payment that completes that fee finalizes it. Any principal above the payment, and the tL-BTC left after the network fee, comes back to the wallet.

<TxDiagram>

![Partial repayment transaction](../schemas/borrower/partial-repay.svg)

</TxDiagram>

A partial repayment does not move the deadline. If the rest is not repaid by then, the lender can [liquidate](../lender/liquidate.md) the loan and take the collateral still in the offer. What has already been paid is not returned.

## Repay in full

A payment of the whole remaining debt closes the loan, whether it is the only one or the last of several. The transaction is built like a partial repayment, but the borrower NFT is burned and all the collateral left in the offer is paid back to the borrower. The lender's vault is finalized, and so is the protocol fee vault if any of that fee was still unpaid. [Actions](../protocol/actions.md) explains why this burn means the principal has to be claimed first.

<TxDiagram>

![Full repayment transaction](../schemas/borrower/final-repay.svg)

</TxDiagram>

After the deadline block, repayment and liquidation are both valid, as [Actions](../protocol/actions.md) describes.
