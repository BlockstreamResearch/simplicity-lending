use lending_indexer::api::ProtocolFeeVaultsResponse;
use lending_indexer::client::ProtocolFeeVaultsParams;
use std::collections::BTreeSet;
use std::sync::Arc;

use lending_indexer::indexer::{BlockProcessor, TrackerRegistry};
use simplex::provider::EsploraProvider;

use super::{PROTOCOL_FEE_RATE, TestEnv};

impl TestEnv {
    pub async fn sync_indexer(&self) -> anyhow::Result<()> {
        let tip = u64::from(self.context.get_default_provider().fetch_tip_height()?);
        let mut height = self.indexed_height.get();
        if height >= tip {
            return Ok(());
        }

        let provider = Arc::new(EsploraProvider::new(
            self.esplora_url.clone(),
            *self.context.get_network(),
        ));
        let registry = TrackerRegistry::load(
            &self.pool,
            self.keeper_asset,
            BTreeSet::from([PROTOCOL_FEE_RATE]),
            *self.context.get_network(),
            None,
        )
        .await?;
        let mut processor = BlockProcessor::new(self.pool.clone(), provider, registry);

        while height < tip {
            height += 1;
            processor.process_block(height).await?;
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
