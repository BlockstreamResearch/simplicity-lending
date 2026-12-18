use sqlx::PgPool;

use uuid::Uuid;

use crate::{
    db::DbTx,
    events::{IndexerEvent, notify_indexer_event},
    indexer::{ChainBlock, RollbackError, db, rollback_block, trackers::TrackerRegistry},
};

pub struct BlockProcessor {
    db_pool: PgPool,
    tracker_registry: TrackerRegistry,
}

impl BlockProcessor {
    pub fn new(db_pool: PgPool, tracker_registry: TrackerRegistry) -> Self {
        Self {
            db_pool,
            tracker_registry,
        }
    }

    pub fn tracker_registry(&self) -> &TrackerRegistry {
        &self.tracker_registry
    }

    /// Rolls back the last indexed block `height` alone, in one SQL transaction, and returns
    /// its parent's hash. The tracker caches are stale afterwards until
    /// [`Self::reload_caches`] succeeds. The worker replaces blocks with
    /// [`Self::replace_block`] instead; this is the rollback on its own, for tests.
    pub async fn rollback_block(&self, height: u64) -> Result<String, RollbackError> {
        let mut sql_tx = self.db_pool.begin().await?;
        let parent_hash = rollback_block(&mut sql_tx, height).await?;
        sql_tx.commit().await?;

        Ok(parent_hash)
    }

    pub async fn reload_caches(&mut self) -> anyhow::Result<()> {
        let mut db = self.db_pool.acquire().await?;

        self.tracker_registry.reload_caches(&mut db).await
    }

    pub async fn record_starting_block(&self, height: u64, hash: &str) -> anyhow::Result<()> {
        Ok(db::record_starting_block(&self.db_pool, height, hash).await?)
    }

    pub async fn drop_starting_block(&self, height: u64) -> anyhow::Result<bool> {
        Ok(db::drop_starting_block(&self.db_pool, height).await?)
    }

    #[tracing::instrument(
        name = "Processing block",
        skip(self, block),
        fields(block_run_id = %Uuid::new_v4(), height = %block.height)
    )]
    pub async fn process_block(&mut self, block: ChainBlock) -> anyhow::Result<()> {
        let mut sql_tx = self.db_pool.begin().await?;
        self.tracker_registry.begin_block();

        let (height, tx_count) = (block.height, block.txs.len());
        let result = async {
            self.index_block(&mut sql_tx, block).await?;
            sql_tx.commit().await?;

            Ok(())
        }
        .await;

        self.finish_block(result, height, tx_count)
    }

    /// Rolls back the last indexed block and indexes `block`, which replaced it at the same
    /// height on top of `block_parent`, in one SQL transaction: the DB never shows the
    /// chain without either of them. The tracker caches are reloaded inside the transaction,
    /// so after an error they are stale until [`Self::reload_caches`] succeeds.
    #[tracing::instrument(
        name = "Replacing block",
        skip(self, block, block_parent),
        fields(block_run_id = %Uuid::new_v4(), height = %block.height)
    )]
    pub async fn replace_block(
        &mut self,
        block: ChainBlock,
        block_parent: &str,
    ) -> anyhow::Result<()> {
        let mut sql_tx = self.db_pool.begin().await?;

        let parent_hash = rollback_block(&mut sql_tx, block.height).await?;
        if parent_hash != block_parent {
            return Err(RollbackError::DeepReorg {
                height: block.height,
            }
            .into());
        }

        self.tracker_registry.reload_caches(&mut sql_tx).await?;
        self.tracker_registry.begin_block();

        let (height, tx_count) = (block.height, block.txs.len());
        let result = async {
            self.index_block(&mut sql_tx, block).await?;
            sql_tx.commit().await?;

            Ok(())
        }
        .await;

        self.finish_block(result, height, tx_count)
    }

    /// Writes `block` in `sql_tx`, leaving the commit to the caller.
    async fn index_block(
        &mut self,
        sql_tx: &mut DbTx<'_>,
        block: ChainBlock,
    ) -> anyhow::Result<()> {
        let ChainBlock { height, hash, txs } = block;

        for tx in txs {
            self.tracker_registry
                .process_tx(sql_tx, &tx, height)
                .await?;
        }

        db::record_indexed_block(sql_tx, height, &hash).await?;
        db::upsert_sync_state(sql_tx, height, hash).await?;

        notify_indexer_event(sql_tx, &IndexerEvent::BlockIndexed { height }).await?;

        Ok(())
    }

    /// Applies the block's cache changes once its SQL transaction is committed, or drops them.
    fn finish_block(
        &mut self,
        result: anyhow::Result<()>,
        height: u64,
        tx_count: usize,
    ) -> anyhow::Result<()> {
        match result {
            Ok(()) => {
                self.tracker_registry.commit_block();
                tracing::info!("Successfully indexed block #{height} ({tx_count} txs)");
                Ok(())
            }
            Err(error) => {
                self.tracker_registry.abort_block();
                Err(error)
            }
        }
    }
}
