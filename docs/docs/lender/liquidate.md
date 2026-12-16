---
description: Claim the collateral of an active loan that was not repaid by its deadline.
---

# Liquidate

Once an active loan reaches its deadline block, the lender can take the collateral. This is the only lending path that reads the deadline. Repayment stays valid at the same moment, and [Actions](../protocol/actions.md) describes how the first confirmed transaction wins.

The transaction spends the active [lending](../contracts/lending.md) output and the lender NFT from the wallet. The lender NFT is burned. The collateral still in the offer is paid to the lender. If the borrower repaid a part of the debt, the collateral released by those payments is no longer in the offer, and the lender's vault holds what has been paid and not yet [claimed](./claim-repayment.md#claim-a-part). That vault has to be emptied in the same transaction, because the burned NFT is the only token that opens it. The app does this together with the liquidation.

The principal output from funding stays where it is, so the borrower can still [claim it](../borrower/claim-principal.md). tL-BTC inputs from the wallet pay the network fee, and the remainder comes back.

The app offers this action on an active loan after the deadline block.

{/* TODO: replace the diagram, it does not show the lender's vault that is emptied after a partial repayment */}

<TxDiagram>

![Liquidation transaction](../schemas/lender/liquidate-offer.svg)

</TxDiagram>
