mod utils;

use std::collections::HashMap;

use anyhow::Context;
use lending_indexer::models::OfferStatus;
use lending_session::{Session, SessionError};
use simplex::simplicityhl::elements::AssetId;
use sqlx::PgPool;
use uuid::Uuid;

use utils::{
    DEFAULT_LOAN_EXPIRATION_OFFSET, IndexedFactoryState, OfferCreation, TEST_PRINCIPAL_AMOUNT,
    accept_pending_offer, assert_offer_status, build_session, build_session_with_signer,
    cancel_pending_offer, claim_borrower_principal, claim_lender_vault, create_active_factory,
    fund_asset_outputs, fund_policy_output, issue_asset, liquidate_active_offer, offer_params,
    partially_repay_active_offer, remove_factory_and_index_it, repay_active_offer,
    setup_it_context, setup_pending_offer, setup_pending_offer_with_existing_factory,
    start_indexer_api, transfer_factory_auth_and_index,
};

const BORROWER_PRINCIPAL_ASSET_SUPPLY: u64 = 30_000;
const LIQUIDATION_LOAN_EXPIRATION_OFFSET: u32 = 20;
const PARTIAL_REPAYMENT_AMOUNT: u64 = 3_000;

async fn setup_pending_offer_using_first_active_factory(
    borrower: &Session,
    pool: &PgPool,
    factories: &mut HashMap<Uuid, IndexedFactoryState>,
    principal_asset_id: AssetId,
) -> anyhow::Result<(i64, OfferCreation, Uuid)> {
    let borrower_script_hex = borrower.signer_script_hex();
    let factory_id = borrower
        .indexer()
        .get_factories_by_script(&borrower_script_hex)
        .await?
        .into_iter()
        .next()
        .context("expected at least one active factory for borrower")?
        .id;
    let factory = factories
        .get_mut(&factory_id)
        .context("active factory missing in in-memory tracking map")?;
    let (offer_id, offer) = setup_pending_offer_with_existing_factory(
        borrower,
        pool,
        factory,
        principal_asset_id,
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )
    .await?;
    Ok((offer_id, offer, factory_id))
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn full_loan_cycle_with_claim_principal_completes_to_claimed(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    let (_, accept_txid) = accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    claim_borrower_principal(&borrower, &pool, offer_id, &offer, accept_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    let repay_txid = repay_active_offer(&borrower, &pool, offer_id, &offer.parameters).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Repaid).await?;

    claim_lender_vault(&lender, &pool, offer_id, accept_txid, repay_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Claimed).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn full_loan_cycle_without_claim_principal_completes_to_claimed(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    let (_, accept_txid) = accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    let repay_txid = repay_active_offer(&borrower, &pool, offer_id, &offer.parameters).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Repaid).await?;

    claim_lender_vault(&lender, &pool, offer_id, accept_txid, repay_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Claimed).await?;

    server_handle.abort();
    Ok(())
}

// The first partial repayment covers the whole fee and creates both vaults, the second one only
// supplies the lender vault, and the full repayment finalizes it.
#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn full_loan_cycle_with_partial_repayments_completes_to_claimed(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    let (_, accept_txid) = accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    claim_borrower_principal(&borrower, &pool, offer_id, &offer, accept_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    for _ in 0..2 {
        partially_repay_active_offer(
            &borrower,
            &pool,
            offer_id,
            &offer.parameters,
            PARTIAL_REPAYMENT_AMOUNT,
        )
        .await?;
        assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;
    }

    let repay_txid = repay_active_offer(&borrower, &pool, offer_id, &offer.parameters).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Repaid).await?;

    claim_lender_vault(&lender, &pool, offer_id, accept_txid, repay_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Claimed).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn pending_offer_can_be_cancelled_by_borrower(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    cancel_pending_offer(&borrower, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Cancelled).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn expired_active_offer_can_be_liquidated_by_lender(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            LIQUIDATION_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    let (_, accept_txid) = accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    fund_asset_outputs(&borrower, lender.signer(), principal_asset_id, &[1])?;
    context
        .get_network_utils()
        .mine_until_height((offer.parameters.offer_parameters.loan_expiration_time + 1) as u64)?;

    liquidate_active_offer(&lender, &pool, offer_id, accept_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Liquidated).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claimed_principal_then_expired_offer_can_be_liquidated(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            LIQUIDATION_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    let (_, accept_txid) = accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    claim_borrower_principal(&borrower, &pool, offer_id, &offer, accept_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    fund_asset_outputs(&borrower, lender.signer(), principal_asset_id, &[1])?;
    context
        .get_network_utils()
        .mine_until_height((offer.parameters.offer_parameters.loan_expiration_time + 1) as u64)?;

    liquidate_active_offer(&lender, &pool, offer_id, accept_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Liquidated).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn same_factory_supports_two_sequential_full_loan_cycles(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let mut factory = create_active_factory(&borrower, &pool).await?;
    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;

    for _ in 0..2 {
        let (offer_id, offer) = setup_pending_offer_with_existing_factory(
            &borrower,
            &pool,
            &mut factory,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )
        .await?;
        assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

        fund_asset_outputs(
            &borrower,
            lender.signer(),
            principal_asset_id,
            &[TEST_PRINCIPAL_AMOUNT],
        )?;
        let (_, accept_txid) = accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
        assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

        claim_borrower_principal(&borrower, &pool, offer_id, &offer, accept_txid).await?;
        let repay_txid = repay_active_offer(&borrower, &pool, offer_id, &offer.parameters).await?;
        assert_offer_status(&borrower, offer_id, OfferStatus::Repaid).await?;

        claim_lender_vault(&lender, &pool, offer_id, accept_txid, repay_txid).await?;
        assert_offer_status(&borrower, offer_id, OfferStatus::Claimed).await?;
    }

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn parallel_pending_offers_cancel_one_does_not_block_the_other(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let mut factory = create_active_factory(&borrower, &pool).await?;
    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;

    let (offer_a_id, offer_a) = setup_pending_offer_with_existing_factory(
        &borrower,
        &pool,
        &mut factory,
        principal_asset_id,
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )
    .await?;
    let (offer_b_id, offer_b) = setup_pending_offer_with_existing_factory(
        &borrower,
        &pool,
        &mut factory,
        principal_asset_id,
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )
    .await?;
    assert_offer_status(&borrower, offer_a_id, OfferStatus::Pending).await?;
    assert_offer_status(&borrower, offer_b_id, OfferStatus::Pending).await?;

    cancel_pending_offer(&borrower, &pool, offer_a_id, &offer_a).await?;
    assert_offer_status(&borrower, offer_a_id, OfferStatus::Cancelled).await?;
    assert_offer_status(&borrower, offer_b_id, OfferStatus::Pending).await?;

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    let (_, accept_txid) = accept_pending_offer(&lender, &pool, offer_b_id, &offer_b).await?;
    claim_borrower_principal(&borrower, &pool, offer_b_id, &offer_b, accept_txid).await?;
    let repay_txid = repay_active_offer(&borrower, &pool, offer_b_id, &offer_b.parameters).await?;
    claim_lender_vault(&lender, &pool, offer_b_id, accept_txid, repay_txid).await?;

    assert_offer_status(&borrower, offer_b_id, OfferStatus::Claimed).await?;
    assert_offer_status(&borrower, offer_a_id, OfferStatus::Cancelled).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn transferred_factory_auth_allows_create_offer_and_remove(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let factory_owner = build_session(&context, &indexer_url);
    let borrower = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    fund_policy_output(&factory_owner, borrower.signer(), 1_000_000)?;

    let mut factory = create_active_factory(&factory_owner, &pool).await?;
    transfer_factory_auth_and_index(&factory_owner, &borrower, &pool, &mut factory).await?;

    let create_result = borrower.create_factory().await;
    assert!(matches!(
        create_result,
        Err(SessionError::BorrowerAccountAlreadyExists)
    ));

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, offer) = setup_pending_offer_with_existing_factory(
        &borrower,
        &pool,
        &mut factory,
        principal_asset_id,
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    cancel_pending_offer(&borrower, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Cancelled).await?;

    remove_factory_and_index_it(&borrower, &pool, &factory).await?;
    let borrower_script_hex = borrower.signer_script_hex();
    let factories_after_remove = borrower
        .indexer()
        .get_factories_by_script(&borrower_script_hex)
        .await?;
    assert!(
        factories_after_remove.is_empty(),
        "borrower should have no active factories after removal"
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn remove_factories_interleaved_with_create_offer(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let donor_a = build_session_with_signer(&context, context.random_wallet(), &indexer_url);
    let donor_b = build_session_with_signer(&context, context.random_wallet(), &indexer_url);
    let donor_c = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    for donor in [&donor_a, &donor_b, &donor_c] {
        fund_policy_output(&borrower, donor.signer(), 1_000_000)?;
    }

    let mut factories = HashMap::<Uuid, IndexedFactoryState>::new();
    for donor in [&donor_a, &donor_b, &donor_c] {
        let mut factory = create_active_factory(donor, &pool).await?;
        transfer_factory_auth_and_index(donor, &borrower, &pool, &mut factory).await?;
        factories.insert(factory.id, factory);
    }

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;

    for _ in 0..3 {
        let borrower_script_hex = borrower.signer_script_hex();
        let active_before_remove = borrower
            .indexer()
            .get_factories_by_script(&borrower_script_hex)
            .await?;
        let to_remove = active_before_remove
            .first()
            .context("expected active factory before remove")?;
        let removing_factory = factories
            .remove(&to_remove.id)
            .context("removing factory not found in in-memory map")?;
        remove_factory_and_index_it(&borrower, &pool, &removing_factory).await?;

        if !factories.is_empty() {
            let (offer_id, offer, _) = setup_pending_offer_using_first_active_factory(
                &borrower,
                &pool,
                &mut factories,
                principal_asset_id,
            )
            .await?;
            assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;
            cancel_pending_offer(&borrower, &pool, offer_id, &offer).await?;
            assert_offer_status(&borrower, offer_id, OfferStatus::Cancelled).await?;
        }
    }

    let borrower_script_hex = borrower.signer_script_hex();
    let active_after_all_removes = borrower
        .indexer()
        .get_factories_by_script(&borrower_script_hex)
        .await?;
    assert!(
        active_after_all_removes.is_empty(),
        "all borrower factories should be removed"
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn recreate_factory_after_remove_allows_create_offer(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

    let first_factory = create_active_factory(&borrower, &pool).await?;
    remove_factory_and_index_it(&borrower, &pool, &first_factory).await?;

    let mut second_factory = create_active_factory(&borrower, &pool).await?;
    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, _) = setup_pending_offer_with_existing_factory(
        &borrower,
        &pool,
        &mut second_factory,
        principal_asset_id,
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    server_handle.abort();
    Ok(())
}
