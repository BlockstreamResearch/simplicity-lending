mod common;

use std::time::{SystemTime, UNIX_EPOCH};

use lending_contracts::utils::get_random_seed;
use lending_harvester::commands::harvest;
use lending_harvester::error::HarvesterError;
use lending_harvester::state::State;
use simplex::simplicityhl::elements::Txid;
use sqlx::PgPool;

use common::{TestEnv, fetch_tx, mempool_txids, wait_in_mempool};

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn harvest_waits_for_the_pending_transaction_in_mempool(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    env.seed_keeper_vaults(&[1_000]).await?;
    let ctx = env.ctx()?;

    harvest(&ctx).await?;
    let txid = env.pending_txid()?;
    wait_in_mempool(&env.esplora_url, txid).await?;

    let error = harvest(&ctx).await.unwrap_err();

    assert!(matches!(
        &error,
        HarvesterError::PendingInMempool { txid: pending } if *pending == txid.to_string()
    ));
    let script = env.collector_script();
    let mut collector_txids = Vec::new();
    for mempool_txid in mempool_txids(&env.esplora_url)? {
        let tx = fetch_tx(&env.context, &mempool_txid)?;
        if tx
            .output
            .iter()
            .any(|output| output.script_pubkey == script)
        {
            collector_txids.push(mempool_txid);
        }
    }
    assert_eq!(collector_txids, vec![txid]);

    Ok(())
}

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn vanished_first_harvest_is_replaced(pool: PgPool) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    env.seed_keeper_vaults(&[1_000, 400]).await?;
    let ctx = env.ctx()?;
    let vanished = Txid::from_byte_array(get_random_seed());
    env.write_state(&State {
        outpoint: None,
        pending_txid: Some(vanished),
        pending_collector_output: true,
        pending_since: None,
    })?;

    harvest(&ctx).await?;
    let txid = env.pending_txid()?;
    assert_ne!(txid, vanished);
    let state = env.settle(&ctx).await?.expect("collector state is saved");

    let outpoint = state.outpoint.expect("collector outpoint is saved");
    assert_eq!(outpoint.txid, txid);
    env.assert_collector(outpoint, 1_400)?;
    assert_eq!(state.pending_txid, None);
    assert!(!state.pending_collector_output);

    Ok(())
}

#[sqlx::test(migrator = "common::MIGRATOR")]
async fn a_just_broadcast_transaction_unknown_to_esplora_stays_pending(
    pool: PgPool,
) -> anyhow::Result<()> {
    let env = TestEnv::setup(pool).await?;
    env.seed_keeper_vaults(&[1_000]).await?;
    let ctx = env.ctx()?;
    let unknown = Txid::from_byte_array(get_random_seed());
    let state = State {
        outpoint: None,
        pending_txid: Some(unknown),
        pending_collector_output: true,
        pending_since: Some(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()),
    };
    env.write_state(&state)?;
    let mempool = mempool_txids(&env.esplora_url)?;

    let error = harvest(&ctx).await.unwrap_err();

    assert!(matches!(
        &error,
        HarvesterError::PendingInMempool { txid } if *txid == unknown.to_string()
    ));
    assert_eq!(env.state()?, Some(state));
    assert_eq!(mempool_txids(&env.esplora_url)?, mempool);

    Ok(())
}
