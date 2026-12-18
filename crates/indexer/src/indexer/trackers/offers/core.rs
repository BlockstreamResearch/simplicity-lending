use sqlx::PgConnection;

use lending_contracts::programs::lending::{
    LendingOffer, LendingOfferAcceptanceScan, LendingOfferRepaymentScan, LendingOfferSpend,
};
use simplex::elements::ElementsNetwork;
use simplex::simplicityhl::elements::{OutPoint, Transaction, Txid};

use crate::{
    db::DbTx,
    indexer::cache::WatchCache,
    indexer::trackers::offer_vaults::{VaultSnapshotsByOffer, VaultsTracker},
    indexer::trackers::offers::{
        fetch_offer, fetch_offer_parameters, insert_offer_repayment, insert_offer_utxo,
        load_offer_utxos_cache, partial_repayment_amounts_from_scan, spend_offer_utxo,
        update_offer_debt_and_collateral, update_offer_status,
    },
    models::{OfferModel, OfferRepaymentModel, OfferStatus, OfferUtxoModel, UtxoType},
};

#[derive(Debug, Clone, Copy)]
pub struct OffersWatchEntry {
    pub offer_id: i64,
    pub utxo_type: UtxoType,
}

pub struct OffersTracker {
    cache: WatchCache<OffersWatchEntry>,
    network: ElementsNetwork,
}

impl OffersTracker {
    pub async fn load(db: &mut PgConnection, network: ElementsNetwork) -> anyhow::Result<Self> {
        Ok(Self {
            cache: load_offer_utxos_cache(db).await?,
            network,
        })
    }

    /// The same tracker with its cache loaded from the DB again.
    pub async fn reloaded(&self, db: &mut PgConnection) -> anyhow::Result<Self> {
        Self::load(db, self.network).await
    }

    pub async fn process_tx_spends(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        tx: &Transaction,
        block_height: u64,
        vaults: &mut VaultsTracker,
        vault_snapshots: &VaultSnapshotsByOffer,
    ) -> anyhow::Result<bool> {
        let mut offer_spent = false;

        for (input_index, input) in (0u32..).zip(&tx.input) {
            if let Some(entry) = self.cache.get(&input.previous_output) {
                self.on_spend(
                    sql_tx,
                    tx,
                    input_index,
                    &input.previous_output,
                    entry.offer_id,
                    entry.utxo_type,
                    block_height,
                    vaults,
                    vault_snapshots,
                )
                .await?;

                offer_spent = true;
            }
        }

        Ok(offer_spent)
    }

    /// The active offer spent at the input the repayment covenant pins for the offer, if any.
    pub fn repaying_offer_id(&self, tx: &Transaction) -> Option<i64> {
        let input = tx
            .input
            .get(LendingOffer::REPAYMENT_OFFER_INPUT_INDEX as usize)?;

        self.cache
            .get(&input.previous_output)
            .filter(|entry| entry.utxo_type == UtxoType::ActiveOffer)
            .map(|entry| entry.offer_id)
    }

