mod common;

use common::test_pool;
use common::vault_tracking::{
    FIRST_PARTIAL_AMOUNT, SECOND_PARTIAL_AMOUNT, TRACKABLE_REPAYMENT_HEIGHT,
    apply_repayment_to_offer, build_first_partial_repayment_tx,
    build_full_repayment_after_partials_tx, build_full_repayment_tx,
    build_lender_vault_withdraw_all_tx, build_lender_vault_withdraw_on_liquidation_tx,
    build_principal_phase_partial_repayment_tx, build_protocol_vault_withdraw_all_tx,
    build_second_partial_repayment_tx, build_vault_withdraw_part_tx, count_offer_repayments,
    count_offer_vault_withdrawals, count_unspent_utxos_of_type, count_vault_rows_of_type,
    explicit_output, fetch_active_vault_rows, fetch_offer_balances, fetch_offer_status,
    fetch_offer_vault_withdrawals, load_registry, offer_lending_params,
    process_tx_through_registry, seed_minimal_factory, seed_trackable_active_offer,
    seed_trackable_active_offer_with_fee_rate,
};
use lending_contracts::programs::program::SimplexProgram;
use lending_indexer::models::{OfferStatus, UtxoType, VaultType};
use serial_test::serial;
use simplex::simplicityhl::elements::OutPoint;

#[tokio::test]
#[serial]
async fn first_full_repayment_creates_finalized_vaults() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 1, 100).await?;

    let tx = build_full_repayment_tx(active_outpoint, &offer)?;
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &tx, TRACKABLE_REPAYMENT_HEIGHT).await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Repaid
    );

    let params = offer_lending_params(&offer)?;
    let total = params.offer_parameters.get_total_amount_to_repay();
    let protocol_fee = params.offer_parameters.get_total_protocol_fee();
    let lender_amount = total - protocol_fee;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);

    let lender = vaults
        .iter()
        .find(|vault| vault.vault_type == VaultType::Lender)
        .expect("lender vault");
    let protocol = vaults
        .iter()
        .find(|vault| vault.vault_type == VaultType::ProtocolFee)
        .expect("protocol fee vault");

    assert!(lender.is_finalized);
    assert!(protocol.is_finalized);
    assert_eq!(lender.amount, lender_amount as i64);
    assert_eq!(protocol.amount, protocol_fee as i64);
    assert_eq!(lender.vout, 1);
    assert_eq!(protocol.vout, 2);
    assert_eq!(lender.txid, tx.txid().to_byte_array().to_vec());

    assert_eq!(
        common::vault_tracking::count_unspent_utxos_of_type(&pool, offer_id, UtxoType::ActiveOffer)
            .await?,
        0
    );

    Ok(())
}

#[tokio::test]
#[serial]
async fn second_partial_repayment_supplies_vaults() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, mut offer) =
        seed_trackable_active_offer(&pool, factory_id, 2, 100).await?;

    let (first_tx, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = first_tx.txid();

    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &first_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;

    let vaults_after_first = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults_after_first.len(), 2);
    assert!(vaults_after_first.iter().all(|vault| !vault.is_finalized));

    offer.current_debt = debt_after_first as i64;
    let params = offer_lending_params(&offer)?;
    let collateral_unlocked = params
        .offer_parameters
        .get_collateral_for_principal(FIRST_PARTIAL_AMOUNT);
    offer.collateral_remaining -= collateral_unlocked as i64;

    let continuing_outpoint = OutPoint {
        txid: first_txid,
        vout: 1,
    };
    let lender_vault_outpoint = OutPoint {
        txid: first_txid,
        vout: 2,
    };
    let protocol_vault_outpoint = OutPoint {
        txid: first_txid,
        vout: 3,
    };

    let second_tx = build_second_partial_repayment_tx(
        continuing_outpoint,
        lender_vault_outpoint,
        Some(protocol_vault_outpoint),
        &offer,
        debt_after_first,
        SECOND_PARTIAL_AMOUNT,
    )?;
    let second_txid = second_tx.txid();

    process_tx_through_registry(
        &pool,
        &mut registry,
        &second_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Active
    );

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    assert!(vaults.iter().all(|vault| !vault.is_finalized));
    assert!(
        vaults
            .iter()
            .all(|vault| vault.txid == second_txid.to_byte_array().to_vec())
    );
    assert!(
        vaults
            .iter()
            .all(|vault| vault.created_at_height == (TRACKABLE_REPAYMENT_HEIGHT + 1) as i64)
    );

    let spent_first_vaults = sqlx::query_scalar!(
        r#"
        SELECT COUNT(*)::BIGINT
        FROM offer_vaults
        WHERE offer_id = $1
          AND spent_txid IS NOT NULL
        "#,
        offer_id
    )
    .fetch_one(&pool)
    .await?
    .unwrap_or(0);
    assert_eq!(spent_first_vaults, 2);
    assert_eq!(
        count_offer_vault_withdrawals(&pool, offer_id, None).await?,
        0
    );

    Ok(())
}

