mod common;

use std::time::{SystemTime, UNIX_EPOCH};

use lending_contracts::utils::get_random_seed;
use lending_harvester::commands::harvest;
use lending_harvester::error::HarvesterError;
use lending_harvester::state::State;
use serial_test::serial;
use simplex::simplicityhl::elements::Txid;

use common::{TestEnv, VaultSpec, fetch_tx, mempool_txids, seed_vaults, wait_in_mempool};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn harvest_waits_for_the_pending_transaction_in_mempool() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    seed_vaults(&env, &[VaultSpec::new(1_000, env.keeper_asset)]).await?;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn vanished_first_harvest_is_replaced() -> anyhow::Result<()> {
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

    let collector = env.collector_utxos()?;
    assert_eq!(collector.len(), 1);
    assert_eq!(collector[0].outpoint.txid, txid);
    assert_eq!(collector[0].explicit_amount(), 1_400);
    assert_eq!(state.outpoint, Some(collector[0].outpoint));
    assert_eq!(state.pending_txid, None);
    assert!(!state.pending_collector_output);

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn a_just_broadcast_transaction_unknown_to_esplora_stays_pending() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    seed_vaults(&env, &[VaultSpec::new(1_000, env.keeper_asset)]).await?;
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
