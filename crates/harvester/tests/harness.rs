mod common;

use std::str::FromStr;

use lending_contracts::programs::asset_auth_vault::{AssetAuthVault, AssetAuthVaultParameters};
use lending_contracts::programs::program::SimplexProgram;
use lending_indexer::client::ProtocolFeeVaultsParams;
use serial_test::serial;
use simplex::simplicityhl::elements::{AssetId, OutPoint, Txid};

use common::{
    HARVEST_LBTC_AMOUNT, PRINCIPAL_ASSET_AMOUNT, TestEnv, VaultSpec, WITHDRAW_LBTC_AMOUNT, balance,
    scripthash_utxos, seed_vaults,
};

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial]
async fn seeded_vaults_match_what_the_harvester_reconstructs() -> anyhow::Result<()> {
    let env = TestEnv::setup().await?;
    let seeded = seed_vaults(
        &env,
        &[
            VaultSpec::new(1_000, env.keeper_asset),
            VaultSpec::new(400, env.keeper_asset),
        ],
    )
    .await?;
    assert_eq!(seeded.len(), 2);

    let vaults = env.indexed_vaults().await?;
    assert_eq!(vaults.total_count, 2);
    assert_eq!(vaults.items.len(), 2);
    assert_eq!(vaults.items[0].amount, "1000");
    assert_eq!(vaults.items[1].amount, "400");

    let network = *env.context.get_network();
    for dto in &vaults.items {
        let program = AssetAuthVault::new_finalized(AssetAuthVaultParameters {
            vault_asset_id: env.principal_asset,
            keeper_asset_id: AssetId::from_str(&dto.protocol_fee_keeper_asset)?,
            supplier_asset_id: AssetId::from_str(&dto.borrower_nft_asset)?,
            supply_goal: dto.supply_goal.parse()?,
            liquidation_height: 0,
            with_keeper_asset_burn: false,
            with_supplier_asset_burn: false,
            network,
        });
        let utxos = scripthash_utxos(&env.context, &program.get_script_pubkey())?;
        assert_eq!(utxos.len(), 1);
        assert_eq!(
            utxos[0].outpoint,
            OutPoint {
                txid: Txid::from_str(&dto.txid)?,
                vout: dto.vout,
            }
        );
        assert_eq!(utxos[0].explicit_amount(), dto.amount.parse::<u64>()?);
        assert_eq!(dto.protocol_fee_keeper_asset, env.keeper_asset.to_string());
        assert_eq!(dto.supply_goal, dto.amount);
    }

    env.sync_indexer().await?;
    assert_eq!(env.indexed_vaults().await?.total_count, 2);

    Ok(())
}