#[tokio::test]
#[serial]
async fn lender_vault_withdraw_all_sets_claimed() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 3, 100).await?;

    let repay_tx = build_full_repayment_tx(active_outpoint, &offer)?;
    let repay_txid = repay_tx.txid();

    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &repay_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Repaid
    );

    let params = offer_lending_params(&offer)?;
    let total = params.offer_parameters.get_total_amount_to_repay();
    let protocol_fee = params.offer_parameters.get_total_protocol_fee();
    let lender_amount = total - protocol_fee;

    let lender_vault_outpoint = OutPoint {
        txid: repay_txid,
        vout: 1,
    };
    let claim_tx =
        build_lender_vault_withdraw_all_tx(lender_vault_outpoint, &offer, lender_amount)?;

    process_tx_through_registry(
        &pool,
        &mut registry,
        &claim_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Claimed
    );

    let active_vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(active_vaults.len(), 1);
    assert_eq!(active_vaults[0].vault_type, VaultType::ProtocolFee);

    let withdrawals = fetch_offer_vault_withdrawals(&pool, offer_id).await?;
    assert_eq!(withdrawals.len(), 1);
    assert_eq!(withdrawals[0].vault_type, VaultType::Lender);
    assert!(withdrawals[0].is_full);
    assert_eq!(withdrawals[0].amount_withdrawn, lender_amount as i64);
    assert_eq!(withdrawals[0].vault_amount_before, lender_amount as i64);
    assert_eq!(withdrawals[0].vault_amount_after, 0);

    Ok(())
}

#[tokio::test]
#[serial]
async fn lender_vault_withdrawal_on_liquidation_indexes_full_withdrawal() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 20, 100).await?;

    let (repay_tx, _) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let repay_txid = repay_tx.txid();

    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &repay_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    let lender_vault = vault_of_type(&vaults, VaultType::Lender);
    let lender_amount = lender_vault.amount as u64;

    let liquidation_tx = build_lender_vault_withdraw_on_liquidation_tx(
        vec![
            OutPoint {
                txid: repay_txid,
                vout: 1,
            },
            OutPoint {
                txid: repay_txid,
                vout: lender_vault.vout as u32,
            },
        ],
        &offer,
        lender_amount,
    )?;

    process_tx_through_registry(
        &pool,
        &mut registry,
        &liquidation_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Liquidated
    );

    let active_vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(active_vaults.len(), 1);
    assert_eq!(active_vaults[0].vault_type, VaultType::ProtocolFee);

    let withdrawals = fetch_offer_vault_withdrawals(&pool, offer_id).await?;
    assert_eq!(withdrawals.len(), 1);
    assert_eq!(withdrawals[0].vault_type, VaultType::Lender);
    assert!(withdrawals[0].is_full);
    assert_eq!(withdrawals[0].amount_withdrawn, lender_amount as i64);
    assert_eq!(withdrawals[0].vault_amount_before, lender_amount as i64);
    assert_eq!(withdrawals[0].vault_amount_after, 0);

    Ok(())
}

