mod utils;

use lending_contracts::programs::program::SimplexProgram;
use lending_indexer::models::OfferStatus;
use lending_session::SessionError;
use sqlx::PgPool;

use utils::{
    DEFAULT_LOAN_EXPIRATION_OFFSET, TEST_PRINCIPAL_AMOUNT, accept_pending_offer,
    assert_offer_status, build_session, build_session_with_signer, claim_borrower_principal,
    claim_lender_vault, dummy_principal_asset_id, fund_asset_outputs, issue_asset,
    liquidate_active_offer, offer_params, partially_repay_active_offer, repay_active_offer,
    setup_it_context, setup_pending_offer, start_indexer_api,
};

const BORROWER_PRINCIPAL_ASSET_SUPPLY: u64 = 30_000;
const PARTIAL_REPAYMENT_AMOUNT: u64 = 3_000;

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_burns_borrower_nft_and_returns_collateral_to_borrower(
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

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    accept_pending_offer(&lender, &pool, offer_id, &offer).await?;

    let borrower_principal_before = borrower
        .signer()
        .get_utxos_asset(principal_asset_id)?
        .into_iter()
        .next()
        .expect("borrower must hold leftover principal asset after funding the lender")
        .explicit_amount();

    let total_amount_to_repay = offer
        .parameters
        .offer_parameters
        .get_total_amount_to_repay();
    let total_protocol_fee = offer.parameters.offer_parameters.get_total_protocol_fee();
    let expected_lender_vault_amount = total_amount_to_repay - total_protocol_fee;
    let expected_change = borrower_principal_before - total_amount_to_repay;

    assert!(borrower_principal_before >= total_amount_to_repay);

    let repay_tx = borrower.repay_offer(&offer_id.to_string()).await?;

    assert_eq!(
        repay_tx.n_inputs(),
        3,
        "borrower NFT + active offer + principal"
    );
    assert_eq!(
        repay_tx.n_outputs(),
        5,
        "burned NFT + lender vault + protocol fee vault + collateral + principal change"
    );

    let outputs = repay_tx.outputs();
    assert_eq!(outputs[0].asset, offer.parameters.borrower_nft_asset_id);
    assert_eq!(outputs[0].amount, 1);
    assert!(outputs[0].script_pubkey.is_op_return());

    assert_eq!(outputs[1].asset, offer.parameters.principal_asset_id);
    assert_eq!(outputs[1].amount, expected_lender_vault_amount);
    assert_eq!(
        outputs[1].script_pubkey,
        offer.parameters.get_lender_vault(0).get_script_pubkey()
    );

    assert_eq!(outputs[2].asset, offer.parameters.principal_asset_id);
    assert_eq!(outputs[2].amount, total_protocol_fee);
    assert_eq!(
        outputs[2].script_pubkey,
        offer
            .parameters
            .get_protocol_fee_vault(0)
            .get_script_pubkey()
    );

    assert_eq!(outputs[3].asset, offer.parameters.collateral_asset_id);
    assert_eq!(
        outputs[3].amount,
        offer.parameters.offer_parameters.collateral_amount
    );
    assert_eq!(
        outputs[3].script_pubkey,
        borrower.signer().get_confidential_address().script_pubkey()
    );
    assert_eq!(
        outputs[3].blinding_key,
        Some(borrower.signer().get_blinding_public_key())
    );

    assert_eq!(outputs[4].asset, offer.parameters.principal_asset_id);
    assert_eq!(outputs[4].amount, expected_change);
    assert_eq!(
        outputs[4].script_pubkey,
        borrower.signer().get_address().script_pubkey()
    );

    let receipt = borrower.signer().broadcast(&repay_tx)?;
    let repay_txid = receipt.txid();
    receipt.wait()?;

    assert!(
        borrower
            .signer()
            .get_utxos_asset(offer.parameters.borrower_nft_asset_id)?
            .is_empty(),
        "borrower NFT must be burned by the repayment"
    );
    assert!(
        borrower
            .signer()
            .get_utxos_asset(offer.parameters.collateral_asset_id)?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == repay_txid
                    && utxo.outpoint.vout == 3
                    && utxo.amount().unwrap() == offer.parameters.offer_parameters.collateral_amount
            }),
        "collateral must be returned to the borrower's wallet"
    );
    assert!(
        borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&offer.parameters.get_lender_vault(0).get_script_pubkey())?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == repay_txid
                    && utxo.explicit_amount() == expected_lender_vault_amount
            }),
        "lender vault must be finalized with the repaid principal and fee"
    );
    assert!(
        borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(
                &offer
                    .parameters
                    .get_protocol_fee_vault(0)
                    .get_script_pubkey()
            )?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == repay_txid && utxo.explicit_amount() == total_protocol_fee
            }),
        "protocol fee vault must be finalized with the repaid protocol fee"
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fully_repays_partially_repaid_offer(pool: PgPool) -> anyhow::Result<()> {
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

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    accept_pending_offer(&lender, &pool, offer_id, &offer).await?;

    let repayment = partially_repay_active_offer(
        &borrower,
        &pool,
        offer_id,
        &offer.parameters,
        PARTIAL_REPAYMENT_AMOUNT,
    )
    .await?;

    let terms = offer.parameters.offer_parameters;
    let expected_lender_vault_amount =
        terms.get_total_amount_to_repay() - terms.get_total_protocol_fee();

    let repay_tx = borrower.repay_offer(&offer_id.to_string()).await?;

    let outputs = repay_tx.outputs();
    assert_eq!(outputs[0].asset, offer.parameters.borrower_nft_asset_id);
    assert!(outputs[0].script_pubkey.is_op_return());

    assert_eq!(
        outputs[1].script_pubkey,
        offer.parameters.get_lender_vault(0).get_script_pubkey()
    );
    assert_eq!(outputs[1].amount, expected_lender_vault_amount);

    assert_eq!(outputs[2].asset, offer.parameters.collateral_asset_id);
    assert_eq!(outputs[2].amount, repayment.remaining_collateral);

    let receipt = borrower.signer().broadcast(&repay_tx)?;
    let repay_txid = receipt.txid();
    receipt.wait()?;

    assert!(
        borrower
            .signer()
            .get_utxos_asset(offer.parameters.borrower_nft_asset_id)?
            .is_empty(),
        "borrower NFT must be burned by the repayment"
    );
    assert!(
        borrower
            .signer()
            .get_utxos_asset(offer.parameters.collateral_asset_id)?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == repay_txid
                    && utxo.outpoint.vout == 2
                    && utxo.amount().unwrap() == repayment.remaining_collateral
            }),
        "remaining collateral must be returned to the borrower's wallet"
    );
    assert!(
        borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&offer.parameters.get_lender_vault(0).get_script_pubkey())?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == repay_txid
                    && utxo.explicit_amount() == expected_lender_vault_amount
            }),
        "lender vault must be finalized with all of the lender's repayment"
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fully_repays_offer_after_two_partial_repayments(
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

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    accept_pending_offer(&lender, &pool, offer_id, &offer).await?;

    let first = partially_repay_active_offer(
        &borrower,
        &pool,
        offer_id,
        &offer.parameters,
        PARTIAL_REPAYMENT_AMOUNT,
    )
    .await?;
    let second = partially_repay_active_offer(
        &borrower,
        &pool,
        offer_id,
        &offer.parameters,
        PARTIAL_REPAYMENT_AMOUNT,
    )
    .await?;
    assert!(second.remaining_collateral < first.remaining_collateral);
    assert!(second.lender_vault_amount > first.lender_vault_amount);

    let terms = offer.parameters.offer_parameters;
    let expected_lender_vault_amount =
        terms.get_total_amount_to_repay() - terms.get_total_protocol_fee();

    let repay_tx = borrower.repay_offer(&offer_id.to_string()).await?;
    let receipt = borrower.signer().broadcast(&repay_tx)?;
    let repay_txid = receipt.txid();
    receipt.wait()?;

    assert!(
        borrower
            .signer()
            .get_utxos_asset(offer.parameters.collateral_asset_id)?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == repay_txid
                    && utxo.outpoint.vout == 2
                    && utxo.amount().unwrap() == second.remaining_collateral
            }),
        "remaining collateral must be returned to the borrower's wallet"
    );
    assert!(
        borrower
            .signer()
            .get_provider()?
            .fetch_scripthash_utxos(&offer.parameters.get_lender_vault(0).get_script_pubkey())?
            .iter()
            .any(|utxo| {
                utxo.outpoint.txid == repay_txid
                    && utxo.explicit_amount() == expected_lender_vault_amount
            }),
        "lender vault must be finalized with all of the lender's repayment"
    );

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn partially_repay_offer_rejects_zero_and_full_debt_amounts(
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

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    accept_pending_offer(&lender, &pool, offer_id, &offer).await?;

    let current_debt = offer
        .parameters
        .offer_parameters
        .get_total_amount_to_repay();

    for amount_to_repay in [0, current_debt] {
        let result = borrower
            .partially_repay_offer(&offer_id.to_string(), amount_to_repay)
            .await;

        assert!(
            matches!(result, Err(SessionError::InvalidRepaymentAmount)),
            "amount {amount_to_repay} must be rejected"
        );
    }

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn partially_repay_offer_returns_offer_not_active_for_pending_offer(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);

    let principal_asset_id = issue_asset(&borrower, BORROWER_PRINCIPAL_ASSET_SUPPLY)?;
    let (offer_id, _offer) = setup_pending_offer(
        &borrower,
        &pool,
        offer_params(
            &borrower,
            principal_asset_id,
            DEFAULT_LOAN_EXPIRATION_OFFSET,
        )?,
    )
    .await?;

    let result = borrower
        .partially_repay_offer(&offer_id.to_string(), PARTIAL_REPAYMENT_AMOUNT)
        .await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_returns_offer_not_active_for_pending_offer(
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

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_returns_principal_utxo_not_found_without_funds(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, TEST_PRINCIPAL_AMOUNT)?;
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

    assert!(
        borrower
            .signer()
            .get_utxos_asset(principal_asset_id)?
            .is_empty(),
        "borrower must have spent the entire principal asset supply funding the lender"
    );

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::PrincipalUtxoNotFound)));

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fails_with_insufficient_principal_plus_interest(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, TEST_PRINCIPAL_AMOUNT * 2)?;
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
    let (_, _accept_txid) = accept_pending_offer(&lender, &pool, offer_id, &offer).await?;
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    let borrower_principal_balance = borrower
        .signer()
        .get_utxos_asset(principal_asset_id)?
        .iter()
        .map(|utxo| utxo.amount().unwrap())
        .sum::<u64>();
    let total_amount_to_repay = offer
        .parameters
        .offer_parameters
        .get_total_amount_to_repay();
    assert_eq!(borrower_principal_balance, TEST_PRINCIPAL_AMOUNT);
    assert!(borrower_principal_balance < total_amount_to_repay);

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::PrincipalUtxoNotFound)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fails_after_borrower_spends_claimed_principal(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, TEST_PRINCIPAL_AMOUNT)?;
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

    fund_asset_outputs(
        &borrower,
        lender.signer(),
        principal_asset_id,
        &[TEST_PRINCIPAL_AMOUNT],
    )?;
    assert!(
        borrower
            .signer()
            .get_utxos_asset(principal_asset_id)?
            .is_empty(),
        "borrower should have spent all claimed principal before repayment"
    );

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::PrincipalUtxoNotFound)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fails_when_wallet_has_principal_but_no_interest(
    pool: PgPool,
) -> anyhow::Result<()> {
    let context = setup_it_context()?;
    let (indexer_url, server_handle) = start_indexer_api(pool.clone()).await?;
    let borrower = build_session(&context, &indexer_url);
    let lender = build_session_with_signer(&context, context.random_wallet(), &indexer_url);

    let principal_asset_id = issue_asset(&borrower, TEST_PRINCIPAL_AMOUNT)?;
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

    let borrower_principal_balance = borrower
        .signer()
        .get_utxos_asset(principal_asset_id)?
        .iter()
        .map(|utxo| utxo.amount().unwrap())
        .sum::<u64>();
    let total_amount_to_repay = offer
        .parameters
        .offer_parameters
        .get_total_amount_to_repay();
    assert_eq!(borrower_principal_balance, TEST_PRINCIPAL_AMOUNT);
    assert!(borrower_principal_balance < total_amount_to_repay);

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::PrincipalUtxoNotFound)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Active).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fails_on_pending_offer(pool: PgPool) -> anyhow::Result<()> {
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

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Pending).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fails_on_already_repaid_offer(pool: PgPool) -> anyhow::Result<()> {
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

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Repaid).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fails_on_claimed_offer(pool: PgPool) -> anyhow::Result<()> {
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

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Claimed).await?;

    server_handle.abort();
    Ok(())
}

#[sqlx::test(migrator = "utils::MIGRATOR")]
async fn repay_offer_fails_on_liquidated_offer(pool: PgPool) -> anyhow::Result<()> {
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

    let result = borrower.repay_offer(&offer_id.to_string()).await;

    assert!(matches!(result, Err(SessionError::OfferNotActive)));
    assert_offer_status(&borrower, offer_id, OfferStatus::Liquidated).await?;

    server_handle.abort();
    Ok(())
}
