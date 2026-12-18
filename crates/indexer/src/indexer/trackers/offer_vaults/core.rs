use simplex::elements::ElementsNetwork;
use simplex::simplicityhl::elements::{OutPoint, Transaction};
use sqlx::PgConnection;
use std::collections::HashMap;

use crate::{
    db::DbTx,
    indexer::{
        cache::WatchCache,
        trackers::offer_vaults::{
            insert_offer_vault, insert_offer_vault_withdrawal, load_offer_vaults_cache,
            spend_offer_vault,
        },
        trackers::offers::{fetch_offer_parameters, update_offer_status},
    },
    models::{OfferStatus, OfferVaultModel, OfferVaultWithdrawalModel, VaultType},
};
use lending_contracts::programs::{
    asset_auth_vault::{AssetAuthVault, AssetAuthVaultParameters, AssetAuthVaultTxKind},
    lending::{LendingOffer, LendingOfferParameters, LendingOfferRepaymentScan},
};

/// Pre-spend vault Utxo amounts: `(lender_amount, protocol_fee_amount)`.
pub type VaultAmountsBefore = (u64, Option<u64>);

/// Pre-spend vault amounts keyed by offer_id for active offers in a transaction.
pub type VaultSnapshotsByOffer = HashMap<i64, Option<VaultAmountsBefore>>;

#[derive(Debug, Clone, Copy)]
pub struct VaultWatchEntry {
    pub offer_id: i64,
    pub vault_type: VaultType,
    /// Physical amount of this Utxo (may differ from `already_supplied` after a WithdrawPart).
    pub amount: u64,
    /// `already_supplied` storage slot value of the covenant — needed to reconstruct
    /// `AssetAuthVault::new_active` for classification.
    pub already_supplied: u64,
    pub is_finalized: bool,
}

pub struct VaultsTracker {
    cache: WatchCache<VaultWatchEntry>,
    network: ElementsNetwork,
}

impl VaultsTracker {
    pub async fn load(db: &mut PgConnection, network: ElementsNetwork) -> anyhow::Result<Self> {
        Ok(Self {
            cache: load_offer_vaults_cache(db).await?,
            network,
        })
    }

    /// The same tracker with its cache loaded from the DB again.
    pub async fn reloaded(&self, db: &mut PgConnection) -> anyhow::Result<Self> {
        Self::load(db, self.network).await
    }

    pub fn begin_block(&mut self) {
        self.cache.begin_block();
    }

    pub fn commit_block(&mut self) {
        self.cache.commit_block();
    }

    pub fn abort_block(&mut self) {
        self.cache.abort_block();
    }

    /// Process vault inputs in `tx`. Must run before `OffersTracker` inserts the
    /// continuing vault outputs (`index_repayment_vaults`) so the unique active-vault index
    /// is satisfied. Pre-spend amounts for classification are taken from a snapshot
    /// captured earlier in `TrackerRegistry::process_tx`.
    ///
    /// `repaying_offer_id` is the active offer spent at the repayment offer input, if any.
    /// Its vaults spent at the repayment vault inputs are supplied by that repayment, so they
    /// are only marked spent here: `OffersTracker` indexes their continuing outputs at the
    /// positions the covenant pins.
    pub async fn process_tx_spends(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        tx: &Transaction,
        block_height: u64,
        repaying_offer_id: Option<i64>,
    ) -> anyhow::Result<()> {
        for (input_index, input) in (0u32..).zip(&tx.input) {
            let Some(entry) = self.cache.get(&input.previous_output).copied() else {
                continue;
            };

            if repaying_offer_id == Some(entry.offer_id)
                && is_repayment_vault_input(&entry, input_index)
            {
                self.on_repayment_vault_spend(
                    sql_tx,
                    tx,
                    &input.previous_output,
                    entry,
                    block_height,
                )
                .await?;
            } else {
                self.on_vault_spend(sql_tx, tx, &input.previous_output, entry, block_height)
                    .await?;
            }
        }

        Ok(())
    }

    /// Return the current (pre-spend) amount held in a vault for the given offer, if tracked.
    pub fn get_vault_amount(&self, offer_id: i64, vault_type: VaultType) -> Option<u64> {
        self.cache
            .find(|_, e| e.offer_id == offer_id && e.vault_type == vault_type)
            .map(|(_, e)| e.amount)
    }

    /// Snapshot pre-spend vault amounts for an offer. Returns `None` when no lender vault exists,
    /// i.e. before the first repayment. The protocol fee amount is `None` while the offer has no
    /// protocol fee vault, which is always the case for a zero protocol fee rate.
    pub fn snapshot_vault_amounts(&self, offer_id: i64) -> Option<VaultAmountsBefore> {
        let lender = self.get_vault_amount(offer_id, VaultType::Lender)?;
        let protocol = self.get_vault_amount(offer_id, VaultType::ProtocolFee);

        Some((lender, protocol))
    }