#[tokio::test]
#[serial]
async fn lender_vault_withdrawal_on_liquidation_without_offer_spend_keeps_offer_active()
-> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 20, 100).await?;

    let (repay_tx, _) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let repay_txid = repay_tx.txid();

    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &repay_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;

    let balances_before = fetch_offer_balances(&pool, offer_id).await?;
    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    let lender_vault = vault_of_type(&vaults, VaultType::Lender);
    let lender_amount = lender_vault.amount as u64;

    let withdrawal_tx = build_lender_vault_withdraw_on_liquidation_tx(
        vec![OutPoint {
            txid: repay_txid,
            vout: lender_vault.vout as u32,
        }],
        &offer,
        lender_amount,
    )?;

    process_tx_through_registry(
        &pool,
        &mut registry,
        &withdrawal_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Active
    );
    assert_eq!(
        count_unspent_utxos_of_type(&pool, offer_id, UtxoType::ActiveOffer).await?,
        1
    );
    assert_eq!(
        fetch_offer_balances(&pool, offer_id).await?,
        balances_before
    );

    let active_vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(active_vaults.len(), 1);
    assert_eq!(active_vaults[0].vault_type, VaultType::ProtocolFee);

    let withdrawals = fetch_offer_vault_withdrawals(&pool, offer_id).await?;
    assert_eq!(withdrawals.len(), 1);
    assert_eq!(withdrawals[0].vault_type, VaultType::Lender);
    assert!(withdrawals[0].is_full);
    assert_eq!(withdrawals[0].amount_withdrawn, lender_amount as i64);
    assert_eq!(withdrawals[0].vault_amount_before, lender_amount as i64);
    assert_eq!(withdrawals[0].vault_amount_after, 0);

    Ok(())
}

/// A second partial repayment with an extra principal output at the pre-repayment script of
/// `junk_vault_type`. The covenants only pin their own positions, so the extra output is valid
/// and must not be read as a withdrawal of the spent vault.
async fn second_partial_repayment_with_junk_at_old_vault_script(
    junk_vault_type: VaultType,
) -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, mut offer) =
        seed_trackable_active_offer(&pool, factory_id, 2, 100).await?;

    let (first_tx, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = first_tx.txid();

    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &first_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;

    offer.current_debt = debt_after_first as i64;
    let params = offer_lending_params(&offer)?;
    offer.collateral_remaining -= params
        .offer_parameters
        .get_collateral_for_principal(FIRST_PARTIAL_AMOUNT)
        as i64;

    let mut second_tx = build_second_partial_repayment_tx(
        OutPoint {
            txid: first_txid,
            vout: 1,
        },
        OutPoint {
            txid: first_txid,
            vout: 2,
        },
        Some(OutPoint {
            txid: first_txid,
            vout: 3,
        }),
        &offer,
        debt_after_first,
        SECOND_PARTIAL_AMOUNT,
    )?;
    let old_vault = junk_vault_type.get_vault(&params, debt_after_first);
    second_tx.output.push(explicit_output(
        params.principal_asset_id,
        1,
        old_vault.get_script_pubkey(),
    ));
    let second_txid = second_tx.txid();

    process_tx_through_registry(
        &pool,
        &mut registry,
        &second_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    assert!(
        vaults
            .iter()
            .all(|vault| vault.txid == second_txid.to_byte_array().to_vec())
    );
    assert_eq!(vault_of_type(&vaults, VaultType::Lender).vout, 2);
    assert_eq!(vault_of_type(&vaults, VaultType::ProtocolFee).vout, 3);
    assert_eq!(
        count_offer_vault_withdrawals(&pool, offer_id, None).await?,
        0
    );
    assert_eq!(count_offer_repayments(&pool, offer_id, None).await?, 2);

    Ok(())
}

#[tokio::test]
#[serial]
async fn second_partial_repayment_ignores_output_at_old_lender_vault_script() -> anyhow::Result<()>
{
    second_partial_repayment_with_junk_at_old_vault_script(VaultType::Lender).await
}

#[tokio::test]
#[serial]
async fn second_partial_repayment_ignores_output_at_old_protocol_vault_script() -> anyhow::Result<()>
{
    second_partial_repayment_with_junk_at_old_vault_script(VaultType::ProtocolFee).await
}

fn vault_of_type(
    vaults: &[lending_indexer::models::OfferVaultModel],
    vault_type: VaultType,
) -> &lending_indexer::models::OfferVaultModel {
    vaults
        .iter()
        .find(|vault| vault.vault_type == vault_type)
        .unwrap_or_else(|| panic!("missing {vault_type:?} vault"))
}

#[tokio::test]
#[serial]
async fn first_partial_repayment_creates_unfinalized_vaults() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 4, 100).await?;

    let (tx, debt_after) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &tx, TRACKABLE_REPAYMENT_HEIGHT).await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Active
    );
    let (debt, _collateral) = fetch_offer_balances(&pool, offer_id).await?;
    assert_eq!(debt as u64, debt_after);

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    assert!(vaults.iter().all(|vault| !vault.is_finalized));
    assert_eq!(
        count_unspent_utxos_of_type(&pool, offer_id, UtxoType::ActiveOffer).await?,
        1
    );
    assert_eq!(
        count_offer_repayments(&pool, offer_id, Some(false)).await?,
        1
    );
    assert_eq!(
        count_offer_vault_withdrawals(&pool, offer_id, None).await?,
        0
    );

    Ok(())
}

