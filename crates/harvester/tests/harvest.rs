mod common;

use lending_harvester::commands::harvest;
use serial_test::serial;

use common::{
    TestEnv, VaultSpec, balance, fetch_tx, issue_asset, mempool_txids, scripthash_utxos,
    seed_vaults,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn first_harvest_creates_the_collector() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    let vaults = seed_vaults(
        &env,
        &[
            VaultSpec::new(1_000, env.keeper_asset),
            VaultSpec::new(400, env.keeper_asset),
        ],
    )
    .await?;
    let ctx = env.ctx()?;

    let (txid, outpoint) = env.harvest_round(&ctx).await?;

    assert_eq!(outpoint.txid, txid);
    let state = env.state()?.expect("collector state is saved");
    assert_eq!(state.outpoint, Some(outpoint));
    assert_eq!(state.pending_txid, None);

    let collector = env.collector_utxos()?;
    assert_eq!(collector.len(), 1);
    assert_eq!(collector[0].outpoint, outpoint);
    assert_eq!(collector[0].explicit_amount(), 1_400);

    for vault in &vaults {
        assert!(scripthash_utxos(&env.context, &vault.script)?.is_empty());
    }

    assert_eq!(balance(&env.harvest, env.keeper_asset)?, 1);
    let tx = fetch_tx(&env.context, &txid)?;
    let mut keeper_inputs = 0;
    for input in &tx.input {
        let previous = fetch_tx(&env.context, &input.previous_output.txid)?;
        let spent = &previous.output[input.previous_output.vout as usize];
        if spent.asset.explicit() == Some(env.keeper_asset) {
            keeper_inputs += 1;
        }
    }
    assert_eq!(keeper_inputs, 1);
    for vault in &vaults {
        assert!(
            tx.input
                .iter()
                .any(|input| input.previous_output == vault.outpoint)
        );
    }

    env.sync_indexer().await?;
    assert_eq!(env.indexed_vaults().await?.total_count, 0);
    for vault in &vaults {
        assert_eq!(env.full_fee_withdrawals(vault.offer_id).await?, 1);
    }

    let mempool = mempool_txids(&env.esplora_url)?;
    harvest(&ctx).await?;
    assert_eq!(env.state()?, Some(state));
    assert_eq!(mempool_txids(&env.esplora_url)?, mempool);

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn harvest_tops_up_the_existing_collector() -> anyhow::Result<()> {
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
    let (_, old_outpoint) = env.harvest_round(&ctx).await?;

    seed_vaults(
        &env,
        &[
            VaultSpec::new(700, env.keeper_asset),
            VaultSpec::new(300, env.keeper_asset),
        ],
    )
    .await?;
    let (txid, outpoint) = env.harvest_round(&ctx).await?;

    let tx = fetch_tx(&env.context, &txid)?;
    assert!(
        tx.input
            .iter()
            .any(|input| input.previous_output == old_outpoint)
    );

    assert_eq!(outpoint.txid, txid);
    assert_ne!(outpoint, old_outpoint);

    let collector = env.collector_utxos()?;
    assert_eq!(collector.len(), 1);
    assert_eq!(collector[0].outpoint, outpoint);
    assert_eq!(collector[0].explicit_amount(), 2_400);

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn harvest_skips_invalid_vaults() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    let foreign_keeper = issue_asset(env.funder(), env.funder(), 1)?;
    let vaults = seed_vaults(
        &env,
        &[
            VaultSpec::new(300, env.keeper_asset),
            VaultSpec::new(1_000, env.keeper_asset).indexed_as(1_100),
            VaultSpec::new(800, env.keeper_asset).indexer_only(),
            VaultSpec::new(600, foreign_keeper),
        ],
    )
    .await?;
    let [normal, mismatched, _, foreign] = vaults.as_slice() else {
        anyhow::bail!("expected four seeded vaults");
    };
    let indexed = env.indexed_vaults().await?;
    assert_eq!(
        indexed.items.last().map(|vault| vault.offer_id.as_str()),
        Some(normal.offer_id.to_string().as_str())
    );
    let ctx = env.ctx()?;

    let (txid, outpoint) = env.harvest_round(&ctx).await?;

    let collector = env.collector_utxos()?;
    assert_eq!(collector.len(), 1);
    assert_eq!(collector[0].outpoint, outpoint);
    assert_eq!(collector[0].explicit_amount(), 300);

    let tx = fetch_tx(&env.context, &txid)?;
    assert!(
        tx.input
            .iter()
            .any(|input| input.previous_output == normal.outpoint)
    );

    assert!(scripthash_utxos(&env.context, &normal.script)?.is_empty());
    for (vault, amount) in [(mismatched, 1_000), (foreign, 600)] {
        let utxos = scripthash_utxos(&env.context, &vault.script)?;
        assert_eq!(utxos.len(), 1);
        assert_eq!(utxos[0].outpoint, vault.outpoint);
        assert_eq!(utxos[0].explicit_amount(), amount);
    }

    assert_eq!(env.indexed_vaults().await?.total_count, 3);

    let state = env.state()?;
    let mempool = mempool_txids(&env.esplora_url)?;
    harvest(&ctx).await?;
    assert_eq!(env.state()?, state);
    assert_eq!(mempool_txids(&env.esplora_url)?, mempool);

    Ok(())
}