    /// Index the vault outputs of a repayment found by the lending scanner: the lender vault
    /// always, the protocol fee vault only when the repayment carried a protocol share (the scan
    /// then reports its vout). A vault output either creates the vault or continues one that
    /// `process_tx_spends` already marked spent earlier in this transaction, so both cases are
    /// indexed the same way.
    pub async fn index_repayment_vaults(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        offer_id: i64,
        tx: &Transaction,
        scan: &LendingOfferRepaymentScan,
        offer_params: &LendingOfferParameters,
        block_height: u64,
    ) -> anyhow::Result<()> {
        self.index_repayment_vault(
            sql_tx,
            offer_id,
            VaultType::Lender,
            tx,
            scan.lender_vault_vout,
            scan.debt_after,
            offer_params,
            block_height,
        )
        .await?;

        if let Some(protocol_fee_vault_vout) = scan.protocol_fee_vault_vout {
            self.index_repayment_vault(
                sql_tx,
                offer_id,
                VaultType::ProtocolFee,
                tx,
                protocol_fee_vault_vout,
                scan.debt_after,
                offer_params,
                block_height,
            )
            .await?;
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn index_repayment_vault(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        offer_id: i64,
        vault_type: VaultType,
        tx: &Transaction,
        vout: u32,
        debt_after: u64,
        offer_params: &LendingOfferParameters,
        block_height: u64,
    ) -> anyhow::Result<()> {
        let vault_after = vault_type.get_vault(offer_params, debt_after);

        let output = tx
            .output
            .get(vout as usize)
            .filter(|output| vault_after.matches_output(output))
            .ok_or_else(|| {
                anyhow::anyhow!("{vault_type:?} vault output {vout} does not match the vault state")
            })?;
        let amount = output
            .value
            .explicit()
            .ok_or_else(|| anyhow::anyhow!("{vault_type:?} vault output {vout} is confidential"))?;

        self.index_vault(
            sql_tx,
            OutPoint {
                txid: tx.txid(),
                vout,
            },
            VaultWatchEntry {
                offer_id,
                vault_type,
                amount,
                already_supplied: vault_after.get_already_supplied_amount(),
                is_finalized: vault_after.is_finalized_offer(),
            },
            block_height,
        )
        .await
    }

    async fn on_repayment_vault_spend(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        tx: &Transaction,
        old_outpoint: &OutPoint,
        entry: VaultWatchEntry,
        block_height: u64,
    ) -> anyhow::Result<()> {
        spend_offer_vault(sql_tx, old_outpoint, block_height, tx.txid()).await?;
        self.cache.remove(old_outpoint);

        tracing::debug!(
            offer_id = %entry.offer_id,
            vault_type = ?entry.vault_type,
            "Vault Utxo supplied by a repayment; new output will be indexed by OffersTracker"
        );

        Ok(())
    }

    async fn on_vault_spend(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        tx: &Transaction,
        old_outpoint: &OutPoint,
        entry: VaultWatchEntry,
        block_height: u64,
    ) -> anyhow::Result<()> {
        let txid = tx.txid();

        // Reconstruct the vault contract to classify the spend.
        let offer_params = fetch_offer_parameters(sql_tx, entry.offer_id, self.network).await?;
        let vault_params = entry.vault_type.vault_parameters(&offer_params);

        let vault = if entry.is_finalized {
            AssetAuthVault::new_finalized(vault_params)
        } else {
            AssetAuthVault::new_active(vault_params, entry.already_supplied)
        };

        let kind = vault.classify_tx(tx);

        spend_offer_vault(sql_tx, old_outpoint, block_height, txid).await?;
        self.cache.remove(old_outpoint);

        match kind {
            Some(
                kind @ (AssetAuthVaultTxKind::WithdrawAll
                | AssetAuthVaultTxKind::WithdrawOnLiquidation),
            ) => {
                tracing::info!(
                    offer_id = %entry.offer_id,
                    vault_type = ?entry.vault_type,
                    %txid,
                    "Vault fully withdrawn"
                );

                insert_offer_vault_withdrawal(
                    sql_tx,
                    &OfferVaultWithdrawalModel {
                        id: 0,
                        offer_id: entry.offer_id,
                        vault_type: entry.vault_type,
                        txid: txid.to_byte_array().to_vec(),
                        height: block_height as i64,
                        is_full: true,
                        amount_withdrawn: entry.amount as i64,
                        vault_amount_before: entry.amount as i64,
                        vault_amount_after: 0,
                    },
                )
                .await?;

                // A liquidation stays `Liquidated`: only a repaid offer can become `Claimed`.
                if kind == AssetAuthVaultTxKind::WithdrawAll
                    && entry.vault_type == VaultType::Lender
                {
                    update_offer_status(sql_tx, entry.offer_id, OfferStatus::Claimed, block_height)
                        .await?;
                }
            }

            Some(AssetAuthVaultTxKind::WithdrawPart) => {
                let scan = vault.scan_withdraw_part(tx).ok_or_else(|| {
                    anyhow::anyhow!("WithdrawPart classified but scan returned None")
                })?;

                if scan.vault_amount_after >= entry.amount {
                    anyhow::bail!(
                        "WithdrawPart vault_amount_after ({}) must be < prevout amount ({})",
                        scan.vault_amount_after,
                        entry.amount
                    );
                }

                insert_offer_vault_withdrawal(
                    sql_tx,
                    &OfferVaultWithdrawalModel {
                        id: 0,
                        offer_id: entry.offer_id,
                        vault_type: entry.vault_type,
                        txid: txid.to_byte_array().to_vec(),
                        height: block_height as i64,
                        is_full: false,
                        amount_withdrawn: (entry.amount - scan.vault_amount_after) as i64,
                        vault_amount_before: entry.amount as i64,
                        vault_amount_after: scan.vault_amount_after as i64,
                    },
                )
                .await?;

                self.index_vault(
                    sql_tx,
                    OutPoint {
                        txid,
                        vout: scan.vault_vout,
                    },
                    VaultWatchEntry {
                        offer_id: entry.offer_id,
                        vault_type: entry.vault_type,
                        amount: scan.vault_amount_after,
                        already_supplied: scan.already_supplied,
                        is_finalized: false,
                    },
                    block_height,
                )
                .await?;
            }

            Some(AssetAuthVaultTxKind::Supply | AssetAuthVaultTxKind::FinalSupply) | None => {
                tracing::debug!(
                    offer_id = %entry.offer_id,
                    vault_type = ?entry.vault_type,
                    "Vault Utxo spent in repayment context; new output will be indexed by OffersTracker"
                );
            }
        }

        Ok(())
    }

    async fn index_vault(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        outpoint: OutPoint,
        entry: VaultWatchEntry,
        block_height: u64,
    ) -> anyhow::Result<()> {
        let model = OfferVaultModel {
            id: 0,
            offer_id: entry.offer_id,
            vault_type: entry.vault_type,
            txid: outpoint.txid.to_byte_array().to_vec(),
            vout: outpoint.vout as i32,
            amount: entry.amount as i64,
            already_supplied: entry.already_supplied as i64,
            is_finalized: entry.is_finalized,
            created_at_height: block_height as i64,
            updated_at_height: block_height as i64,
            spent_txid: None,
            spent_at_height: None,
        };

        insert_offer_vault(sql_tx, &model).await?;
        self.cache.insert(outpoint, entry);

        tracing::info!(
            offer_id = %entry.offer_id,
            vault_type = ?entry.vault_type,
            txid = %outpoint.txid,
            vout = %outpoint.vout,
            amount = %entry.amount,
            already_supplied = %entry.already_supplied,
            is_finalized = %entry.is_finalized,
            "Vault Utxo indexed"
        );

        Ok(())
    }
}

fn is_repayment_vault_input(entry: &VaultWatchEntry, input_index: u32) -> bool {
    let layout = LendingOffer::partial_repayment_layout(
        LendingOffer::REPAYMENT_BORROWER_NFT_INPUT_INDEX,
        LendingOffer::REPAYMENT_BORROWER_NFT_OUTPUT_INDEX,
    );

    match entry.vault_type {
        VaultType::Lender => layout.lender_vault_input == Some(input_index),
        VaultType::ProtocolFee => {
            !entry.is_finalized && layout.protocol_fee_vault_input == Some(input_index)
        }
    }
}

impl VaultType {
    pub fn vault_parameters(&self, params: &LendingOfferParameters) -> AssetAuthVaultParameters {
        match self {
            VaultType::Lender => params.get_lender_vault_parameters(),
            VaultType::ProtocolFee => params.get_protocol_fee_vault_parameters(),
        }
    }

    /// Reconstruct the vault contract at the given `current_debt` state.
    pub fn get_vault(&self, params: &LendingOfferParameters, current_debt: u64) -> AssetAuthVault {
        match self {
            VaultType::Lender => params.get_lender_vault(current_debt),
            VaultType::ProtocolFee => params.get_protocol_fee_vault(current_debt),
        }
    }
}