#[tokio::test]
#[serial]
async fn partial_that_completes_fee_finalizes_protocol_vault() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, mut offer) =
        seed_trackable_active_offer(&pool, factory_id, 5, 100).await?;

    let (first_tx, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = first_tx.txid();

    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &first_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;

    apply_repayment_to_offer(&mut offer, FIRST_PARTIAL_AMOUNT)?;
    let params = offer_lending_params(&offer)?;
    let remaining_fee = params.offer_parameters.get_fee_to_repay(debt_after_first);
    assert!(remaining_fee > 0);

    let second_tx = build_second_partial_repayment_tx(
        OutPoint {
            txid: first_txid,
            vout: 1,
        },
        OutPoint {
            txid: first_txid,
            vout: 2,
        },
        Some(OutPoint {
            txid: first_txid,
            vout: 3,
        }),
        &offer,
        debt_after_first,
        remaining_fee,
    )?;
    let second_txid = second_tx.txid();

    process_tx_through_registry(
        &pool,
        &mut registry,
        &second_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Active
    );

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    let protocol = vault_of_type(&vaults, VaultType::ProtocolFee);
    assert!(!lender.is_finalized);
    assert!(protocol.is_finalized);
    assert_eq!(
        protocol.already_supplied as u64,
        params.get_protocol_fee_vault_parameters().supply_goal
    );
    assert_eq!(lender.txid, second_txid.to_byte_array().to_vec());
    assert_eq!(protocol.txid, second_txid.to_byte_array().to_vec());
    assert_eq!(
        params
            .offer_parameters
            .get_repayment_phase(debt_after_first - remaining_fee),
        lending_contracts::programs::lending::OfferRepaymentPhase::RepayingPrincipal
    );

    Ok(())
}

