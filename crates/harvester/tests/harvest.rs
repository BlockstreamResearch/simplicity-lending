mod common;

use sqlx::PgPool;

use common::{TestEnv, VaultSpec, balance, fetch_tx, issue_asset, spends};

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn first_harvest_creates_the_collector(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    let vaults = env.seed_keeper_vaults(&[1_000, 400]).await?;
    let ctx = env.ctx()?;

    let (txid, outpoint) = env.harvest_round(&ctx).await?;

    assert_eq!(outpoint.txid, txid);
    env.assert_collector(outpoint, 1_400)?;

    let tx = fetch_tx(&env.context, &txid)?;
    for vault in &vaults {
        assert!(spends(&tx, vault.outpoint));
        assert_eq!(env.full_fee_withdrawals(vault.offer_id).await?, 1);
    }
    assert_eq!(env.indexed_vaults().await?.total_count, 0);

    assert_eq!(balance(&env.harvest, env.keeper_asset)?, 1);
    let mut keeper_inputs = 0;
    for input in &tx.input {
        let previous = fetch_tx(&env.context, &input.previous_output.txid)?;
        let spent = &previous.output[input.previous_output.vout as usize];
        if spent.asset.explicit() == Some(env.keeper_asset) {
            keeper_inputs += 1;
        }
    }
    assert_eq!(keeper_inputs, 1);

    env.assert_harvest_is_noop(&ctx).await?;

    Ok(())
}

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn harvest_tops_up_the_existing_collector(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    env.seed_keeper_vaults(&[1_000, 400]).await?;
    let ctx = env.ctx()?;
    let (_, old_outpoint) = env.harvest_round(&ctx).await?;

    env.seed_keeper_vaults(&[700, 300]).await?;
    let (txid, outpoint) = env.harvest_round(&ctx).await?;

    assert!(spends(&fetch_tx(&env.context, &txid)?, old_outpoint));
    assert_eq!(outpoint.txid, txid);
    env.assert_collector(outpoint, 2_400)?;

    Ok(())
}

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn harvest_skips_invalid_vaults(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    let foreign_keeper = issue_asset(env.funder(), env.funder(), 1)?;
    let vaults = env
        .seed_vaults(&[
            VaultSpec::new(300, env.keeper_asset),
            VaultSpec::new(1_000, env.keeper_asset).indexed_as(1_100),
            VaultSpec::new(800, env.keeper_asset).indexer_only(),
            VaultSpec::new(600, foreign_keeper),
        ])
        .await?;
    let [normal, mismatched, _, foreign] = vaults.as_slice() else {
        anyhow::bail!("expected four seeded vaults");
    };
    // The valid vault comes last, so the invalid ones before it must be skipped, not fatal.
    let indexed = env.indexed_vaults().await?;
    assert_eq!(
        indexed.items.last().map(|vault| vault.offer_id.as_str()),
        Some(normal.offer_id.to_string().as_str())
    );
    let ctx = env.ctx()?;

    let (txid, outpoint) = env.harvest_round(&ctx).await?;

    env.assert_collector(outpoint, 300)?;
    assert!(spends(&fetch_tx(&env.context, &txid)?, normal.outpoint));
    env.assert_unspent(mismatched, 1_000)?;
    env.assert_unspent(foreign, 600)?;
    assert_eq!(env.indexed_vaults().await?.total_count, 3);

    env.assert_harvest_is_noop(&ctx).await?;

    Ok(())
}
