mod common;

use lending_harvester::commands::withdraw;
use lending_harvester::error::HarvesterError;
use sqlx::PgPool;

use common::{TestEnv, VaultSpec, balance, seed_vaults};

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn withdraw_moves_the_collector_to_the_destination(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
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

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn withdraw_without_a_collector_fails(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    let ctx = env.ctx()?;

    let error = withdraw(&ctx, None).await.unwrap_err();

    assert!(matches!(error, HarvesterError::NoCollector { .. }));

    Ok(())
}