    pub fn vault_snapshots_for_tx(
        &self,
        tx: &Transaction,
        vaults: &VaultsTracker,
    ) -> VaultSnapshotsByOffer {
        let mut snapshots = VaultSnapshotsByOffer::new();

        for input in &tx.input {
            if let Some(entry) = self.cache.get(&input.previous_output)
                && entry.utxo_type == UtxoType::ActiveOffer
            {
                snapshots
                    .entry(entry.offer_id)
                    .or_insert_with(|| vaults.snapshot_vault_amounts(entry.offer_id));
            }
        }

        snapshots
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

    pub async fn seed_creation_pending_offer_utxo(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        offer_id: i64,
        txid: Txid,
        vout: u32,
        block_height: u64,
    ) -> anyhow::Result<()> {
        let offer_utxo =
            Self::new_offer_utxo_model(offer_id, txid, vout, UtxoType::PendingOffer, block_height);

        let outpoint = OutPoint { txid, vout };

        insert_offer_utxo(sql_tx, &offer_utxo).await?;
        self.cache.insert(
            outpoint,
            OffersWatchEntry {
                offer_id,
                utxo_type: UtxoType::PendingOffer,
            },
        );

        tracing::info!(
            %offer_id,
            %txid,
            ?outpoint,
            "Offer Utxo indexed on offer creation"
        );

        Ok(())
    }

    fn new_offer_utxo_model(
        offer_id: i64,
        txid: Txid,
        vout: u32,
        utxo_type: UtxoType,
        block_height: u64,
    ) -> OfferUtxoModel {
        OfferUtxoModel {
            offer_id,
            txid: txid.to_byte_array().to_vec(),
            vout: vout as i32,
            utxo_type,
            created_at_height: block_height as i64,
            spent_at_height: None,
            spent_txid: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn on_spend(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        tx: &Transaction,
        input_index: u32,
        old_outpoint: &OutPoint,
        offer_id: i64,
        utxo_type: UtxoType,
        block_height: u64,
        vaults: &mut VaultsTracker,
        vault_snapshots: &VaultSnapshotsByOffer,
    ) -> anyhow::Result<()> {
        let txid = tx.txid();

        match utxo_type {
            UtxoType::PendingOffer => {
                let params = fetch_offer_parameters(sql_tx, offer_id, self.network).await?;
                let offer = LendingOffer::new_pending(params);

                match offer.classify_spend(tx, input_index, None)? {
                    LendingOfferSpend::Cancellation(_) => {
                        self.handle_offer_cancellation(
                            sql_tx,
                            old_outpoint,
                            offer_id,
                            txid,
                            block_height,
                        )
                        .await
                    }
                    LendingOfferSpend::Acceptance(scan) => {
                        self.handle_offer_acceptance(
                            sql_tx,
                            old_outpoint,
                            offer_id,
                            txid,
                            &scan,
                            block_height,
                        )
                        .await
                    }
                    spend => anyhow::bail!("pending offer {offer_id} spent as {spend:?}"),
                }
            }
            UtxoType::ActiveOffer => {
                let offer_model = fetch_offer(sql_tx, offer_id).await?;
                let offer = offer_model.to_active_lending_offer(self.network)?;

                // Pre-spend vault amounts are snapshotted before VaultsTracker processes
                // inputs in this tx (see `vault_snapshots_for_tx`). Before the first repayment
                // there is no vault yet: the snapshot is None and the classifier works via
                // output-only matching.
                let vault_amounts_before = vault_snapshots.get(&offer_id).copied().flatten();

                match offer.classify_spend(tx, input_index, vault_amounts_before)? {
                    LendingOfferSpend::FullRepayment(scan) => {
                        self.handle_loan_repayment(
                            sql_tx,
                            old_outpoint,
                            offer_id,
                            txid,
                            &offer_model,
                            &scan,
                            block_height,
                            vaults,
                            tx,
                        )
                        .await
                    }
                    LendingOfferSpend::PartialRepayment(scan) => {
                        self.handle_partial_repayment(
                            sql_tx,
                            old_outpoint,
                            offer_id,
                            txid,
                            &offer_model,
                            &scan,
                            block_height,
                            vaults,
                            tx,
                        )
                        .await
                    }
                    LendingOfferSpend::Liquidation(_) => {
                        self.handle_loan_liquidation(
                            sql_tx,
                            old_outpoint,
                            offer_id,
                            txid,
                            block_height,
                        )
                        .await
                    }
                    spend => anyhow::bail!("active offer {offer_id} spent as {spend:?}"),
                }
            }
            UtxoType::BorrowerPrincipal => {
                self.handle_borrower_principal_spend(
                    sql_tx,
                    old_outpoint,
                    offer_id,
                    txid,
                    block_height,
                )
                .await
            }
            _ => {
                tracing::warn!("Unexpected transition for Utxo type: {:?}", utxo_type);

                Ok(())
            }
        }
    }

    #[tracing::instrument(
        name = "Handling offer cancellation",
        skip(self, sql_tx, old_outpoint, offer_id, txid, block_height),
        fields(%offer_id, %txid, %block_height),
    )]
    async fn handle_offer_cancellation(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        old_outpoint: &OutPoint,
        offer_id: i64,
        txid: Txid,
        block_height: u64,
    ) -> anyhow::Result<()> {
        spend_offer_utxo(sql_tx, old_outpoint, block_height, txid).await?;
        self.cache.remove(old_outpoint);

        update_offer_status(sql_tx, offer_id, OfferStatus::Cancelled, block_height).await?;
        update_offer_debt_and_collateral(sql_tx, offer_id, 0, 0, block_height).await?;

        let cancellation_outpoint = OutPoint { txid, vout: 0 };

        let cancellation_utxo = OfferUtxoModel {
            offer_id,
            txid: cancellation_outpoint.txid.to_byte_array().to_vec(),
            vout: cancellation_outpoint.vout as i32,
            utxo_type: UtxoType::Cancellation,
            created_at_height: block_height as i64,

            // Marked as spent immediately to:
            // 1. Exclude from cache on restart (WHERE spent_txid IS NULL)
            // 2. Preserve a permanent audit trail in database
            spent_at_height: Some(block_height as i64),
            spent_txid: Some(txid.to_byte_array().to_vec()),
        };

        insert_offer_utxo(sql_tx, &cancellation_utxo).await?;

        tracing::info!(%offer_id, "Offer archived");
        Ok(())
    }

    #[tracing::instrument(
        name = "Handling pending offer acceptance",
        skip(self, sql_tx, old_outpoint, offer_id, txid, scan, block_height),
        fields(%offer_id, %txid, %block_height),
    )]
    async fn handle_offer_acceptance(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        old_outpoint: &OutPoint,
        offer_id: i64,
        txid: Txid,
        scan: &LendingOfferAcceptanceScan,
        block_height: u64,
    ) -> anyhow::Result<()> {
        spend_offer_utxo(sql_tx, old_outpoint, block_height, txid).await?;
        self.cache.remove(old_outpoint);

        update_offer_status(sql_tx, offer_id, OfferStatus::Active, block_height).await?;

        let lending_outpoint = OutPoint {
            txid,
            vout: scan.active_offer_vout,
        };
        let lending_offer_utxo = OfferUtxoModel {
            offer_id,
            txid: lending_outpoint.txid.to_byte_array().to_vec(),
            vout: lending_outpoint.vout as i32,
            utxo_type: UtxoType::ActiveOffer,
            created_at_height: block_height as i64,
            spent_at_height: None,
            spent_txid: None,
        };

        insert_offer_utxo(sql_tx, &lending_offer_utxo).await?;

        self.cache.insert(
            lending_outpoint,
            OffersWatchEntry {
                offer_id,
                utxo_type: UtxoType::ActiveOffer,
            },
        );

        let borrower_principal_outpoint = OutPoint {
            txid,
            vout: scan.borrower_principal_vout,
        };
        let borrower_principal_utxo = OfferUtxoModel {
            offer_id,
            txid: borrower_principal_outpoint.txid.to_byte_array().to_vec(),
            vout: borrower_principal_outpoint.vout as i32,
            utxo_type: UtxoType::BorrowerPrincipal,
            created_at_height: block_height as i64,
            spent_at_height: None,
            spent_txid: None,
        };

        insert_offer_utxo(sql_tx, &borrower_principal_utxo).await?;

        self.cache.insert(
            borrower_principal_outpoint,
            OffersWatchEntry {
                offer_id,
                utxo_type: UtxoType::BorrowerPrincipal,
            },
        );

        Ok(())
    }

    #[tracing::instrument(
        name = "Handling borrower principal spend",
        skip(self, sql_tx, old_outpoint, offer_id, txid, block_height),
        fields(%offer_id, %txid, %block_height),
    )]
    async fn handle_borrower_principal_spend(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        old_outpoint: &OutPoint,
        offer_id: i64,
        txid: Txid,
        block_height: u64,
    ) -> anyhow::Result<()> {
        spend_offer_utxo(sql_tx, old_outpoint, block_height, txid).await?;
        self.cache.remove(old_outpoint);

        tracing::info!(%offer_id, "Borrower principal Utxo spent");
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    #[tracing::instrument(
        name = "Handling partial offer repayment",
        skip(self, sql_tx, old_outpoint, offer_model, scan, block_height, vaults),
        fields(%offer_id, %txid, %block_height),
    )]
    async fn handle_partial_repayment(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        old_outpoint: &OutPoint,
        offer_id: i64,
        txid: Txid,
        offer_model: &OfferModel,
        scan: &LendingOfferRepaymentScan,
        block_height: u64,
        vaults: &mut VaultsTracker,
        tx: &Transaction,
    ) -> anyhow::Result<()> {
        let continuing_vout = scan.continuing_offer_vout.ok_or_else(|| {
            anyhow::anyhow!("partial repayment scan missing continuing_offer_vout")
        })?;

        let amounts =
            partial_repayment_amounts_from_scan(scan, offer_model.collateral_remaining as u64)?;

        spend_offer_utxo(sql_tx, old_outpoint, block_height, txid).await?;
        self.cache.remove(old_outpoint);

        update_offer_debt_and_collateral(
            sql_tx,
            offer_id,
            amounts.debt_after as i64,
            amounts.collateral_after as i64,
            block_height,
        )
        .await?;

        insert_offer_repayment(
            sql_tx,
            &OfferRepaymentModel {
                id: 0,
                offer_id,
                txid: txid.to_byte_array().to_vec(),
                height: block_height as i64,
                amount_repaid: amounts.amount_repaid as i64,
                collateral_unlocked: amounts.collateral_unlocked as i64,
                debt_before: amounts.debt_before as i64,
                debt_after: amounts.debt_after as i64,
                collateral_before: amounts.collateral_before as i64,
                collateral_after: amounts.collateral_after as i64,
                is_full: false,
            },
        )
        .await?;

        let offer_lending = offer_model.to_lending_offer_parameters(self.network)?;

        vaults
            .index_repayment_vaults(sql_tx, offer_id, tx, scan, &offer_lending, block_height)
            .await?;

        let continuing_outpoint = OutPoint {
            txid,
            vout: continuing_vout,
        };
        let continuing_utxo = Self::new_offer_utxo_model(
            offer_id,
            txid,
            continuing_vout,
            UtxoType::ActiveOffer,
            block_height,
        );

        insert_offer_utxo(sql_tx, &continuing_utxo).await?;
        self.cache.insert(
            continuing_outpoint,
            OffersWatchEntry {
                offer_id,
                utxo_type: UtxoType::ActiveOffer,
            },
        );

        tracing::info!(
            %offer_id,
            %txid,
            %continuing_vout,
            amount_repaid = amounts.amount_repaid,
            debt_after = amounts.debt_after,
            collateral_after = amounts.collateral_after,
            "Partial repayment indexed"
        );

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    #[tracing::instrument(
        name = "Handling offer repayment",
        skip(self, sql_tx, old_outpoint, offer_id, txid, offer_model, scan, block_height, vaults),
        fields(%offer_id, %txid, %block_height),
    )]
    async fn handle_loan_repayment(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        old_outpoint: &OutPoint,
        offer_id: i64,
        txid: Txid,
        offer_model: &OfferModel,
        scan: &LendingOfferRepaymentScan,
        block_height: u64,
        vaults: &mut VaultsTracker,
        tx: &Transaction,
    ) -> anyhow::Result<()> {
        spend_offer_utxo(sql_tx, old_outpoint, block_height, txid).await?;
        self.cache.remove(old_outpoint);

        insert_offer_repayment(
            sql_tx,
            &OfferRepaymentModel {
                id: 0,
                offer_id,
                txid: txid.to_byte_array().to_vec(),
                height: block_height as i64,
                amount_repaid: scan.amount_to_repay as i64,
                collateral_unlocked: offer_model.collateral_remaining,
                debt_before: scan.debt_before as i64,
                debt_after: scan.debt_after as i64,
                collateral_before: offer_model.collateral_remaining,
                collateral_after: 0,
                is_full: true,
            },
        )
        .await?;

        // Full repayment finalizes the lender vault, and the protocol fee vault when the
        // repayment still carried a protocol share.
        let offer_lending = offer_model.to_lending_offer_parameters(self.network)?;

        vaults
            .index_repayment_vaults(sql_tx, offer_id, tx, scan, &offer_lending, block_height)
            .await?;

        update_offer_debt_and_collateral(sql_tx, offer_id, 0, 0, block_height).await?;
        update_offer_status(sql_tx, offer_id, OfferStatus::Repaid, block_height).await?;

        Ok(())
    }

    #[tracing::instrument(
        name = "Handling offer liquidation",
        skip(self, sql_tx, old_outpoint, offer_id, txid, block_height),
        fields(%offer_id, %txid, %block_height),
    )]
    async fn handle_loan_liquidation(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        old_outpoint: &OutPoint,
        offer_id: i64,
        txid: Txid,
        block_height: u64,
    ) -> anyhow::Result<()> {
        spend_offer_utxo(sql_tx, old_outpoint, block_height, txid).await?;
        self.cache.remove(old_outpoint);

        update_offer_debt_and_collateral(sql_tx, offer_id, 0, 0, block_height).await?;
        update_offer_status(sql_tx, offer_id, OfferStatus::Liquidated, block_height).await?;

        let liquidation_outpoint = OutPoint { txid, vout: 0 };
        let liquidation_utxo = OfferUtxoModel {
            offer_id,
            txid: liquidation_outpoint.txid.to_byte_array().to_vec(),
            vout: liquidation_outpoint.vout as i32,
            utxo_type: UtxoType::Liquidation,
            created_at_height: block_height as i64,

            // Marked as spent immediately to:
            // 1. Exclude from cache on restart (WHERE spent_txid IS NULL)
            // 2. Preserve a permanent audit trail in database
            spent_at_height: Some(block_height as i64),
            spent_txid: Some(txid.to_byte_array().to_vec()),
        };

        insert_offer_utxo(sql_tx, &liquidation_utxo).await?;

        tracing::info!(%offer_id, "Offer archived");
        Ok(())
    }
}
