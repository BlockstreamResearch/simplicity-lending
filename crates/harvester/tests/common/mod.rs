#![allow(dead_code)]

mod chain;
mod db;
mod env;
mod harvester;
mod indexer;
mod vaults;

use std::sync::Once;

#[allow(unused_imports)]
pub use chain::{
    balance, esplora_url, fetch_tx, fund_scripts, issue_asset, mempool_txids, mine,
    scripthash_utxos, send_asset, send_lbtc, utxos, wait_in_mempool,
};
pub use db::setup_test_pool;
pub use env::TestEnv;
#[allow(unused_imports)]
pub use vaults::{SeededVault, VaultSpec, seed_vaults};

pub const HARVEST_LBTC_AMOUNT: u64 = 100_000;
pub const WITHDRAW_LBTC_AMOUNT: u64 = 100_000;
pub const PRINCIPAL_ASSET_AMOUNT: u64 = 100_000_000;
pub const PROTOCOL_FEE_RATE: u16 = 1_000;

pub fn init_tracing() {
    static INIT: Once = Once::new();

    INIT.call_once(|| {
        use tracing_subscriber::EnvFilter;
        use tracing_subscriber::util::SubscriberInitExt;

        let _ = rustls::crypto::ring::default_provider().install_default();
        let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_test_writer()
            .finish()
            .try_init();
    });
}
