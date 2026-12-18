use std::time::Duration;

use simplex::{elements::ElementsNetwork, simplicityhl::elements::Block};
use sqlx::PgPool;
use tokio::time::{Interval, interval};

use crate::configuration::IndexerSettings;
use crate::indexer::trackers::TrackerRegistry;
use crate::indexer::{
    AssetRegistration, BlockProcessor, ChainBlock, ChainSource, RollbackError,
    get_last_indexed_block, get_last_indexed_height,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    /// The block at this height was indexed.
    Indexed(u64),
    /// The block at this height left the chain, and the block that replaced it was indexed
    /// in the same SQL transaction as the rollback.
    Replaced(u64),
    /// The starting block of an empty DB, at this height, left the chain. The new block at
    /// this height is recorded on the next step.
    RolledBack(u64),
    /// Nothing to index: the last indexed block is the chain tip, or above the tip reported
    /// by a lagging Esplora backend.
    UpToDate,
}

pub struct Worker<C: ChainSource> {
    chain: C,
    last_indexed_height: u64,
    /// `None` on an empty DB until the starting block is recorded.
    last_indexed_hash: Option<String>,
    /// Set while the tracker caches may hold state the DB doesn't, which a failed block
    /// replacement leaves; they are reloaded before the next step.
    caches_stale: bool,
    interval: Interval,
    block_processor: BlockProcessor,
}

impl<C: ChainSource> Worker<C> {
    pub async fn new(
        settings: IndexerSettings,
        db_pool: PgPool,
        chain: C,
        network: ElementsNetwork,
    ) -> anyhow::Result<Self> {
        let (last_indexed_height, last_indexed_hash) =
            match get_last_indexed_block(&db_pool).await? {
                Some(block) => (block.height as u64, Some(block.hash)),
                None => (
                    get_last_indexed_height(&db_pool, settings.last_indexed_height).await?,
                    None,
                ),
            };

        let tracker_registry = TrackerRegistry::load(
            &db_pool,
            settings.protocol_fee_keeper_asset_id,
            settings.allowed_protocol_fee_rates,
            network,
            AssetRegistration::from_settings(&settings.asset_registry),
        )
        .await?;

        let interval = interval(Duration::from_millis(settings.interval));

        let block_processor = BlockProcessor::new(db_pool, tracker_registry);

        Ok(Self {
            chain,
            last_indexed_height,
            last_indexed_hash,
            caches_stale: false,
            interval,
            block_processor,
        })
    }

    pub fn last_indexed_height(&self) -> u64 {
        self.last_indexed_height
    }

    /// Follows the chain tip, retrying failed steps on the next tick. Returns only when the
    /// indexer cannot go on by itself: a block that left the chain cannot be rolled back.
    pub async fn run(&mut self) -> anyhow::Result<()> {
        loop {
            self.interval.tick().await;

            let tip_height = match self.chain.tip_height().await {
                Ok(height) => height,
                Err(error) => {
                    tracing::error!("Failed to get latest block height: {error}");
                    continue;
                }
            };

            loop {
                match self.step_towards(tip_height).await {
                    Ok(
                        StepOutcome::Indexed(_)
                        | StepOutcome::Replaced(_)
                        | StepOutcome::RolledBack(_),
                    ) => {}
                    Ok(StepOutcome::UpToDate) => break,
                    Err(error) if is_unrecoverable(&error) => return Err(error),
                    Err(error) => {
                        tracing::error!(
                            last_indexed_height = self.last_indexed_height,
                            "Indexer step failed: {error:#}"
                        );
                        break;
                    }
                }
            }
        }
    }

    /// Makes one step towards the current chain tip: indexes the next block, or replaces the
    /// last indexed block when it is no longer in the chain.
    pub async fn step(&mut self) -> anyhow::Result<StepOutcome> {
        let tip_height = self.chain.tip_height().await?;

        self.step_towards(tip_height).await
    }

    async fn step_towards(&mut self, tip_height: u64) -> anyhow::Result<StepOutcome> {
        if self.caches_stale {
            self.block_processor.reload_caches().await?;
            self.caches_stale = false;
        }

        if tip_height < self.last_indexed_height {
            tracing::warn!(
                tip_height,
                last_indexed_height = self.last_indexed_height,
                "Chain tip is below the last indexed block, waiting"
            );
            return Ok(StepOutcome::UpToDate);
        }

        let last_hash = match &self.last_indexed_hash {
            Some(hash) => hash.clone(),
            None => self.anchor_starting_block().await?,
        };

        if tip_height == self.last_indexed_height {
            // A block replaced at the same height is only visible through its hash.
            let hash = self.chain.block_hash_at(self.last_indexed_height).await?;

            if hash != last_hash {
                return self.replace_last_block(hash).await;
            }

            return Ok(StepOutcome::UpToDate);
        }

        let height = self.last_indexed_height + 1;
        let hash = self.chain.block_hash_at(height).await?;
        let block = self.fetch_block(height, &hash).await?;

        // Comparing hashes at the last height alone races with a reorg between the check and
        // this fetch; the parent link of the fetched block does not.
        let parent_hash = block.header.prev_blockhash.to_string();

        if parent_hash != last_hash {
            return self.replace_last_block(parent_hash).await;
        }

        self.block_processor
            .process_block(ChainBlock {
                height,
                hash: hash.clone(),
                txs: block.txdata,
            })
            .await?;

        self.last_indexed_height = height;
        self.last_indexed_hash = Some(hash);

        Ok(StepOutcome::Indexed(height))
    }

    /// On an empty DB, records the configured starting block as the last indexed one.
    async fn anchor_starting_block(&mut self) -> anyhow::Result<String> {
        let height = self.last_indexed_height;
        let hash = self.chain.block_hash_at(height).await?;

        self.block_processor
            .record_starting_block(height, &hash)
            .await?;
        self.last_indexed_hash = Some(hash.clone());

        Ok(hash)
    }

    /// Fetches block `hash`, which the chain serves for `height`.
    async fn fetch_block(&self, height: u64, hash: &str) -> anyhow::Result<Block> {
        let block = self.chain.block(hash).await?;

        // A hash served for another height (e.g. by a lagging backend) must neither be indexed
        // nor, through its parent link, roll back a block that is still in the chain.
        anyhow::ensure!(
            u64::from(block.header.height) == height,
            "block {hash} served for height {height} is at height {}",
            block.header.height
        );

        Ok(block)
    }

    /// Replaces the last indexed block, which left the chain, with block `hash` at its height.
    async fn replace_last_block(&mut self, hash: String) -> anyhow::Result<StepOutcome> {
        let height = self.last_indexed_height;

        // Nothing was indexed on top of the starting block, so it is simply recorded again.
        if self.block_processor.drop_starting_block(height).await? {
            tracing::warn!(
                height,
                "Starting block left the chain, recording the new one"
            );
            self.last_indexed_hash = None;
            return Ok(StepOutcome::RolledBack(height));
        }

        tracing::warn!(height, %hash, "Indexed block left the chain, replacing it");

        let block = self.fetch_block(height, &hash).await?;

        self.caches_stale = true;
        self.block_processor
            .replace_block(
                ChainBlock {
                    height,
                    hash: hash.clone(),
                    txs: block.txdata,
                },
                &block.header.prev_blockhash.to_string(),
            )
            .await?;
        self.caches_stale = false;

        self.last_indexed_hash = Some(hash);

        Ok(StepOutcome::Replaced(height))
    }
}

fn is_unrecoverable(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<RollbackError>()
        .is_some_and(RollbackError::is_unrecoverable)
}
