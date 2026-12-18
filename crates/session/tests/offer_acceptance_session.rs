mod utils;

use lending_contracts::programs::lending::LendingOfferParameters;
use lending_contracts::programs::program::SimplexProgram;
use lending_indexer::indexer::update_offer_status;
use lending_indexer::models::OfferStatus;
use lending_session::SessionError;
use sqlx::PgPool;

use utils::{
    DEFAULT_LOAN_EXPIRATION_OFFSET, TEST_PRINCIPAL_AMOUNT, accept_pending_offer,
    assert_offer_status, build_session, build_session_with_signer, cancel_pending_offer,
    claim_lender_vault, dummy_principal_asset_id, fund_asset_outputs, issue_asset,
    liquidate_active_offer, offer_params, repay_active_offer, setup_it_context,
    setup_pending_offer, start_indexer_api,
};

const PRINCIPAL_PARTS: [u64; 2] = [6_000, 5_000];
const BORROWER_PRINCIPAL_ASSET_SUPPLY: u64 = 30_000;

fn assert_acceptance_tx_shape(
    accept: &lending_session::AcceptOfferTx,
    parameters: &LendingOfferParameters,
    principal_input_count: usize,
    expected_change: Option<u64>,
) {
    assert!(accept.active_offer.is_active_offer());
    assert_eq!(
        accept.transaction.n_inputs(),
        2 + principal_input_count,
        "pending offer + lender NFT + principal inputs"
    );

    let expected_outputs = 3 + usize::from(expected_change.is_some());
    assert_eq!(accept.transaction.n_outputs(), expected_outputs);

    let outputs = accept.transaction.outputs();
    assert_eq!(outputs[0].asset, parameters.collateral_asset_id);
    assert_eq!(
        outputs[0].amount,
        parameters.offer_parameters.collateral_amount
    );
    assert_eq!(outputs[1].asset, parameters.principal_asset_id);
    assert_eq!(
        outputs[1].amount,
        parameters.offer_parameters.principal_amount
    );
    assert_eq!(outputs[2].asset, parameters.lender_nft_asset_id);
    assert_eq!(outputs[2].amount, 1);

    if let Some(change) = expected_change {
        assert_eq!(outputs[3].asset, parameters.principal_asset_id);
        assert_eq!(outputs[3].amount, change);
    }
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_selects_multiple_principal_utxos_and_activates_offer(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender_signer = context.random_wallet();
    let lender = build_session_with_signer(&context, lender_signer, &indexer_url);

    let principal_asset_id = issue_asset(&borrower, 20_000)?;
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

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &PRINCIPAL_PARTS,
    )?;

    let lender_principal_before = lender.signer().get_utxos_asset(principal_asset_id)?;
    assert_eq!(
        lender_principal_before.len(),
        PRINCIPAL_PARTS.len(),
        "lender must hold multiple principal UTXOs"
    );
    assert!(
        lender_principal_before
            .iter()
            .all(|utxo| utxo.amount().unwrap() < TEST_PRINCIPAL_AMOUNT),
        "no single Utxo should cover the principal alone"
    );
    assert_eq!(
        lender_principal_before
            .iter()
            .map(|utxo| utxo.amount().unwrap())
            .sum::<u64>(),
        PRINCIPAL_PARTS.iter().sum::<u64>()
    );

    let accept = lender.accept_offer(&offer_id.to_string()).await?;
    let expected_change =
        PRINCIPAL_PARTS.iter().sum::<u64>() - offer.parameters.offer_parameters.principal_amount;

    assert_acceptance_tx_shape(
        &accept,
        &offer.parameters,
        PRINCIPAL_PARTS.len(),
        Some(expected_change),
    );
    assert_eq!(
        accept.transaction.outputs()[2].script_pubkey,
        lender.signer().get_address().script_pubkey()
    );

    let receipt = lender.signer().broadcast(&accept.transaction)?;
    let accept_txid = receipt.txid();
    receipt.wait()?;

    assert!(
        borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&accept.active_offer.get_script_pubkey())?
            .iter()
            .any(|utxo| utxo.outpoint.txid == accept_txid),
        "active offer covenant must be created on-chain"
    );

    let principal_auth = offer.parameters.get_principal_output_asset_auth();
    assert!(
        borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&principal_auth.get_script_pubkey())?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == accept_txid
                    && utxo.amount().unwrap() == TEST_PRINCIPAL_AMOUNT
                    && utxo.asset().unwrap() == principal_asset_id
            }),
        "borrower principal must be locked under AssetAuth"
    );

    assert!(
        !lender
            .signer()
            .get_utxos_asset(offer.parameters.lender_nft_asset_id)?
            .is_empty(),
        "lender must receive the lender NFT"
    );
    assert!(
        lender
            .signer()
            .get_utxos_asset(principal_asset_id)?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == accept_txid && utxo.amount().unwrap() == expected_change
            }),
        "principal change must return to the lender wallet"
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_returns_offer_not_pending_for_active_offer(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, 20_000)?;
    let (offer_id, _) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;

    let mut sql_tx = pool.begin().await?;
    update_offer_status(&mut sql_tx, offer_id, OfferStatus::Active, 100).await?;
    sql_tx.commit().await?;

    let result = lender.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotPending)));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_returns_principal_utxo_not_found_without_funds(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, 20_000)?;
    let (offer_id, _) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;

    let result = lender.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::PrincipalUtxoNotFound)));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_fails_with_insufficient_principal(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, _) = setup_pending_offer(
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

    let partial_principal_amount = TEST_PRINCIPAL_AMOUNT - 1;
    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[partial_principal_amount],
    )?;
    let lender_principal_balance = lender
        .signer()
        .get_utxos_asset(principal_asset_id)?
        .iter()
        .map(|utxo| utxo.amount().unwrap())
        .sum::<u64>();
    assert_eq!(lender_principal_balance, partial_principal_amount);

    let result = lender.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::PrincipalUtxoNotFound)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_fails_on_already_active_offer(pool: PgPool) -> anyhow::Result<()> {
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
    accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    let result = lender.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotPending)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_fails_on_cancelled_offer(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let (offer_id, offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            dummy_principal_asset_id(),
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    cancel_pending_offer(&borrower, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Cancelled).await?;

    let result = lender.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotPending)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Cancelled).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_fails_on_claimed_offer(pool: PgPool) -> anyhow::Result<()> {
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

    let result = lender.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotPending)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Claimed).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn accept_offer_fails_on_liquidated_offer(pool: PgPool) -> anyhow::Result<()> {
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

    fund_asset_outputs(&borrower, lender.signer(), principal_asset_id, &[1])?;
    context
        .get_network_utils()
        .mine_until_height((offer.parameters.offer_parameters.loan_expiration_time + 1) as u64)?;

    liquidate_active_offer(&lender, &pool, offer_id, accept_txid).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Liquidated).await?;

    let result = lender.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotPending)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Liquidated).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn borrower_cannot_accept_own_pending_offer(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;

    let (offer_id, _) = setup_pending_offer(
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

    let result = borrower.accept_offer(&offer_id.to_string()).await;

    assert!(matches!(
        result,
        Err(SessionError::BorrowerCannotAcceptOwnOffer)
    ));
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    server_handle.abort();
    Ok(())
}