#[tokio::test]
#[serial]
async fn principal_phase_partial_does_not_spend_protocol_vault() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, mut offer) =
        seed_trackable_active_offer(&pool, factory_id, 6, 100).await?;

    let (first_tx, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = first_tx.txid();
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &first_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;
    apply_repayment_to_offer(&mut offer, FIRST_PARTIAL_AMOUNT)?;

    let params = offer_lending_params(&offer)?;
    let remaining_fee = params.offer_parameters.get_fee_to_repay(debt_after_first);
    let second_tx = build_second_partial_repayment_tx(
        OutPoint {
            txid: first_txid,
            vout: 1,
        },
        OutPoint {
            txid: first_txid,
            vout: 2,
        },
        Some(OutPoint {
            txid: first_txid,
            vout: 3,
        }),
        &offer,
        debt_after_first,
        remaining_fee,
    )?;
    let second_txid = second_tx.txid();
    process_tx_through_registry(
        &pool,
        &mut registry,
        &second_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;
    apply_repayment_to_offer(&mut offer, remaining_fee)?;

    let protocol_before = vault_of_type(
        &fetch_active_vault_rows(&pool, offer_id).await?,
        VaultType::ProtocolFee,
    )
    .clone();

    const PRINCIPAL_PARTIAL: u64 = 1_000;
    let principal_tx = build_principal_phase_partial_repayment_tx(
        OutPoint {
            txid: second_txid,
            vout: 1,
        },
        OutPoint {
            txid: second_txid,
            vout: 2,
        },
        &offer,
        offer.current_debt as u64,
        PRINCIPAL_PARTIAL,
    )?;
    let principal_txid = principal_tx.txid();
    process_tx_through_registry(
        &pool,
        &mut registry,
        &principal_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 2,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Active
    );
    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    let protocol = vault_of_type(&vaults, VaultType::ProtocolFee);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    assert_eq!(protocol.txid, protocol_before.txid);
    assert_eq!(protocol.vout, protocol_before.vout);
    assert!(protocol.is_finalized);
    assert!(!lender.is_finalized);
    assert_eq!(lender.txid, principal_txid.to_byte_array().to_vec());

    Ok(())
}

#[tokio::test]
#[serial]
async fn full_repayment_after_partials_finalizes_lender_vault() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, mut offer) =
        seed_trackable_active_offer(&pool, factory_id, 7, 100).await?;

    let (first_tx, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = first_tx.txid();
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &first_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;
    apply_repayment_to_offer(&mut offer, FIRST_PARTIAL_AMOUNT)?;

    let params = offer_lending_params(&offer)?;
    let remaining_fee = params.offer_parameters.get_fee_to_repay(debt_after_first);
    let second_tx = build_second_partial_repayment_tx(
        OutPoint {
            txid: first_txid,
            vout: 1,
        },
        OutPoint {
            txid: first_txid,
            vout: 2,
        },
        Some(OutPoint {
            txid: first_txid,
            vout: 3,
        }),
        &offer,
        debt_after_first,
        remaining_fee,
    )?;
    let second_txid = second_tx.txid();
    process_tx_through_registry(
        &pool,
        &mut registry,
        &second_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;
    apply_repayment_to_offer(&mut offer, remaining_fee)?;

    let full_tx = build_full_repayment_after_partials_tx(
        OutPoint {
            txid: second_txid,
            vout: 1,
        },
        OutPoint {
            txid: second_txid,
            vout: 2,
        },
        None,
        &offer,
    )?;
    process_tx_through_registry(
        &pool,
        &mut registry,
        &full_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 2,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Repaid
    );
    let (debt, collateral) = fetch_offer_balances(&pool, offer_id).await?;
    assert_eq!(debt, 0);
    assert_eq!(collateral, 0);
    assert_eq!(
        count_unspent_utxos_of_type(&pool, offer_id, UtxoType::ActiveOffer).await?,
        0
    );

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    assert!(vault_of_type(&vaults, VaultType::Lender).is_finalized);
    assert!(vault_of_type(&vaults, VaultType::ProtocolFee).is_finalized);
    assert_eq!(
        count_offer_repayments(&pool, offer_id, Some(true)).await?,
        1
    );
    assert_eq!(count_offer_repayments(&pool, offer_id, None).await?, 3);

    Ok(())
}

#[tokio::test]
#[serial]
async fn first_partial_that_covers_full_fee_finalizes_protocol_vault() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 8, 100).await?;

    let params = offer_lending_params(&offer)?;
    let total_fee = params.offer_parameters.get_total_fee();
    let (tx, debt_after) = build_first_partial_repayment_tx(active_outpoint, &offer, total_fee)?;
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &tx, TRACKABLE_REPAYMENT_HEIGHT).await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Active
    );
    assert_eq!(
        params.offer_parameters.get_repayment_phase(debt_after),
        lending_contracts::programs::lending::OfferRepaymentPhase::RepayingPrincipal
    );

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    assert!(!vault_of_type(&vaults, VaultType::Lender).is_finalized);
    assert!(vault_of_type(&vaults, VaultType::ProtocolFee).is_finalized);

    Ok(())
}

