---
description: Holds a repayment until the authorized party withdraws it, and accepts further payments while it is active.
---

# Asset auth vault

An asset auth vault holds one asset and lets an authorized party add to it or take from it. While the vault is active, funds can be added and a part can be withdrawn. Once it is finalized, the only remaining action is to withdraw everything. A vault that burns its keeper asset can also be emptied while it is active, once its liquidation height is reached.

## Where it is spent

A repayment creates or extends up to two vaults, both holding the principal asset. The lender's vault receives the lender's share of the fee and then the principal, and [Lending](./lending.md) requires it on every repayment. The protocol fee vault receives the protocol fee. It is created by the first repayment that pays a non-zero protocol share and extended only by repayments that pay one, so an offer with a zero protocol fee rate never has it. The lender can take a part of their vault while it is active, and empties it once it is finalized, as [Claim repayment](../lender/claim-repayment.md) describes. The protocol fee vault is spent the same way by whoever holds its keeper asset. It is finalized as soon as the protocol fee is paid in full, which can happen while the loan is still active.

The lender's vault is authorized by the lender NFT, and taking the whole balance burns that token. The protocol fee vault is authorized by a separate keeper asset, which does not have to be burned. Adding funds to either vault is authorized by the borrower NFT. The last supply to the lender's vault burns that token. The protocol fee vault does not require the burn, because the borrower may still need the token for later repayments.

[Liquidating](../lender/liquidate.md) a loan burns the lender NFT as well. If the loan was partially repaid, whatever is still in the lender's vault has to be withdrawn in the same transaction. Otherwise it stays locked, because nothing else can authorize that withdrawal.

## Parameters

These values are fixed when the output is created. Changing any of them produces a different address. The active vault and the finalized vault are the same program with the same parameters.

| Parameter | Type | What it fixes |
| --- | --- | --- |
| `VAULT_ASSET_ID` | `u256` | Asset the vault holds. |
| `KEEPER_AUTH_ASSET_ID` | `u256` | Asset that authorizes a withdrawal. |
| `WITH_KEEPER_ASSET_BURN` | `bool` | A full withdrawal burns the keeper asset. When clear, the vault cannot be withdrawn on liquidation. |
| `SUPPLIER_AUTH_ASSET_ID` | `u256` | Asset that authorizes adding funds. |
| `WITH_SUPPLIER_ASSET_BURN` | `bool` | The last supply burns the supplier asset. |
| `SUPPLY_GOAL` | `u64` | Total amount the vault receives before it is finalized. For the lender's vault it is the whole debt minus the protocol fee, and for the protocol fee vault it is that fee. |
| `LIQUIDATION_HEIGHT` | `u32` | Block height from which an active vault can be withdrawn on liquidation. The lender's vault uses the loan's deadline. |

## Spending paths

Whether the vault is active, and how much has been supplied to it so far, are not among those parameters. The output's script depends on them as well, so every supply moves the vault to a different script. A spend of an active vault names the supplied amount as `already_supplied`, and the contract accepts it only when this input's script hash is the hash for that amount. Withdrawing a part does not change `already_supplied`. A finalized vault has always received `SUPPLY_GOAL`, so withdrawing everything does not name an amount.

| Path | Witness | What it checks |
| --- | --- | --- |
| [Supply](../borrower/repay.md#repay-a-part) | `input_supplier_index: u32`, `output_supplier_index: u32`, `vault_output_index: u32`, `already_supplied: u64`, `amount_to_supply: u64` | The vault is active. `amount_to_supply` is greater than zero and less than the amount left to reach `SUPPLY_GOAL`. The balance grows by `amount_to_supply`, on an output that is still active and stores the new supplied amount. The input and the output at the supplier indexes both carry `SUPPLIER_AUTH_ASSET_ID`, at the same amount. |
| [Final supply](../borrower/repay.md) | `input_supplier_index: u32`, `output_supplier_index: u32`, `vault_output_index: u32`, `already_supplied: u64` | The vault is active. The balance grows by exactly the amount left to reach `SUPPLY_GOAL`, on an output marked finalized. The input and the output at the supplier indexes both carry `SUPPLIER_AUTH_ASSET_ID`, at the same amount. When `WITH_SUPPLIER_ASSET_BURN` is set, that output is an `OP_RETURN`. |
| [Withdraw part](../lender/claim-repayment.md#claim-a-part) | `input_keeper_index: u32`, `output_keeper_index: u32`, `vault_output_index: u32`, `already_supplied: u64`, `amount_to_withdraw: u64` | The vault is active, and `amount_to_withdraw` is strictly less than the balance. The remainder stays under the same script. The input and the output at the keeper indexes both carry `KEEPER_AUTH_ASSET_ID`, at the same amount. |
| [Withdraw all](../lender/claim-repayment.md#claim-in-full) | `input_keeper_index: u32`, `output_keeper_index: u32` | The vault is finalized. The input and the output at the keeper indexes both carry `KEEPER_AUTH_ASSET_ID`, at the same amount. When `WITH_KEEPER_ASSET_BURN` is set, that output is an `OP_RETURN`. The balance may leave the contract. |
| [Withdraw on liquidation](../lender/liquidate.md) | `input_keeper_index: u32`, `output_keeper_index: u32`, `already_supplied: u64` | The vault is active, and `WITH_KEEPER_ASSET_BURN` is set. The transaction's block height has reached `LIQUIDATION_HEIGHT`. The input and the output at the keeper indexes both carry `KEEPER_AUTH_ASSET_ID`, at the same amount. That output is an `OP_RETURN`. The balance may leave the contract. |

## Source

- [`crates/contracts/simf/asset_auth_vault.simf`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/simf/asset_auth_vault.simf)
- [`crates/contracts/src/programs/asset_auth_vault/params.rs`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/src/programs/asset_auth_vault/params.rs)
- [`crates/contracts/src/programs/asset_auth_vault/witness.rs`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/src/programs/asset_auth_vault/witness.rs)
