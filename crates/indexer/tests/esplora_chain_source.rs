use lending_indexer::configuration::{EsploraSettings, Network};
use lending_indexer::indexer::{ChainSource, EsploraChainSource};
use simplex::simplicityhl::elements::{
    Block, BlockExtData, BlockHash, BlockHeader, LockTime, Script, Transaction, TxIn, TxMerkleNode,
    TxOut, encode,
};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BLOCK_HASH: &str = "1111111111111111111111111111111111111111111111111111111111111111";
// Not a byte palindrome, so a byte-order mix-up between Esplora and the block header shows.
const PARENT_HASH: &str = "00000000000000000000000000000000000000000000000000000000000abcde";

fn chain_for(server: &MockServer) -> EsploraChainSource {
    EsploraChainSource::new(&EsploraSettings {
        base_url: format!("{}/", server.uri()),
        timeout: 5,
        network: Network::LiquidTestnet,
    })
}

fn tx(lock_time: u32) -> Transaction {
    Transaction {
        version: 2,
        lock_time: LockTime::from_consensus(lock_time),
        input: vec![TxIn::default()],
        output: vec![TxOut::default()],
    }
}

fn block(parent_hash: &str, txs: Vec<Transaction>) -> Block {
    Block {
        header: BlockHeader {
            version: 0x2000_0000,
            prev_blockhash: parent_hash.parse().expect("block hash hex"),
            merkle_root: TxMerkleNode::from_byte_array([0; 32]),
            time: 1_700_000_000,
            height: 2_709_600,
            ext: BlockExtData::Proof {
                challenge: Script::new(),
                solution: Script::new(),
            },
        },
        txdata: txs,
    }
}

async fn mock_text(server: &MockServer, url_path: &str, body: impl Into<String>) {
    Mock::given(method("GET"))
        .and(path(url_path.to_owned()))
        .respond_with(ResponseTemplate::new(200).set_body_string(body.into()))
        .mount(server)
        .await;
}

/// Serves `block` as the raw block at `hash`, expecting exactly one request for it.
async fn mock_raw_block(server: &MockServer, hash: BlockHash, block: &Block) {
    Mock::given(method("GET"))
        .and(path(format!("/block/{hash}/raw")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(encode::serialize(block)))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn reads_tip_height_and_block_hash() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    mock_text(&server, "/blocks/tip/height", "2709600").await;
    mock_text(&server, "/block-height/2709599", BLOCK_HASH).await;
    let chain = chain_for(&server);

    assert_eq!(chain.tip_height().await?, 2_709_600);
    assert_eq!(chain.block_hash_at(2_709_599).await?, BLOCK_HASH);

    Ok(())
}

#[tokio::test]
async fn reads_the_whole_block_in_one_request() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let block = block(PARENT_HASH, vec![tx(1), tx(2)]);
    let hash = block.block_hash();
    mock_raw_block(&server, hash, &block).await;

    let fetched = chain_for(&server).block(&hash.to_string()).await?;

    assert_eq!(fetched, block);
    // The worker compares the parent link with hashes Esplora serves as strings.
    assert_eq!(fetched.header.prev_blockhash.to_string(), PARENT_HASH);

    Ok(())
}

#[tokio::test]
async fn block_served_under_another_hash_is_an_error() {
    let server = MockServer::start().await;
    let requested: BlockHash = BLOCK_HASH.parse().expect("block hash hex");
    mock_raw_block(&server, requested, &block(PARENT_HASH, vec![tx(1)])).await;

    assert!(chain_for(&server).block(BLOCK_HASH).await.is_err());
}

#[tokio::test]
async fn unknown_block_is_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/block/{BLOCK_HASH}/raw")))
        .respond_with(ResponseTemplate::new(404).set_body_string("Block not found"))
        .mount(&server)
        .await;

    assert!(chain_for(&server).block(BLOCK_HASH).await.is_err());
}
