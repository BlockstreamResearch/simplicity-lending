mod common;

use std::str::FromStr;

use anyhow::Context;
use simplex::simplicityhl::elements::Txid;
use sqlx::PgPool;

use common::{HARVEST_LBTC_AMOUNT, PRINCIPAL_ASSET_AMOUNT, TestEnv, WITHDRAW_LBTC_AMOUNT, balance};

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn environment_is_funded_and_isolated(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    let policy_asset = env.context.get_network().policy_asset();

    assert_eq!(balance(&env.harvest, policy_asset)?, HARVEST_LBTC_AMOUNT);
    assert_eq!(balance(&env.withdraw, policy_asset)?, WITHDRAW_LBTC_AMOUNT);
    assert_eq!(balance(&env.harvest, env.keeper_asset)?, 1);
    assert_eq!(
        balance(env.funder(), env.principal_asset)?,
        PRINCIPAL_ASSET_AMOUNT
    );
    assert!(env.withdraw.get_utxos_asset(env.keeper_asset)?.is_empty());
    assert!(env.destination.get_utxos()?.is_empty());

    let vaults = env.indexed_vaults().await?;
    assert!(vaults.items.is_empty());
    assert_eq!(vaults.total_count, 0);
    assert_eq!(vaults.total_amount, "0");

    let offers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM offers")
        .fetch_one(&env.pool)
        .await?;
    assert_eq!(offers, 0);
    assert!(!env.state_path.exists());

    Ok(())
}

// That the harvester can spend the seeded vaults is covered end to end by the harvest tests.
#[sqlx::test(migrator = "common::MIGRATOR")]
async fn seeded_vaults_are_indexed_and_funded(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    let amounts = [1_000, 400];
    let seeded = env.seed_keeper_vaults(&amounts).await?;

    let vaults = env.indexed_vaults().await?;
    assert_eq!(vaults.total_count, 2);
    assert_eq!(vaults.items.len(), 2);
    for (vault, amount) in seeded.iter().zip(amounts) {
        let dto = vaults
            .items
            .iter()
            .find(|dto| dto.offer_id == vault.offer_id.to_string())
            .context("seeded vault is not listed")?;
        assert_eq!(Txid::from_str(&dto.txid)?, vault.outpoint.txid);
        assert_eq!(dto.vout, vault.outpoint.vout);
        assert_eq!(dto.amount, amount.to_string());
        assert_eq!(dto.supply_goal, dto.amount);
        assert_eq!(dto.protocol_fee_keeper_asset, env.keeper_asset.to_string());
        env.assert_unspent(vault, amount)?;
    }

    env.sync_indexer().await?;
    assert_eq!(env.indexed_vaults().await?.total_count, 2);

    Ok(())
}
