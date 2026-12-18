use std::collections::BTreeSet;

use lending_indexer::api::ProtocolFeeVaultsResponse;
use lending_indexer::client::ProtocolFeeVaultsParams;
use lending_indexer::indexer::{BlockProcessor, ChainBlock, TrackerRegistry};

use super::{PROTOCOL_FEE_RATE, TestEnv, tip_height};

impl TestEnv {
    /// Indexes every block from the last indexed one up to the tip.
    pub async fn sync_indexer(&self) -> anyhow::Result<()> {
        let tip = tip_height(&self.context)?;
        let mut height = self.indexed_height.get();
        if height >= tip {
            return Ok(());
        }

        let registry = TrackerRegistry::load(
            &self.pool,
            self.keeper_asset,
            BTreeSet::from([PROTOCOL_FEE_RATE]),
            *self.context.get_network(),
            None,
        )
        .await?;
        let mut processor = BlockProcessor::new(self.pool.clone(), registry);
        let provider = self.context.get_default_provider();

        while height < tip {
            height += 1;
            let hash = provider.fetch_block_hash_at_height(u32::try_from(height)?)?;
            let txs = provider.fetch_block(&hash)?.txdata;
            processor
                .process_block(ChainBlock { height, hash, txs })
                .await?;
            self.indexed_height.set(height);
        }
        Ok(())
    }

    pub async fn indexed_vaults(&self) -> anyhow::Result<ProtocolFeeVaultsResponse> {
        Ok(self
            .indexer
            .list_protocol_fee_vaults(&ProtocolFeeVaultsParams::new(
                self.principal_asset.to_string(),
            ))
            .await?)
    }

    pub async fn full_fee_withdrawals(&self, offer_id: i64) -> anyhow::Result<i64> {
        let count: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*)::BIGINT
            FROM offer_vault_withdrawals
            WHERE offer_id = $1
              AND vault_type = 'protocol_fee'
              AND is_full = true
            "#,
        )
        .bind(offer_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(count)
    }
}
