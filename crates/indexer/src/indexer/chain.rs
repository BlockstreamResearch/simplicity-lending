use std::{future::Future, sync::Arc};

use simplex::{
    elements::{ElementsNetwork, EsploraProvider},
    provider::ProviderTrait,
    simplicityhl::elements::{Block, Transaction},
};

use crate::{configuration::EsploraSettings, indexer::provider::call_provider};

/// A block fetched from the chain, ready to be indexed.
#[derive(Debug, Clone)]
pub struct ChainBlock {
    pub height: u64,
    pub hash: String,
    pub txs: Vec<Transaction>,
}

/// Read access to the chain the indexer follows.
pub trait ChainSource {
    fn tip_height(&self) -> impl Future<Output = anyhow::Result<u64>> + Send;

    fn block_hash_at(&self, height: u64) -> impl Future<Output = anyhow::Result<String>> + Send;

    /// The block with hash `hash`, header and transactions.
    fn block(&self, hash: &str) -> impl Future<Output = anyhow::Result<Block>> + Send;
}

/// [`ChainSource`] backed by an Esplora API.
pub struct EsploraChainSource {
    provider: Arc<EsploraProvider>,
}

impl EsploraChainSource {
    pub fn new(settings: &EsploraSettings) -> Self {
        Self {
            provider: Arc::new(settings.provider()),
        }
    }

    pub fn network(&self) -> ElementsNetwork {
        *self.provider.get_network()
    }
}

impl ChainSource for EsploraChainSource {
    async fn tip_height(&self) -> anyhow::Result<u64> {
        let height = call_provider(&self.provider, |provider| provider.fetch_tip_height()).await?;

        Ok(height.into())
    }

    async fn block_hash_at(&self, height: u64) -> anyhow::Result<String> {
        let height = u32::try_from(height)?;

        call_provider(&self.provider, move |provider| {
            provider.fetch_block_hash_at_height(height)
        })
        .await
    }

    // One `/block/:hash/raw` request; the provider rejects a block whose hash isn't `hash`.
    async fn block(&self, hash: &str) -> anyhow::Result<Block> {
        let hash = hash.to_owned();

        call_provider(&self.provider, move |provider| provider.fetch_block(&hash)).await
    }
}