#[tokio::test]
#[serial]
async fn lender_vault_withdraw_part_indexes_withdrawal_history() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 9, 100).await?;

    let (tx, _debt_after) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = tx.txid();
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &tx, TRACKABLE_REPAYMENT_HEIGHT).await?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    let lender = vault_of_type(&vaults, VaultType::Lender);
    assert!(!lender.is_finalized);

    let amount_before = lender.amount as u64;
    let amount_to_withdraw = amount_before / 2;
    assert!(amount_to_withdraw > 0);

    let withdraw_tx = build_vault_withdraw_part_tx(
        OutPoint {
            txid: first_txid,
            vout: lender.vout as u32,
        },
        &offer,
        VaultType::Lender,
        lender.already_supplied as u64,
        amount_before,
        amount_to_withdraw,
    )?;

    process_tx_through_registry(
        &pool,
        &mut registry,
        &withdraw_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Active
    );

    let vaults_after = fetch_active_vault_rows(&pool, offer_id).await?;
    let lender_after = vault_of_type(&vaults_after, VaultType::Lender);
    assert_eq!(
        lender_after.amount as u64,
        amount_before - amount_to_withdraw
    );
    assert_eq!(lender_after.already_supplied, lender.already_supplied);
    assert!(!lender_after.is_finalized);

    let withdrawals = fetch_offer_vault_withdrawals(&pool, offer_id).await?;
    assert_eq!(withdrawals.len(), 1);
    assert!(!withdrawals[0].is_full);
    assert_eq!(withdrawals[0].vault_type, VaultType::Lender);
    assert_eq!(withdrawals[0].amount_withdrawn, amount_to_withdraw as i64);
    assert_eq!(withdrawals[0].vault_amount_before, amount_before as i64);
    assert_eq!(
        withdrawals[0].vault_amount_after,
        (amount_before - amount_to_withdraw) as i64
    );

    Ok(())
}

#[tokio::test]
#[serial]
async fn protocol_vault_withdraw_all_does_not_claim_offer() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer(&pool, factory_id, 10, 100).await?;

    let repay_tx = build_full_repayment_tx(active_outpoint, &offer)?;
    let repay_txid = repay_tx.txid();
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &repay_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Repaid
    );

    let params = offer_lending_params(&offer)?;
    let protocol_fee = params.offer_parameters.get_total_protocol_fee();

    let claim_tx = build_protocol_vault_withdraw_all_tx(
        vec![OutPoint {
            txid: repay_txid,
            vout: 2,
        }],
        &offer,
        protocol_fee,
    )?;

    process_tx_through_registry(
        &pool,
        &mut registry,
        &claim_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Repaid
    );

    let active_vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(active_vaults.len(), 1);
    assert_eq!(active_vaults[0].vault_type, VaultType::Lender);

    let withdrawals = fetch_offer_vault_withdrawals(&pool, offer_id).await?;
    assert_eq!(withdrawals.len(), 1);
    assert_eq!(withdrawals[0].vault_type, VaultType::ProtocolFee);
    assert!(withdrawals[0].is_full);
    assert_eq!(withdrawals[0].amount_withdrawn, protocol_fee as i64);
    assert_eq!(withdrawals[0].vault_amount_after, 0);

    Ok(())
}

