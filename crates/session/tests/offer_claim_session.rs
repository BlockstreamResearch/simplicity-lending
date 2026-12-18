mod utils;

use lending_contracts::programs::program::SimplexProgram;
use lending_indexer::indexer::update_offer_status;
use lending_indexer::models::OfferStatus;
use lending_session::{IndexerClientError, SessionError};
use sqlx::PgPool;

use utils::{
    DEFAULT_LOAN_EXPIRATION_OFFSET, TEST_PRINCIPAL_AMOUNT, accept_pending_offer,
    assert_offer_status, build_session, build_session_with_signer, cancel_pending_offer,
    claim_borrower_principal, create_active_factory, dummy_principal_asset_id, fund_asset_outputs,
    issue_asset, liquidate_active_offer, offer_params, repay_active_offer, setup_it_context,
    setup_pending_offer, start_indexer_api,
};

const BORROWER_PRINCIPAL_ASSET_SUPPLY: u64 = 30_000;

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_unlocks_principal_and_returns_borrower_nft(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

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
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    accept_pending_offer(&lender, &pool, offer_id, &offer).await?;

    let principal_auth = offer.parameters.get_principal_output_asset_auth();
    assert!(
        !borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&principal_auth.get_script_pubkey())?
            .is_empty(),
        "borrower principal must be locked under AssetAuth after acceptance"
    );

    let claim_tx = borrower.claim_principal(&offer_id.to_string()).await?;

    assert_eq!(claim_tx.n_inputs(), 2, "AssetAuth principal + borrower NFT");
    assert_eq!(claim_tx.n_outputs(), 2, "borrower NFT + unlocked principal");

    let outputs = claim_tx.outputs();
    assert_eq!(outputs[0].asset, offer.parameters.borrower_nft_asset_id);
    assert_eq!(outputs[0].amount, 1);
    assert_eq!(
        outputs[0].script_pubkey,
        borrower.signer().get_address().script_pubkey()
    );
    assert_eq!(outputs[1].asset, offer.parameters.principal_asset_id);
    assert_eq!(
        outputs[1].amount,
        offer.parameters.offer_parameters.principal_amount
    );
    assert_eq!(
        outputs[1].script_pubkey,
        borrower.signer().get_confidential_address().script_pubkey()
    );
    assert_eq!(
        outputs[1].blinding_key,
        Some(borrower.signer().get_blinding_public_key())
    );

    let receipt = borrower.signer().broadcast(&claim_tx)?;
    let claim_txid = receipt.txid();
    receipt.wait()?;

    assert!(
        borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&principal_auth.get_script_pubkey())?
            .is_empty(),
        "AssetAuth principal Utxo must be spent by the claim"
    );
    assert!(
        borrower
            .signer()
            .get_utxos_asset(offer.parameters.borrower_nft_asset_id)?
            .iter()
            .any(|utxo| utxo.outpoint.txid == claim_txid && utxo.outpoint.vout == 0),
        "borrower NFT must return to the borrower's wallet"
    );
    assert!(
        borrower
            .signer()
            .get_utxos_asset(offer.parameters.principal_asset_id)?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == claim_txid
                    && utxo.outpoint.vout == 1
                    && utxo.amount().unwrap() == TEST_PRINCIPAL_AMOUNT
            }),
        "unlocked principal must return to the borrower's wallet"
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_returns_offer_not_active_for_pending_offer(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

    let (offer_id, _) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            dummy_principal_asset_id(),
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;

    let result = borrower.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_returns_borrower_principal_utxo_not_found_when_missing(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

    let (offer_id, _) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            dummy_principal_asset_id(),
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;

    let mut sql_tx = pool.begin().await?;
    update_offer_status(&mut sql_tx, offer_id, OfferStatus::Active, 100).await?;
    sql_tx.commit().await?;

    let result = borrower.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(
        result,
        Err(SessionError::BorrowerPrincipalUtxoNotFound)
    ));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_fails_for_unknown_offer_id(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

    let _factory = create_active_factory(&borrower, &pool).await?;

    let result = borrower.claim_principal("999999").await;

    assert!(matches!(
        result,
        Err(SessionError::Indexer(IndexerClientError::NotFound(_)))
    ));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_fails_on_pending_offer(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

    let (offer_id, _) = setup_pending_offer(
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

    let result = borrower.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_fails_on_cancelled_offer(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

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

    let result = borrower.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Cancelled).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_fails_on_repaid_offer(pool: PgPool) -> anyhow::Result<()> {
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

    repay_active_offer(&borrower, &pool, offer_id, &offer.parameters).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Repaid).await?;

    let result = borrower.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Repaid).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_fails_on_liquidated_offer(pool: PgPool) -> anyhow::Result<()> {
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

    let result = borrower.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Liquidated).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn claim_principal_fails_when_already_claimed(pool: PgPool) -> anyhow::Result<()> {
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

    let result = borrower.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(
        result,
        Err(SessionError::BorrowerPrincipalUtxoNotFound)
    ));
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn lender_cannot_claim_principal_on_active_offer(pool: PgPool) -> anyhow::Result<()> {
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

    let result = lender.claim_principal(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::BorrowerNftUtxoNotFound)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    server_handle.abort();
    Ok(())
}
