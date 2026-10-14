mod common;

use lending_indexer::client::ProtocolFeeVaultsParams;
use serial_test::serial;

use common::{HARVEST_LBTC_AMOUNT, PRINCIPAL_ASSET_AMOUNT, TestEnv, WITHDRAW_LBTC_AMOUNT, balance};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn environment_is_funded_and_isolated() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    let policy_asset = env.context.get_network().policy_asset();

    assert_eq!(balance(&env.harvest, policy_asset)?, HARVEST_LBTC_AMOUNT);
    assert_eq!(balance(&env.withdraw, policy_asset)?, WITHDRAW_LBTC_AMOUNT);
    assert_eq!(balance(&env.harvest, env.keeper_asset)?, 1);
    assert_eq!(
        balance(env.context.get_default_signer(), env.principal_asset)?,
        PRINCIPAL_ASSET_AMOUNT
    );
    assert!(env.withdraw.get_utxos_asset(env.keeper_asset)?.is_empty());
    assert!(env.destination.get_utxos()?.is_empty());

    let vaults = env
        .indexer
        .list_protocol_fee_vaults(&ProtocolFeeVaultsParams::new(
            env.principal_asset.to_string(),
        ))
        .await?;
    assert!(vaults.items.is_empty());
    assert_eq!(vaults.total_count, 0);
    assert_eq!(vaults.total_amount, "0");

    let offers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM offers")
        .fetch_one(&env.pool)
        .await?;
    assert_eq!(offers, 0);
    assert_eq!(lending_harvester::state_path(), env.state_path);
    assert!(!env.state_path.exists());

    Ok(())
}