#[tokio::test]
#[serial]
async fn batch_withdraw_of_protocol_vaults_indexes_each_vault() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;

    let mut seeded = Vec::new();
    for txid_seed in [11, 12] {
        seeded.push(seed_trackable_active_offer(&pool, factory_id, txid_seed, 100).await?);
    }

    let mut registry = load_registry(&pool).await?;
    let mut protocol_vaults = Vec::new();
    for (height, (offer_id, active_outpoint, offer)) in (TRACKABLE_REPAYMENT_HEIGHT..).zip(&seeded)
    {
        let repay_tx = build_full_repayment_tx(*active_outpoint, offer)?;
        process_tx_through_registry(&pool, &mut registry, &repay_tx, height).await?;
        protocol_vaults.push((*offer_id, OutPoint::new(repay_tx.txid(), 2)));
    }

    let offer = &seeded[0].2;
    let protocol_fee = offer_lending_params(offer)?
        .offer_parameters
        .get_total_protocol_fee();

    let batch_tx = build_protocol_vault_withdraw_all_tx(
        protocol_vaults
            .iter()
            .map(|(_, outpoint)| *outpoint)
            .collect(),
        offer,
        protocol_fee * protocol_vaults.len() as u64,
    )?;
    let batch_txid = batch_tx.txid().to_byte_array().to_vec();

    process_tx_through_registry(
        &pool,
        &mut registry,
        &batch_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 10,
    )
    .await?;

    for (offer_id, _) in &protocol_vaults {
        assert_eq!(
            fetch_offer_status(&pool, *offer_id).await?,
            OfferStatus::Repaid
        );

        let active_vaults = fetch_active_vault_rows(&pool, *offer_id).await?;
        assert_eq!(active_vaults.len(), 1);
        assert_eq!(active_vaults[0].vault_type, VaultType::Lender);

        let withdrawals = fetch_offer_vault_withdrawals(&pool, *offer_id).await?;
        assert_eq!(withdrawals.len(), 1);
        assert_eq!(withdrawals[0].txid, batch_txid);
        assert_eq!(withdrawals[0].vault_type, VaultType::ProtocolFee);
        assert!(withdrawals[0].is_full);
        assert_eq!(withdrawals[0].amount_withdrawn, protocol_fee as i64);
        assert_eq!(withdrawals[0].vault_amount_after, 0);
    }

    Ok(())
}

#[tokio::test]
#[serial]
async fn zero_protocol_fee_offer_tracks_only_lender_vault() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, mut offer) =
        seed_trackable_active_offer_with_fee_rate(&pool, factory_id, 30, 100, 0).await?;
    let mut registry = load_registry(&pool).await?;

    let (first_tx, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, FIRST_PARTIAL_AMOUNT)?;
    let first_txid = first_tx.txid();
    process_tx_through_registry(&pool, &mut registry, &first_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;
    apply_repayment_to_offer(&mut offer, FIRST_PARTIAL_AMOUNT)?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 1);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    assert_eq!(lender.amount, FIRST_PARTIAL_AMOUNT as i64);
    assert_eq!(lender.vout, 2);
    assert!(!lender.is_finalized);

    // Still repaying interest: without a protocol fee vault the lender vault is the only one spent.
    let second_tx = build_second_partial_repayment_tx(
        OutPoint {
            txid: first_txid,
            vout: 1,
        },
        OutPoint {
            txid: first_txid,
            vout: 2,
        },
        None,
        &offer,
        debt_after_first,
        SECOND_PARTIAL_AMOUNT,
    )?;
    let second_txid = second_tx.txid();
    process_tx_through_registry(
        &pool,
        &mut registry,
        &second_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;
    apply_repayment_to_offer(&mut offer, SECOND_PARTIAL_AMOUNT)?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 1);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    assert_eq!(
        lender.amount,
        (FIRST_PARTIAL_AMOUNT + SECOND_PARTIAL_AMOUNT) as i64
    );
    assert_eq!(lender.txid, second_txid.to_byte_array().to_vec());

    let full_tx = build_full_repayment_after_partials_tx(
        OutPoint {
            txid: second_txid,
            vout: 1,
        },
        OutPoint {
            txid: second_txid,
            vout: 2,
        },
        None,
        &offer,
    )?;
    process_tx_through_registry(
        &pool,
        &mut registry,
        &full_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 2,
    )
    .await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Repaid
    );

    let total = offer_lending_params(&offer)?
        .offer_parameters
        .get_total_amount_to_repay();
    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 1);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    assert!(lender.is_finalized);
    assert_eq!(lender.amount, total as i64);
    assert_eq!(
        count_vault_rows_of_type(&pool, offer_id, VaultType::ProtocolFee).await?,
        0
    );
    assert_eq!(count_offer_repayments(&pool, offer_id, None).await?, 3);

    Ok(())
}

