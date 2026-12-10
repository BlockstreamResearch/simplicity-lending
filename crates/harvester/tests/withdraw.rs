mod common;

use lending_harvester::commands::withdraw;
use lending_harvester::error::HarvesterError;
use serial_test::serial;

use common::{TestEnv, VaultSpec, balance, seed_vaults};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn withdraw_moves_the_collector_to_the_destination() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    seed_vaults(
        &env,
        &[
            VaultSpec::new(1_000, env.keeper_asset),
            VaultSpec::new(400, env.keeper_asset),
        ],
    )
    .await?;
    let ctx = env.ctx()?;
    env.harvest_round(&ctx).await?;

    withdraw(&ctx, None).await?;
    let state = env.settle(&ctx).await?;

    assert_eq!(balance(&env.destination, env.principal_asset)?, 1_400);
    assert!(env.collector_utxos()?.is_empty());
    assert_eq!(state, None);

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn withdraw_without_a_collector_fails() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    let ctx = env.ctx()?;

    let error = withdraw(&ctx, None).await.unwrap_err();

    assert!(matches!(error, HarvesterError::NoCollector { .. }));

    Ok(())
}
