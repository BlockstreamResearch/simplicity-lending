---
description: Accumulates the protocol fees in one output. Anyone can add to it, and only one key can withdraw.
---

# Fee collector

The fee collector accumulates the protocol fees in one output. Anyone can add to it, and only the holder of one key can withdraw from it.

## Where it is spent

The protocol fee of each offer is paid into that offer's own [asset auth vault](./asset-auth-vault.md). A separate service, the harvester, empties the finalized protocol fee vaults in batches and pays their balance here. A batch spends this output and recreates it with a larger amount, or creates it when there is none. A withdrawal spends it with a signature.

## Parameters

This value is fixed when the output is created. Changing it produces a different address.

| Parameter | Type | What it fixes |
| --- | --- | --- |
| `WITHDRAWAL_PUBKEY` | `Pubkey` | Key that signs a withdrawal. |

## Spending paths

| Path | Witness | What it checks |
| --- | --- | --- |
| Withdraw | `signature: Signature` | The signature over the transaction is valid for `WITHDRAWAL_PUBKEY`. The outputs are left unchecked. |
| Deposit | `output_index: u32`, `additional_amount: u64` | `additional_amount` is greater than zero. The output at that index keeps the script and the asset of this input, and its amount is larger by exactly `additional_amount`. No signature is required. |

## Source

- [`crates/contracts/simf/fee_collector.simf`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/simf/fee_collector.simf)
- [`crates/contracts/src/programs/fee_collector/params.rs`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/src/programs/fee_collector/params.rs)
- [`crates/contracts/src/programs/fee_collector/witness.rs`](https://github.com/BlockstreamResearch/simplicity-lending/blob/main/crates/contracts/src/programs/fee_collector/witness.rs)
