---
description: What a lender reads in an offer before funding it. Reviewing moves no funds.
---

# Review an offer

A lender reads an open offer before sending principal: collateral, loan amount, fee, and term. The app also shows the loan-to-value. Those are defined in [Offer parameters](../protocol/offer-parameters.md).

The app lists the offers an indexer found on the chain. The indexer accepts an offer only when the [transaction that published it](../borrower/create-offer.md) has the expected layout and issues each role token as a single unit that can never be reissued.

:::warning[An offer from another source needs the same check]

The lending contract knows the role tokens only by their asset IDs. It cannot tell whether more units of them exist, and whoever holds another unit of the lender NFT could claim the repayment or the collateral in the lender's place. Before funding an offer that did not come from the indexer, check the transaction that created it.

:::

Funding is a separate transaction. Reviewing an offer does not move funds.
