use std::collections::BTreeSet;

use sqlx::{PgConnection, PgPool};

use simplex::elements::ElementsNetwork;

use simplex::simplicityhl::elements::{AssetId, Transaction};

use crate::{
    db::DbTx,
    indexer::{
        AssetRegistration, FactoriesTracker, FactoryAuthsTracker, FactoryCreationsTracker,
        OfferCreationsTracker, OfferParticipantsTracker, OffersTracker, RegistrationQueue,
        VaultsTracker,
    },
};

pub struct TrackerRegistry {
    factories: FactoriesTracker,
    factory_auths: FactoryAuthsTracker,
    factory_creations: FactoryCreationsTracker,
    vaults: VaultsTracker,
    offers: OffersTracker,
    participants: OfferParticipantsTracker,
    creations: OfferCreationsTracker,
    registrations: RegistrationQueue,
    network: ElementsNetwork,
}

impl TrackerRegistry {
    pub async fn load(
        db_pool: &PgPool,
        protocol_fee_keeper_asset_id: AssetId,
        allowed_protocol_fee_rates: BTreeSet<u16>,
        network: ElementsNetwork,
        asset_registration: Option<AssetRegistration>,
    ) -> anyhow::Result<Self> {
        let mut db = db_pool.acquire().await?;

        // TODO: move factory parameters to config
        Ok(Self {
            factories: FactoriesTracker::load(&mut db, network).await?,
            factory_auths: FactoryAuthsTracker::load(&mut db).await?,
            factory_creations: FactoryCreationsTracker::new(2, 0, network),
            vaults: VaultsTracker::load(&mut db, network).await?,
            offers: OffersTracker::load(&mut db, network).await?,
            participants: OfferParticipantsTracker::load(&mut db).await?,
            creations: OfferCreationsTracker::new(
                protocol_fee_keeper_asset_id,
                allowed_protocol_fee_rates,
                network,
            ),
            registrations: RegistrationQueue::new(asset_registration),
            network,
        })
    }

    /// Reloads the tracker caches from the DB as `db` sees it, which a block rollback leaves
    /// stale. Call between blocks; on error the current caches are kept.
    pub async fn reload_caches(&mut self, db: &mut PgConnection) -> anyhow::Result<()> {
        let factories = FactoriesTracker::load(db, self.network).await?;
        let factory_auths = FactoryAuthsTracker::load(db).await?;
        let vaults = VaultsTracker::load(db, self.network).await?;
        let offers = OffersTracker::load(db, self.network).await?;
        let participants = OfferParticipantsTracker::load(db).await?;

        self.factories = factories;
        self.factory_auths = factory_auths;
        self.vaults = vaults;
        self.offers = offers;
        self.participants = participants;

        Ok(())
    }

    pub fn begin_block(&mut self) {
        self.factories.begin_block();
        self.factory_auths.begin_block();
        self.vaults.begin_block();
        self.offers.begin_block();
        self.participants.begin_block();
    }

    pub fn commit_block(&mut self) {
        self.factories.commit_block();
        self.factory_auths.commit_block();
        self.vaults.commit_block();
        self.offers.commit_block();
        self.participants.commit_block();
        self.registrations.commit_block();
    }

    pub fn abort_block(&mut self) {
        self.factories.abort_block();
        self.factory_auths.abort_block();
        self.vaults.abort_block();
        self.offers.abort_block();
        self.participants.abort_block();
        self.registrations.abort_block();
    }

    #[tracing::instrument(
        name = "Processing utxo tracking",
        skip(self, sql_tx, tx, block_height),
        fields(txid = %tx.txid())
    )]
    pub async fn process_tx(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        tx: &Transaction,
        block_height: u64,
    ) -> anyhow::Result<()> {
        let factory_effect = self
            .factories
            .process_tx_spends(sql_tx, tx, block_height)
            .await?;
        self.factory_auths
            .process_tx_spends(sql_tx, tx, block_height)
            .await?;

        let vault_snapshots = self.offers.vault_snapshots_for_tx(tx, &self.vaults);
        let repaying_offer_id = self.offers.repaying_offer_id(tx);

        self.vaults
            .process_tx_spends(sql_tx, tx, block_height, repaying_offer_id)
            .await?;

        let offer_spent = self
            .offers
            .process_tx_spends(sql_tx, tx, block_height, &mut self.vaults, &vault_snapshots)
            .await?;
        self.participants
            .process_tx_spends(sql_tx, tx, block_height)
            .await?;

        self.factory_creations
            .process_creation_tx(
                sql_tx,
                tx,
                block_height,
                &mut self.factories,
                &mut self.factory_auths,
                &mut self.registrations,
            )
            .await?;

        if !offer_spent && let Some(factory_id) = factory_effect.issuance_factory_id() {
            self.creations
                .process_creation_tx(
                    sql_tx,
                    tx,
                    block_height,
                    factory_id,
                    &mut self.offers,
                    &mut self.participants,
                    &mut self.registrations,
                )
                .await?;
        }

        Ok(())
    }
}
