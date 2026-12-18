---
description: Withdraw the lender's share of the repayment from the asset auth vault, in part while the loan is active or in full once it is repaid.
---

# Claim repayment

The lender's share of the [repayment](../borrower/repay.md) sits in an [asset auth vault](../contracts/asset-auth-vault.md): the lender's part of the fee and the principal. The protocol fee, if the offer has one, stays in its own vault. The lender's vault is active while the borrower is still repaying, and it is finalized once the debt is repaid in full.

A claim can take a part of the vault or all of it. In both cases, tL-BTC inputs from the wallet pay the network fee, and the remainder comes back.

## Claim a part

After a [partial repayment](../borrower/repay.md#repay-a-part) the lender does not have to wait for the rest. The claim spends the active vault and the lender NFT. The NFT is returned, the claimed amount is paid to the lender, and the remainder goes back into the vault. The debt and the deadline stay the same, and the borrower can keep repaying.

An active vault cannot be emptied this way, so at least the smallest unit of the asset has to stay in it. The app claims everything except that unit.

<TxDiagram>

![Partial repayment claim](../schemas/lender/partial-claim.svg)

</TxDiagram>

## Claim in full

Once the offer is [repaid](../protocol/actions.md), the claim spends the finalized vault and the lender NFT. The NFT is burned, and the whole balance is paid to the lender.

<TxDiagram>

![Full repayment claim](../schemas/lender/final-claim.svg)

</TxDiagram>

If the loan is liquidated instead, the vault is emptied in the [liquidation](./liquidate.md) transaction.
