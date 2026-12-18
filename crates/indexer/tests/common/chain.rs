use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use lending_indexer::indexer::ChainSource;
use simplex::simplicityhl::elements::hashes::sha256d;
use simplex::simplicityhl::elements::{
    Block, BlockExtData, BlockHash, BlockHeader, Script, Transaction, TxMerkleNode,
};

struct Inner {
    base_height: u64,
    /// Hashes of the active chain, starting at `base_height`.
    active: Vec<BlockHash>,
    /// Every block ever produced, orphaned ones included, as Esplora keeps them.
    blocks: HashMap<BlockHash, Block>,
    reported_tip: Option<u64>,
    /// Heights whose hash is served from another height, like a lagging backend.
    misreported_hashes: HashMap<u64, u64>,
}

impl Inner {
    fn hash_at(&self, height: u64) -> Option<BlockHash> {
        height
            .checked_sub(self.base_height)
            .and_then(|index| self.active.get(index as usize))
            .copied()
    }
}

/// An in-memory chain of real Elements blocks that can be reorganized. Clones share the
/// same chain.
#[derive(Clone)]
pub struct FakeChain {
    inner: Arc<Mutex<Inner>>,
}

/// A block at `height` on `parent` with `txs`. The header commits to the txids, so the same
/// transactions on the same parent give the same hash and different ones a different hash.
fn mine(parent: BlockHash, height: u64, txs: Vec<Transaction>) -> Block {
    let txids: Vec<u8> = txs
        .iter()
        .flat_map(|tx| tx.txid().to_byte_array())
        .collect();

    Block {
        header: BlockHeader {
            version: 0x2000_0000,
            prev_blockhash: parent,
            merkle_root: TxMerkleNode::from_byte_array(sha256d::Hash::hash(&txids).to_byte_array()),
            time: 0,
            height: u32::try_from(height).expect("height fits a block header"),
            ext: BlockExtData::Proof {
                challenge: Script::new(),
                solution: Script::new(),
            },
        },
        txdata: txs,
    }
}

impl FakeChain {
    /// A chain whose first block is `base_height`, the block the indexer starts after.
    pub fn new(base_height: u64) -> Self {
        let base = mine(BlockHash::from_byte_array([0; 32]), base_height, vec![]);
        let base_hash = base.block_hash();

        Self {
            inner: Arc::new(Mutex::new(Inner {
                base_height,
                active: vec![base_hash],
                blocks: HashMap::from([(base_hash, base)]),
                reported_tip: None,
                misreported_hashes: HashMap::new(),
            })),
        }
    }

    /// Mines a block with `txs` on top of the chain.
    pub fn push(&self, txs: Vec<Transaction>) {
        let mut inner = self.inner.lock().unwrap();
        let parent = *inner.active.last().expect("base block");
        let height = inner.base_height + inner.active.len() as u64;

        let block = mine(parent, height, txs);
        let hash = block.block_hash();

        inner.blocks.insert(hash, block);
        inner.active.push(hash);
    }

    /// Replaces the last `depth` blocks with `blocks`.
    pub fn reorg(&self, depth: usize, blocks: Vec<Vec<Transaction>>) {
        {
            let mut inner = self.inner.lock().unwrap();
            assert!(depth < inner.active.len(), "cannot reorg the base block");
            let keep = inner.active.len() - depth;
            inner.active.truncate(keep);
        }

        for txs in blocks {
            self.push(txs);
        }
    }

    /// Makes the chain report `height` as its tip, like a lagging backend.
    pub fn report_tip(&self, height: Option<u64>) {
        self.inner.lock().unwrap().reported_tip = height;
    }

    /// Makes the chain answer the hash at `height` with the hash at `served_height`, like a
    /// lagging backend; `None` restores the real answer.
    pub fn misreport_hash_at(&self, height: u64, served_height: Option<u64>) {
        let mut inner = self.inner.lock().unwrap();
        match served_height {
            Some(served_height) => inner.misreported_hashes.insert(height, served_height),
            None => inner.misreported_hashes.remove(&height),
        };
    }
}

impl ChainSource for FakeChain {
    async fn tip_height(&self) -> anyhow::Result<u64> {
        let inner = self.inner.lock().unwrap();
        let tip = inner.base_height + inner.active.len() as u64 - 1;

        Ok(inner.reported_tip.unwrap_or(tip))
    }

    async fn block_hash_at(&self, height: u64) -> anyhow::Result<String> {
        let inner = self.inner.lock().unwrap();
        let served_height = inner
            .misreported_hashes
            .get(&height)
            .copied()
            .unwrap_or(height);

        inner
            .hash_at(served_height)
            .map(|hash| hash.to_string())
            .ok_or_else(|| anyhow::anyhow!("no block at height {height}"))
    }

    async fn block(&self, hash: &str) -> anyhow::Result<Block> {
        let inner = self.inner.lock().unwrap();
        inner
            .blocks
            .get(&hash.parse::<BlockHash>()?)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unknown block {hash}"))
    }
}
