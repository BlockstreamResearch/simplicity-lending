---
description: The offer itself. Holds the collateral until the offer is cancelled, repaid, or liquidated, and releases a share of it with each partial repayment.
---

# Lending

The lending program is the offer. Collateral sits in its output from the moment the offer is published. Each partial repayment releases a share of it, and the rest stays until the offer is cancelled, repaid in full, or liquidated.

## Where it is spent

[Publishing](../borrower/create-offer.md) an offer creates this output. Of the other rows of [Actions](../protocol/actions.md), [cancelling](../borrower/cancel-offer.md), [funding](../lender/fund-offer.md), [repaying](../borrower/repay.md), and [liquidating](../lender/liquidate.md) spend it. Claiming the principal and claiming the repayment do not.

## Parameters

These values are fixed when the offer output is created. Changing any of them produces a different address. The collateral, principal, rates, and deadline are the terms described in [Offer parameters](../protocol/offer-parameters.md). The remaining values connect this output to the other contracts.

| Parameter | Type | What it fixes |
| --- | --- | --- |
| `COLLATERAL_ASSET_ID` | `u256` | Asset locked as collateral. |
| `COLLATERAL_AMOUNT` | `u64` | Amount of that asset locked in the offer. |
| `PRINCIPAL_ASSET_ID` | `u256` | Asset the lender pays and the borrower repays. |
| `PRINCIPAL_AMOUNT` | `u64` | Amount of that asset the lender pays. |
| `PRINCIPAL_INTEREST_RATE` | `u64` | Fee rate in basis points. |
| `PROTOCOL_FEE_RATE` | `u64` | Share of the fee paid to the protocol, in basis points. Zero means the whole fee goes to the lender. |
| `LOAN_EXPIRATION_TIME` | `u32` | Deadline as a Liquid block height. |
| `BORROWER_NFT_ASSET_ID` | `u256` | Token that authorizes the borrower. |
| `LENDER_NFT_ASSET_ID` | `u256` | Token that authorizes the lender. |
| `LENDER_VAULT_TAPLEAF_HASH` | `u256` | Program and parameters of the lender's repayment vault. The vault's state is not included, so the same value covers the vault at any supplied amount, active or finalized. |
| `PROTOCOL_FEE_VAULT_TAPLEAF_HASH` | `u256` | The same for the protocol fee vault. |
| `PRINCIPAL_OUTPUT_SCRIPT_HASH` | `u256` | Script of the output that receives the principal. |

## Spending paths

Whether the offer is active, and how much debt remains, are not among those parameters. The output's script depends on them as well, so funding and every partial repayment move the offer to a different script. A repayment or a liquidation names the remaining debt as `current_debt`, and the contract accepts the spend only when this input's script hash is the hash for that debt. A pending offer always stores the whole debt, the principal plus the fee, so funding and cancelling do not name an amount.

| Path | Witness | What it checks |
| --- | --- | --- |
| [Funding](../lender/fund-offer.md) | none | The input is still the pending offer and holds the original collateral. The collateral returns at the same amount on an output marked active. The lender NFT is presented and returned at amount 1. The principal is paid, for `PRINCIPAL_AMOUNT`, to `PRINCIPAL_OUTPUT_SCRIPT_HASH`. `PROTOCOL_FEE_RATE` is at most 10000 basis points. Any block height is accepted. |
| [Cancelling](../borrower/cancel-offer.md) | none | The input is still the pending offer and holds the original collateral. The borrower NFT and the lender NFT are burned. The collateral may leave the contract. |
| [Partial repayment](../borrower/repay.md#repay-a-part) | `current_debt: u64`, `amount_to_repay: u64` | The offer is active, and the input holds the collateral that earlier repayments have not released. `amount_to_repay` is greater than zero and less than `current_debt`. A share of the collateral, in proportion to the payment against the whole debt, may leave the contract. The rest stays, on an output that is still active and stores the reduced debt. The borrower NFT is returned. The fee is taken before the principal. The lender's share, which must be greater than zero, lands on the lender's [asset auth vault](./asset-auth-vault.md), which the first repayment creates and later ones extend. The protocol fee share lands on its own vault only when it is greater than zero, and that vault is finalized once the protocol fee is paid in full. |
| [Full repayment](../borrower/repay.md#repay-in-full) | `current_debt: u64` | The offer is active, and the input holds the collateral that earlier repayments have not released. The borrower NFT is burned, and the remaining debt is paid into the vaults. This path finalizes the lender's vault, and the protocol fee vault as well if any of that fee is still unpaid. The collateral may leave the contract. |
| [Liquidation](../lender/liquidate.md) | `current_debt: u64` | The offer is active, and the input holds the collateral that earlier repayments have not released. The transaction's block height has reached `LOAN_EXPIRATION_TIME`. This is the only path that reads the deadline. The lender NFT is burned. The collateral may leave the contract. |

These paths read assets, amounts, scripts, and, for liquidation, the block height. Liquidation does not check the vaults. After a partial repayment, the lender's vault has to be emptied in the same transaction, or what is left in it stays locked. [Asset auth vault](./asset-auth-vault.md) explains why.

## Source

- [`crates/contracts/simf/lending.simf`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/simf/lending.simf)
- [`crates/contracts/src/programs/lending/params.rs`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/src/programs/lending/params.rs)
- [`crates/contracts/src/programs/lending/witness.rs`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/src/programs/lending/witness.rs)
