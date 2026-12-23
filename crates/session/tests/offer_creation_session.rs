mod utils;

use lending_contracts::programs::lending::LendingOffer;
use lending_contracts::programs::program::SimplexProgram;
use lending_session::SessionError;
use sqlx::PgPool;

use utils::{
    DEFAULT_LOAN_EXPIRATION_OFFSET, build_session, build_session_with_signer,
    dummy_principal_asset_id, ensure_nft_issuance_utxos, fund_policy_output, offer_params,
    setup_it_context, start_indexer_api,
};

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn create_offer_builds_and_broadcasts_pending_offer(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let session = build_session(&context, &indexer_url);

    ensure_nft_issuance_utxos(&session)?;

    let params = offer_params(
        &session,
        dummy_principal_asset_id(),
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )?;
    let expected_principal_asset = params.principal_asset_id;
    let expected_protocol_fee_asset = params.protocol_fee_keeper_asset_id;
    let expected_offer_parameters = params.offer_parameters;
    let create = session.create_offer(params).await?;
    let pending_parameters = *create.pending_offer.get_parameters();

    assert_eq!(create.transaction.n_inputs(), 2);
    assert_eq!(create.transaction.n_outputs(), 4);
    assert_eq!(
        create
            .transaction
            .inputs()
            .iter()
            .filter(|input| input.issuance_input.is_some())
            .count(),
        2
    );
    assert!(create.pending_offer.is_pending_offer());
    assert_eq!(
        pending_parameters.principal_asset_id,
        expected_principal_asset
    );
    assert_eq!(
        pending_parameters.protocol_fee_keeper_asset_id,
        expected_protocol_fee_asset
    );
    assert_eq!(
        pending_parameters.offer_parameters,
        expected_offer_parameters
    );
    assert_ne!(
        pending_parameters.borrower_nft_asset_id,
        pending_parameters.lender_nft_asset_id
    );

    let outputs = create.transaction.outputs();
    assert_eq!(outputs[0].asset, pending_parameters.borrower_nft_asset_id);
    assert_eq!(outputs[0].amount, 1);
    assert_eq!(outputs[1].asset, pending_parameters.lender_nft_asset_id);
    assert_eq!(outputs[1].amount, 1);
    assert_eq!(outputs[2].amount, 0);
    assert_eq!(outputs[3].asset, session.network().policy_asset());
    assert_eq!(
        outputs[3].amount,
        expected_offer_parameters.collateral_amount
    );

    let receipt = session.signer().broadcast(&create.transaction)?;
    let offer_creation_txid = receipt.txid();
    receipt.wait()?;

    let chain_tx = session
        .signer()
        .get_provider()?
        .fetch_transaction(&offer_creation_txid)?;
    let decoded =
        LendingOffer::try_from_tx(&chain_tx, expected_protocol_fee_asset, session.network())?;
    let decoded_parameters = decoded.offer.get_parameters();

    assert_eq!(
        decoded_parameters.principal_asset_id,
        pending_parameters.principal_asset_id
    );
    assert_eq!(
        decoded_parameters.borrower_nft_asset_id,
        pending_parameters.borrower_nft_asset_id
    );
    assert_eq!(
        decoded_parameters.lender_nft_asset_id,
        pending_parameters.lender_nft_asset_id
    );
    assert_eq!(
        decoded_parameters.offer_parameters,
        pending_parameters.offer_parameters
    );
    assert!(
        !session
            .signer()
            .get_utxos_asset(pending_parameters.borrower_nft_asset_id)?
            .is_empty()
    );
    assert!(
        !session
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&create.pending_offer.get_script_pubkey())?
            .is_empty()
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn create_offer_needs_a_second_policy_utxo(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool).await?;
    let donor = build_session(&context, &indexer_url);
    let borrower = build_session_with_signer(&context, context.random_wallet(), &indexer_url);
    fund_policy_output(&donor, borrower.signer(), 1_000_000)?;

    let params = || {
        offer_params(
            &borrower,
            dummy_principal_asset_id(),
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )
    };

    let result = borrower.create_offer(params()?).await;
    assert!(matches!(result, Err(SessionError::NftIssuanceUtxoNotFound)));

    ensure_nft_issuance_utxos(&borrower)?;
    let create = borrower.create_offer(params()?).await?;
    borrower.signer().broadcast(&create.transaction)?.wait()?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn create_offer_fails_with_insufficient_collateral(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool).await?;
    let donor = build_session(&context, &indexer_url);
    let borrower = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let params = offer_params(
        &borrower,
        dummy_principal_asset_id(),
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )?;
    for _ in 0..2 {
        fund_policy_output(
            &donor,
            borrower.signer(),
            params.offer_parameters.collateral_amount / 2 - 1,
        )?;
    }

    let result = borrower.create_offer(params).await;

    assert!(matches!(result, Err(SessionError::CollateralUtxoNotFound)));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn create_offer_rejects_terms_that_can_never_complete(pool: PgPool) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool).await?;
    let session = build_session(&context, &indexer_url);

    let mut params = offer_params(
        &session,
        dummy_principal_asset_id(),
        DEFAULT_LOAN_EXPIRATION_OFFSET,
    )?;
    params.offer_parameters.principal_amount = u64::MAX;

    let result = session.create_offer(params).await;

    assert!(matches!(result, Err(SessionError::InvalidOfferParameters)));

    server_handle.abort();
    Ok(())
}
