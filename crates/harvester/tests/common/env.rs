use std::cell::Cell;
use std::path::PathBuf;
use std::sync::OnceLock;

use lending_indexer::api::server::run_server;
use lending_indexer::client::IndexerClient;
use simplex::elements::{TestContext, Wallet};
use simplex::simplicityhl::elements::AssetId;
use sqlx::PgPool;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::{
    HARVEST_LBTC_AMOUNT, PRINCIPAL_ASSET_AMOUNT, WITHDRAW_LBTC_AMOUNT, esplora_url, init_tracing,
    issue_asset, send_lbtc, tip_height,
};

pub struct TestEnv {
    pub context: TestContext,
    pub pool: PgPool,
    pub indexer: IndexerClient,
    pub indexer_url: String,
    pub esplora_url: String,
    pub harvest_mnemonic: String,
    pub withdraw_mnemonic: String,
    pub harvest: Wallet,
    pub withdraw: Wallet,
    pub destination: Wallet,
    pub principal_asset: AssetId,
    pub keeper_asset: AssetId,
    pub state_path: PathBuf,
    pub(super) indexed_height: Cell<u64>,
    pub(super) factory_id: OnceLock<uuid::Uuid>,
    api_handle: JoinHandle<()>,
    _temp_dir: TempDir,
}

impl TestEnv {
    /// `pool` is the database `#[sqlx::test]` created for the test.
    pub async fn setup(pool: PgPool) -> anyhow::Result<Self> {
        init_tracing();

        let temp_dir = tempfile::tempdir()?;
        let config_path = temp_dir.path().join("simplex.toml");
        simplex::TestConfig::default().to_file(&config_path)?;
        let context = TestContext::new(config_path)
            .and_then(|context| context.regular())
            .map_err(|error| {
                anyhow::anyhow!("failed to initialize simplex test context: {error}")
            })?;
        let esplora_url = esplora_url(&context);

        let harvest_mnemonic = simplex::utils::random_mnemonic();
        let withdraw_mnemonic = simplex::utils::random_mnemonic();
        let harvest = context.create_wallet(&harvest_mnemonic);
        let withdraw = context.create_wallet(&withdraw_mnemonic);
        let destination = context.random_wallet();
        let funder = context.get_default_wallet();

        let principal_asset = issue_asset(funder, funder, PRINCIPAL_ASSET_AMOUNT)?;
        let keeper_asset = issue_asset(funder, &harvest, 1)?;
        send_lbtc(funder, &harvest, HARVEST_LBTC_AMOUNT)?;
        send_lbtc(funder, &withdraw, WITHDRAW_LBTC_AMOUNT)?;

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let indexer_url = format!("http://{}", listener.local_addr()?);
        let api_pool = pool.clone();
        let api_handle = tokio::spawn(async move {
            run_server(listener, api_pool).await;
        });
        let indexer = IndexerClient::new(&indexer_url)?;

        let state_path = temp_dir.path().join("state.json");
        let indexed_height = tip_height(&context)?;

        Ok(Self {
            context,
            pool,
            indexer,
            indexer_url,
            esplora_url,
            harvest_mnemonic,
            withdraw_mnemonic,
            harvest,
            withdraw,
            destination,
            principal_asset,
            keeper_asset,
            state_path,
            indexed_height: Cell::new(indexed_height),
            factory_id: OnceLock::new(),
            api_handle,
            _temp_dir: temp_dir,
        })
    }

    pub fn funder(&self) -> &Wallet {
        self.context.get_default_wallet()
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        self.api_handle.abort();
    }
}