#[tokio::test]
#[serial]
async fn zero_protocol_fee_full_repayment_creates_only_lender_vault() -> anyhow::Result<()> {
    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, offer) =
        seed_trackable_active_offer_with_fee_rate(&pool, factory_id, 31, 100, 0).await?;

    let tx = build_full_repayment_tx(active_outpoint, &offer)?;
    let mut registry = load_registry(&pool).await?;
    process_tx_through_registry(&pool, &mut registry, &tx, TRACKABLE_REPAYMENT_HEIGHT).await?;

    assert_eq!(
        fetch_offer_status(&pool, offer_id).await?,
        OfferStatus::Repaid
    );

    let total = offer_lending_params(&offer)?
        .offer_parameters
        .get_total_amount_to_repay();
    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 1);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    assert!(lender.is_finalized);
    assert_eq!(lender.amount, total as i64);
    assert_eq!(lender.vout, 1);

    Ok(())
}

#[tokio::test]
#[serial]
async fn protocol_fee_vault_is_created_by_first_repayment_with_protocol_share() -> anyhow::Result<()>
{
    const INSTALLMENT: u64 = 5;

    let pool = test_pool().await?;
    let factory_id = seed_minimal_factory(&pool).await?;
    let (offer_id, active_outpoint, mut offer) =
        seed_trackable_active_offer(&pool, factory_id, 32, 100).await?;
    let mut registry = load_registry(&pool).await?;

    // floor(5 * 10%) = 0: nothing for the protocol, so only the lender vault is created.
    let (first_tx, debt_after_first) =
        build_first_partial_repayment_tx(active_outpoint, &offer, INSTALLMENT)?;
    let first_txid = first_tx.txid();
    process_tx_through_registry(&pool, &mut registry, &first_tx, TRACKABLE_REPAYMENT_HEIGHT)
        .await?;
    apply_repayment_to_offer(&mut offer, INSTALLMENT)?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 1);
    assert_eq!(
        vault_of_type(&vaults, VaultType::Lender).amount,
        INSTALLMENT as i64
    );

    // floor(10 * 10%) - floor(5 * 10%) = 1: this repayment creates the protocol fee vault.
    let second_tx = build_second_partial_repayment_tx(
        OutPoint {
            txid: first_txid,
            vout: 1,
        },
        OutPoint {
            txid: first_txid,
            vout: 2,
        },
        None,
        &offer,
        debt_after_first,
        INSTALLMENT,
    )?;
    let second_txid = second_tx.txid();
    let debt_after_second = debt_after_first - INSTALLMENT;
    process_tx_through_registry(
        &pool,
        &mut registry,
        &second_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 1,
    )
    .await?;
    apply_repayment_to_offer(&mut offer, INSTALLMENT)?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    let protocol = vault_of_type(&vaults, VaultType::ProtocolFee).clone();
    assert_eq!(lender.amount, 9);
    assert_eq!(protocol.amount, 1);
    assert_eq!(protocol.already_supplied, 1);
    assert!(!protocol.is_finalized);
    assert_eq!(protocol.txid, second_txid.to_byte_array().to_vec());
    assert_eq!(protocol.vout, 3);
    assert_eq!(
        protocol.created_at_height,
        (TRACKABLE_REPAYMENT_HEIGHT + 1) as i64
    );

    // floor(15 * 10%) - floor(10 * 10%) = 0: the protocol fee vault is left untouched.
    let third_tx = build_second_partial_repayment_tx(
        OutPoint {
            txid: second_txid,
            vout: 1,
        },
        OutPoint {
            txid: second_txid,
            vout: 2,
        },
        None,
        &offer,
        debt_after_second,
        INSTALLMENT,
    )?;
    let third_txid = third_tx.txid();
    process_tx_through_registry(
        &pool,
        &mut registry,
        &third_tx,
        TRACKABLE_REPAYMENT_HEIGHT + 2,
    )
    .await?;

    let vaults = fetch_active_vault_rows(&pool, offer_id).await?;
    assert_eq!(vaults.len(), 2);
    let lender = vault_of_type(&vaults, VaultType::Lender);
    assert_eq!(lender.amount, 14);
    assert_eq!(lender.txid, third_txid.to_byte_array().to_vec());
    let protocol_after = vault_of_type(&vaults, VaultType::ProtocolFee);
    assert_eq!(protocol_after.id, protocol.id);
    assert_eq!(protocol_after.amount, 1);
    assert_eq!(
        count_vault_rows_of_type(&pool, offer_id, VaultType::ProtocolFee).await?,
        1
    );

    Ok(())
}
